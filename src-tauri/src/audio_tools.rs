//! Herramientas de audio offline: separación de pistas (Demucs) y reducción de ruido (RNNoise).
//!
//! - Los motores open source viven en el runtime privado (`engines/runtime`) y sus pesos en
//!   `engines/audio_models`, incluidos en el paquete portable.
//! - Cada trabajo se ejecuta en un proceso Python aislado (`audio_tools_worker.py`) registrado
//!   en `process.rs`, con progreso real por stdout (`PAR2_AUDIO_EVENT`) reenviado a la UI por
//!   el evento `audio://progress`.
//! - Un único trabajo pesado de audio a la vez (`AudioToolsManager`), con cancelación y cierre
//!   ordenado al salir; se rechaza el inicio si hay entrenamiento, tiempo real o conversión
//!   activos para no saturar CPU/GPU/RAM.

use crate::audio::probe_audio;
use crate::error::{AppError, AppResult};
use crate::process;
use crate::state::AppState;
use crate::storage::{clean_path, now_iso, safe_file_name, sha256_file, Storage};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const DEMUCS_VERSION: &str = "4.1.0";
pub const RNNOISE_VERSION: &str = "RNNoise bd.rnnn 2018-08-30";

#[derive(Clone, Copy, Debug)]
pub struct DemucsSpec {
    pub id: &'static str,
    pub weights: &'static str,
    pub yaml: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub sources: &'static [&'static str],
}

pub const DEMUCS_MODELS: &[DemucsSpec] = &[
    DemucsSpec {
        id: "htdemucs",
        weights: "955717e8-8726e21a.th",
        yaml: "htdemucs.yaml",
        size: 84_141_911,
        sha256: "8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4",
        title: "HTDemucs · 4 pistas",
        description:
            "Modelo híbrido transformer (voz, batería, bajo y otros). Permite 2 o 4 pistas.",
        sources: &["drums", "bass", "other", "vocals"],
    },
    DemucsSpec {
        id: "htdemucs_6s",
        weights: "5c90dfd2-34c22ccb.th",
        yaml: "htdemucs_6s.yaml",
        size: 54_996_327,
        sha256: "34c22ccb381c6f9fdbf324f04e1e2fe21aaaf293f5ded163a162697ff9a02ddd",
        title: "HTDemucs 6 fuentes (experimental)",
        description: "Modelo de 6 fuentes: añade guitarra y piano a las 4 pistas clásicas.",
        sources: &["drums", "bass", "other", "vocals", "guitar", "piano"],
    },
];

pub const RNNOISE_MODEL_FILE: &str = "bd.rnnn";
pub const RNNOISE_MODEL_SIZE: u64 = 299_693;
pub const RNNOISE_MODEL_SHA256: &str =
    "ae3f7411e1e6a884f839a4a145c394408398f09854dbc1216ee02faafc98a17b";

pub fn demucs_spec(model: &str) -> Option<&'static DemucsSpec> {
    DEMUCS_MODELS.iter().find(|m| m.id == model)
}

pub fn separation_modes(model: &str) -> Vec<Value> {
    let Some(spec) = demucs_spec(model) else {
        return Vec::new();
    };
    let mut modes = vec![
        json!({
            "id": "two_stems",
            "label": "2 pistas · voz + instrumental",
            "description": "Guarda la voz y el acompañamiento instrumental (resto de fuentes).",
            "stems": ["vocals", "instrumental"],
        }),
        json!({
            "id": "four_stems",
            "label": "4 pistas · voz, batería, bajo y otros",
            "description": if spec.sources.iter().any(|s| *s == "guitar") {
                "Voz, batería, bajo y otros (incluye guitarra y piano en «Otros»)."
            } else {
                "Voz, batería, bajo y otros instrumentos."
            },
            "stems": ["vocals", "drums", "bass", "other"],
        }),
    ];
    if spec.sources.iter().any(|s| *s == "guitar") {
        modes.push(json!({
            "id": "six_stems",
            "label": "6 pistas · añade guitarra y piano",
            "description": "Voz, batería, bajo, otros, guitarra y piano.",
            "stems": ["vocals", "drums", "bass", "other", "guitar", "piano"],
        }));
    }
    modes
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SeparateInput {
    pub input: String,
    pub output_dir: Option<String>,
    pub model: String,
    pub mode: String,
    pub quality: Option<String>,
    pub format: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DenoiseInput {
    pub input: String,
    pub output_dir: Option<String>,
    pub intensity: Option<i32>,
    pub method: Option<String>,
    pub format: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreparedSeparate {
    pub input: PathBuf,
    pub output_dir: PathBuf,
    pub model: String,
    pub mode: String,
    pub quality: String,
    pub format: String,
    pub base_name: String,
}

#[derive(Debug, Clone)]
pub struct PreparedDenoise {
    pub input: PathBuf,
    pub output_dir: PathBuf,
    pub method: String,
    pub intensity: i32,
    pub format: String,
    pub base_name: String,
}

fn sanitize_base_name(input: &Path) -> String {
    let raw = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    safe_file_name(&raw, "audio")
}

fn parse_output_dir(output_dir: Option<&String>, default_dir: PathBuf) -> PathBuf {
    match output_dir.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => default_dir,
    }
}

fn validate_format(format: Option<&String>, what: &str) -> AppResult<String> {
    let fmt = format
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wav".to_string());
    if !["wav", "flac", "mp3"].contains(&fmt.as_str()) {
        return Err(AppError::Message(format!(
            "Formato de salida no soportado para {what}: «{fmt}». Usa WAV, FLAC o MP3."
        )));
    }
    Ok(fmt)
}

/// Valida y normaliza la petición de separación de pistas. No toca el sistema de archivos.
pub fn prepare_separate(
    input: &SeparateInput,
    default_out_dir: PathBuf,
) -> AppResult<PreparedSeparate> {
    let raw = input.input.trim();
    if raw.is_empty() {
        return Err(AppError::Message(
            "Selecciona un archivo de audio para separar.".into(),
        ));
    }
    let path = PathBuf::from(raw);
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el archivo de audio: {}",
            clean_path(&path)
        )));
    }
    let model = input
        .model
        .trim()
        .to_lowercase()
        .chars()
        .take_while(|c| *c != '\0')
        .collect::<String>();
    let model = if model.is_empty() {
        "htdemucs".to_string()
    } else {
        model
    };
    let Some(spec) = demucs_spec(&model) else {
        return Err(AppError::Message(format!(
            "Modelo de separacion no disponible: «{model}». Modelos compatibles: htdemucs y htdemucs_6s."
        )));
    };
    let mode = input.mode.trim().to_lowercase();
    let mode = if mode.is_empty() {
        "four_stems".to_string()
    } else {
        mode
    };
    match mode.as_str() {
        "two_stems" | "four_stems" => {}
        "six_stems" if spec.sources.iter().any(|s| *s == "guitar") => {}
        "six_stems" => {
            return Err(AppError::Message(
                "El modelo htdemucs no soporta 6 pistas. Usa htdemucs_6s o elige 2/4 pistas."
                    .into(),
            ))
        }
        other => {
            return Err(AppError::Message(format!(
                "Modo de separacion no soportado: «{other}». Usa 2, 4 o 6 pistas."
            )))
        }
    }
    let quality = input
        .quality
        .as_ref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "standard".to_string());
    if !["fast", "standard", "high"].contains(&quality.as_str()) {
        return Err(AppError::Message(format!(
            "Calidad de separacion no soportada: «{quality}». Usa fast, standard o high."
        )));
    }
    let format = validate_format(input.format.as_ref(), "la separacion de pistas")?;
    let output_dir = parse_output_dir(input.output_dir.as_ref(), default_out_dir);
    if output_dir.exists() && !output_dir.is_dir() {
        return Err(AppError::Message(format!(
            "La carpeta de salida no es un directorio valido: {}",
            clean_path(&output_dir)
        )));
    }
    let base_name = sanitize_base_name(&path);
    Ok(PreparedSeparate {
        input: path,
        output_dir,
        model,
        mode,
        quality,
        format,
        base_name,
    })
}

/// Valida y normaliza la petición de reducción de ruido. No toca el sistema de archivos.
pub fn prepare_denoise(
    input: &DenoiseInput,
    default_out_dir: PathBuf,
) -> AppResult<PreparedDenoise> {
    let raw = input.input.trim();
    if raw.is_empty() {
        return Err(AppError::Message(
            "Selecciona un archivo de audio para reducir el ruido.".into(),
        ));
    }
    let path = PathBuf::from(raw);
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el archivo de audio: {}",
            clean_path(&path)
        )));
    }
    let method = input
        .method
        .as_ref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "rnnoise".to_string());
    if method != "rnnoise" {
        return Err(AppError::Message(format!(
            "Metodo de reduccion de ruido no disponible: «{method}». Metodo compatible: RNNoise."
        )));
    }
    let intensity = input.intensity.unwrap_or(100);
    if !(0..=100).contains(&intensity) {
        return Err(AppError::Message(
            "La intensidad de reduccion de ruido debe estar entre 0 y 100 %.".into(),
        ));
    }
    let format = validate_format(input.format.as_ref(), "la reduccion de ruido")?;
    let output_dir = parse_output_dir(input.output_dir.as_ref(), default_out_dir);
    if output_dir.exists() && !output_dir.is_dir() {
        return Err(AppError::Message(format!(
            "La carpeta de salida no es un directorio valido: {}",
            clean_path(&output_dir)
        )));
    }
    let base_name = sanitize_base_name(&path);
    Ok(PreparedDenoise {
        input: path,
        output_dir,
        method,
        intensity,
        format,
        base_name,
    })
}

pub fn audio_models_dir(engine: &crate::engine::EnginePaths) -> PathBuf {
    engine.engine_dir.join("audio_models")
}

/// Verifica tamaño y (opcionalmente) SHA-256 de un peso de modelo.
pub fn verify_model_file(
    path: &Path,
    expected_size: u64,
    expected_sha256: Option<&str>,
) -> AppResult<()> {
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el modelo requerido: {}",
            clean_path(path)
        )));
    }
    let meta = fs::metadata(path)?;
    if meta.len() != expected_size {
        return Err(AppError::Message(format!(
            "El modelo {} tiene un tamano inesperado ({} != {} bytes). Vuelve a descargarlo con scripts/download_audio_models.ps1 o usa el paquete portable completo.",
            clean_path(path),
            meta.len(),
            expected_size
        )));
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_file(path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(AppError::Message(format!(
                "El modelo {} no supera la verificacion de integridad (SHA-256 distinto). Vuelve a descargarlo con scripts/download_audio_models.ps1 o usa el paquete portable completo.",
                clean_path(path)
            )));
        }
    }
    Ok(())
}

fn demucs_model_ready(models_dir: &Path, spec: &DemucsSpec) -> (bool, String) {
    let weights = models_dir.join("demucs").join(spec.weights);
    let yaml = models_dir.join("demucs").join(spec.yaml);
    if !weights.is_file() {
        return (
            false,
            format!(
                "Falta el peso {} en engines/audio_models/demucs. Ejecuta scripts/download_audio_models.ps1 o usa el paquete portable completo.",
                spec.weights
            ),
        );
    }
    if fs::metadata(&weights).map(|m| m.len()).unwrap_or(0) != spec.size {
        return (
            false,
            format!(
                "El peso {} esta incompleto o danado. Vuelve a ejecutar scripts/download_audio_models.ps1.",
                spec.weights
            ),
        );
    }
    if !yaml.is_file() {
        return (
            false,
            format!(
                "Falta la definicion {} en engines/audio_models/demucs.",
                spec.yaml
            ),
        );
    }
    (true, String::new())
}

fn tail_text(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    if trimmed.len() <= limit {
        trimmed.to_string()
    } else {
        trimmed[trimmed.len() - limit..].to_string()
    }
}

fn command_stderr_tail(out: &process::ProcessOutput) -> String {
    let detail = tail_text(&out.stderr, 500);
    if detail.is_empty() {
        tail_text(&out.stdout, 500)
    } else {
        detail
    }
}

fn probe_demucs(state: &AppState) -> (bool, String) {
    let mut cmd = std::process::Command::new(&state.engine.python);
    cmd.args([
        "-s",
        "-c",
        "import demucs, torch, soundfile, sphn, julius, lameenc; print(demucs.__version__)",
    ]);
    state.engine.apply_env(&mut cmd);
    match process::manager().run_command(
        "audio-tools-probe",
        "Comprobar motor Demucs",
        &mut cmd,
        None,
        Duration::from_secs(30),
    ) {
        Ok(out) if out.success => (true, String::new()),
        Ok(out) => (
            false,
            format!(
                "Demucs no esta disponible en el runtime privado ({}). Ejecuta scripts/setup_engine.ps1 o usa el paquete portable completo.",
                if command_stderr_tail(&out).is_empty() {
                    "import fallido".to_string()
                } else {
                    command_stderr_tail(&out)
                }
            ),
        ),
        Err(e) => (
            false,
            format!("No se pudo comprobar Demucs en el runtime privado: {e}"),
        ),
    }
}

fn probe_ffmpeg_arnndn(state: &AppState) -> (bool, String) {
    let Some(ffmpeg) = state.engine.ffmpeg.as_ref() else {
        return (
            false,
            "No se encontro ffmpeg en el runtime del motor.".to_string(),
        );
    };
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-filters"]);
    match process::manager().run_command(
        "ffmpeg",
        "Comprobar filtro RNNoise (arnndn)",
        &mut cmd,
        None,
        Duration::from_secs(15),
    ) {
        Ok(out) if out.success && String::from_utf8_lossy(&out.stdout).contains("arnndn") => {
            (true, String::new())
        }
        Ok(out) if out.success => (
            false,
            "El ffmpeg del runtime no incluye el filtro arnndn (RNNoise). Reinstala el motor con scripts/setup_engine.ps1.".into(),
        ),
        Ok(out) => (
            false,
            format!(
                "No se pudo comprobar el filtro RNNoise en ffmpeg: {}",
                command_stderr_tail(&out)
            ),
        ),
        Err(e) => (
            false,
            format!("No se pudo ejecutar ffmpeg para comprobar RNNoise: {e}"),
        ),
    }
}

/// Estado de disponibilidad de motores y modelos para la interfaz.
pub fn tools_info(state: &Arc<AppState>) -> Value {
    let models_dir = audio_models_dir(&state.engine);
    let (demucs_ok, demucs_reason) = probe_demucs(state);
    let (rnnoise_ffmpeg_ok, rnnoise_ffmpeg_reason) = probe_ffmpeg_arnndn(state);
    let rnnoise_model = models_dir.join("rnnoise").join(RNNOISE_MODEL_FILE);
    let rnnoise_model_ok = rnnoise_model
        .metadata()
        .map(|m| m.is_file() && m.len() == RNNOISE_MODEL_SIZE)
        .unwrap_or(false);
    let rnnoise_model_reason = if rnnoise_model_ok {
        String::new()
    } else {
        format!(
            "Falta o esta incompleto el modelo RNNoise ({}). Ejecuta scripts/download_audio_models.ps1 o usa el paquete portable completo.",
            clean_path(&rnnoise_model)
        )
    };

    let mut model_values = Vec::new();
    let mut any_model = false;
    for spec in DEMUCS_MODELS {
        let (ready, reason) = demucs_model_ready(&models_dir, spec);
        if ready {
            any_model = true;
        }
        model_values.push(json!({
            "id": spec.id,
            "name": spec.title,
            "description": spec.description,
            "sources": spec.sources,
            "available": ready && demucs_ok,
            "reason": if !demucs_ok { demucs_reason.clone() } else { reason },
            "modes": separation_modes(spec.id),
            "sizeBytes": spec.size,
            "license": "MIT",
        }));
    }
    let mut sep_reasons: Vec<String> = Vec::new();
    if !demucs_ok {
        sep_reasons.push(demucs_reason);
    }
    if !any_model {
        sep_reasons.push(
            "No hay pesos de Demucs descargados. Ejecuta scripts/download_audio_models.ps1 o usa el paquete portable completo."
                .to_string(),
        );
    }
    if let Some(ff) = state.engine.ffmpeg.as_ref() {
        if !ff.is_file() {
            sep_reasons.push("No se encontro ffmpeg en el runtime del motor.".into());
        }
    } else {
        sep_reasons.push("No se encontro ffmpeg en el runtime del motor.".into());
    }
    let sep_available = demucs_ok
        && any_model
        && state
            .engine
            .ffmpeg
            .as_ref()
            .map(|p| p.is_file())
            .unwrap_or(false);

    let mut den_reasons: Vec<String> = Vec::new();
    if !rnnoise_ffmpeg_ok {
        den_reasons.push(rnnoise_ffmpeg_reason);
    }
    if !rnnoise_model_ok {
        den_reasons.push(rnnoise_model_reason);
    }
    if let Some(ff) = state.engine.ffmpeg.as_ref() {
        if !ff.is_file() {
            den_reasons.push("No se encontro ffmpeg en el runtime del motor.".into());
        }
    } else {
        den_reasons.push("No se encontro ffmpeg en el runtime del motor.".into());
    }
    let den_available = rnnoise_ffmpeg_ok
        && rnnoise_model_ok
        && state
            .engine
            .ffmpeg
            .as_ref()
            .map(|p| p.is_file())
            .unwrap_or(false);

    json!({
        "separation": {
            "available": sep_available,
            "engine": "Demucs",
            "version": DEMUCS_VERSION,
            "license": "MIT",
            "device": "cpu",
            "reason": sep_reasons.join(" "),
            "models": model_values,
            "qualities": [
                {"id": "fast", "label": "Rápida", "description": "Sin desplazamientos aleatorios (shifts=0). Menor tiempo, algo menos de precisión."},
                {"id": "standard", "label": "Estándar", "description": "Un desplazamiento (shifts=1) y solape 25 %. Equilibrio recomendado."},
                {"id": "high", "label": "Alta", "description": "Dos desplazamientos (shifts=2). Más lento y con mayor precisión."}
            ],
            "formats": ["wav", "flac", "mp3"],
            "defaultOutputDir": clean_path(&state.storage().outputs_dir().join("separaciones")),
            "atomicFiles": {
                "htdemucs": clean_path(&models_dir.join("demucs").join(DEMUCS_MODELS[0].weights)),
                "htdemucs_6s": clean_path(&models_dir.join("demucs").join(DEMUCS_MODELS[1].weights)),
            },
        },
        "denoise": {
            "available": den_available,
            "engine": "RNNoise (filtro arnndn de FFmpeg)",
            "version": RNNOISE_VERSION,
            "license": "BSD-3-Clause (RNNoise) · modelos sin copyright",
            "method": "rnnoise",
            "methods": [
                {"id": "rnnoise", "label": "RNNoise (red neuronal, 48 kHz)", "description": "Supresión de ruido de fondo orientada a voz con mezcla seco/húmedo ajustable."}
            ],
            "reason": den_reasons.join(" "),
            "maxIntensity": 100,
            "defaultIntensity": 100,
            "formats": ["wav", "flac", "mp3"],
            "defaultOutputDir": clean_path(&state.storage().outputs_dir().join("reduccion_ruido")),
        },
        "busy": state.audio_tools.is_active(),
        "activeJob": state.audio_tools.active_info(),
        "sharedResourcePolicy": "Solo una tarea pesada de audio a la vez; no se inicia si hay entrenamiento, tiempo real o conversión activos.",
    })
}

pub struct ActiveAudioJob {
    pub job_id: String,
    pub tool: String,
    pub input: String,
    pub pid: u32,
    pub process_id: String,
    pub cancel: Arc<AtomicBool>,
    pub started_at: Instant,
    pub started_at_iso: String,
}

#[derive(Default)]
pub struct AudioToolsManager {
    pub active: Mutex<Option<ActiveAudioJob>>,
}

impl AudioToolsManager {
    pub fn is_active(&self) -> bool {
        self.active.lock().is_some()
    }

    pub fn active_info(&self) -> Value {
        match self.active.lock().as_ref() {
            Some(job) => json!({
                "jobId": job.job_id,
                "tool": job.tool,
                "input": job.input,
                "startedAt": job.started_at_iso,
                "elapsedSeconds": job.started_at.elapsed().as_secs_f64(),
                "pid": if job.pid > 0 { Some(job.pid) } else { None },
            }),
            None => Value::Null,
        }
    }

    fn begin(&self, job_id: &str, tool: &str, input: &str) -> AppResult<Arc<AtomicBool>> {
        let mut active = self.active.lock();
        if active.is_some() {
            return Err(AppError::Message(
                "Ya hay una tarea de separación de pistas o reducción de ruido en curso. Espera a que termine o cancélala.".into(),
            ));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveAudioJob {
            job_id: job_id.to_string(),
            tool: tool.to_string(),
            input: input.to_string(),
            pid: 0,
            process_id: String::new(),
            cancel: Arc::clone(&cancel),
            started_at: Instant::now(),
            started_at_iso: now_iso(),
        });
        Ok(cancel)
    }

    fn attach_process(&self, job_id: &str, pid: u32, process_id: &str) {
        let mut active = self.active.lock();
        if let Some(job) = active.as_mut().filter(|j| j.job_id == job_id) {
            job.pid = pid;
            job.process_id = process_id.to_string();
        }
    }

    fn clear(&self, job_id: &str) {
        let mut active = self.active.lock();
        if active.as_ref().map(|j| j.job_id == job_id).unwrap_or(false) {
            *active = None;
        }
    }

    /// Marca el trabajo activo como cancelado y termina su árbol de procesos.
    pub fn cancel(&self) -> Value {
        let job = self.active.lock().clone();
        match job {
            Some(job) => {
                job.cancel.store(true, Ordering::SeqCst);
                if job.pid > 0 {
                    let _ = process::kill_tree(job.pid);
                }
                json!({ "cancelled": true, "jobId": job.job_id, "tool": job.tool })
            }
            None => json!({ "cancelled": false }),
        }
    }
}

impl Clone for ActiveAudioJob {
    fn clone(&self) -> Self {
        Self {
            job_id: self.job_id.clone(),
            tool: self.tool.clone(),
            input: self.input.clone(),
            pid: self.pid,
            process_id: self.process_id.clone(),
            cancel: Arc::clone(&self.cancel),
            started_at: self.started_at,
            started_at_iso: self.started_at_iso.clone(),
        }
    }
}

fn conversion_process_active() -> bool {
    process::manager().records().iter().any(|r| {
        r.name == "python-offline-convert"
            && matches!(
                r.state.as_str(),
                "pending" | "starting" | "running" | "paused" | "finishing"
            )
    })
}

/// Comprueba que no haya otra tarea pesada en curso antes de iniciar separación/ruido.
pub fn ensure_resources_free(state: &Arc<AppState>) -> AppResult<()> {
    if state.audio_tools.is_active() {
        return Err(AppError::Message(
            "Ya hay una tarea de separación de pistas o reducción de ruido en curso. Espera a que termine o cancélala.".into(),
        ));
    }
    if let Some(job) = state.training.active_job_id() {
        return Err(AppError::Message(format!(
            "Hay un entrenamiento en curso ({job}). Detenlo o esperalo antes de usar las herramientas de audio para no saturar CPU/RAM."
        )));
    }
    if state.realtime.is_active() {
        return Err(AppError::Message(
            "Hay una sesión de tiempo real activa. Detenla antes de separar pistas o reducir ruido para no saturar CPU/RAM.".into(),
        ));
    }
    if conversion_process_active() {
        return Err(AppError::Message(
            "Hay una conversión de archivos en curso. Espera a que termine antes de iniciar otra tarea pesada de audio.".into(),
        ));
    }
    Ok(())
}

/// Comprueba que no haya una tarea de herramientas de audio activa (usado por otras tareas pesadas).
pub fn ensure_no_audio_job(state: &Arc<AppState>) -> AppResult<()> {
    if state.audio_tools.is_active() {
        return Err(AppError::Message(
            "Hay una tarea de separación de pistas o reducción de ruido en curso. Espera a que termine antes de iniciar otra tarea pesada.".into(),
        ));
    }
    Ok(())
}

pub fn shutdown(state: &Arc<AppState>) {
    let job = state.audio_tools.active.lock().clone();
    if let Some(job) = job {
        job.cancel.store(true, Ordering::SeqCst);
        if job.pid > 0 {
            let _ = process::kill_tree(job.pid);
        }
    }
}

fn read_stderr_tail(stream: impl std::io::Read) -> String {
    let reader = BufReader::new(stream);
    let mut tail = String::new();
    for line in reader.lines().map_while(Result::ok) {
        if !tail.is_empty() {
            tail.push('\n');
        }
        tail.push_str(&line);
        if tail.len() > 6000 {
            tail = tail[tail.len() - 5000..].to_string();
        }
    }
    tail
}

fn register_recording(
    state: &Arc<AppState>,
    source: &str,
    title: &str,
    path: &Path,
    fallback_duration: f64,
    fallback_sr: i64,
    tags: Vec<&str>,
    structure: Value,
) -> Option<String> {
    let info = probe_audio(&state.engine, path).ok();
    let duration = info
        .as_ref()
        .map(|i| i.duration)
        .filter(|d| *d > 0.0)
        .unwrap_or(fallback_duration);
    let sample_rate = info
        .as_ref()
        .map(|i| i.sample_rate as i64)
        .filter(|s| *s > 0)
        .unwrap_or(fallback_sr);
    let size = fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
    let rec_id = uuid::Uuid::new_v4().to_string();
    let now = now_iso();
    let res = {
        let db = state.db();
        let conn = db.lock();
        conn.execute(
            "INSERT INTO recordings(id, title, file_path, duration, sample_rate, source, structure, character_id, model_id, ai_generated, size_bytes, tags, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,NULL,1,?8,?9,?10)",
            rusqlite::params![
                rec_id,
                title,
                clean_path(path),
                duration,
                sample_rate,
                source,
                serde_json::to_string(&structure).ok()?,
                size,
                serde_json::to_string(&tags).ok()?,
                now
            ],
        )
    };
    if res.is_ok() {
        Some(rec_id)
    } else {
        None
    }
}

fn finalize_result(state: &Arc<AppState>, tool: &str, mut result: Value) -> Value {
    let base_name = result
        .get("input")
        .and_then(|v| v.as_str())
        .map(|p| sanitize_base_name(Path::new(p)))
        .unwrap_or_else(|| "audio".to_string());
    let default_sr = result
        .get("sampleRate")
        .and_then(|v| v.as_i64())
        .unwrap_or(44_100);
    let duration = result
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if tool == "separate" {
        let model_value = result.get("model").cloned().unwrap_or(Value::Null);
        let mode_value = result.get("mode").cloned().unwrap_or(Value::Null);
        let format_value = result.get("format").cloned().unwrap_or(Value::Null);
        let model_tag = result
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("demucs")
            .to_string();
        if let Some(files) = result.get_mut("files").and_then(|v| v.as_array_mut()) {
            for file in files.iter_mut() {
                let path = file
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if path.is_empty() {
                    continue;
                }
                let label = file
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("pista")
                    .to_string();
                let title = format!("{base_name} · {label}");
                let structure = json!({
                    "tool": "separation",
                    "model": model_value,
                    "mode": mode_value,
                    "stem": file.get("stem").cloned().unwrap_or(Value::Null),
                    "format": format_value,
                });
                if let Some(id) = register_recording(
                    state,
                    "separation",
                    &title,
                    Path::new(&path),
                    duration,
                    default_sr,
                    vec!["separacion", "ia", model_tag.as_str()],
                    structure,
                ) {
                    if let Some(obj) = file.as_object_mut() {
                        obj.insert("recordingId".into(), json!(id));
                    }
                }
            }
        }
        state.log_activity(
            "audio",
            "Separación de pistas completada",
            &format!(
                "{} · modelo {} · {} pistas · {:.1} s",
                base_name,
                result.get("model").and_then(|v| v.as_str()).unwrap_or("?"),
                result
                    .get("files")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0),
                duration
            ),
            "success",
        );
    } else if tool == "denoise" {
        let path = result
            .get("outputPath")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !path.is_empty() {
            let title = format!("{base_name} · sin ruido");
            let structure = json!({
                "tool": "denoise",
                "method": result.get("method").cloned().unwrap_or(Value::Null),
                "intensity": result.get("intensity").cloned().unwrap_or(Value::Null),
                "format": result.get("format").cloned().unwrap_or(Value::Null),
            });
            if let Some(id) = register_recording(
                state,
                "denoise",
                &title,
                Path::new(&path),
                duration,
                default_sr,
                vec!["reduccion_ruido", "ia", "rnnoise"],
                structure,
            ) {
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("recordingId".into(), json!(id));
                }
            }
        }
        state.log_activity(
            "audio",
            "Reducción de ruido completada",
            &format!(
                "{} · RNNoise · intensidad {} % · {:.1} s",
                base_name,
                result
                    .get("intensity")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(100),
                duration
            ),
            "success",
        );
    }
    result
}

fn run_worker_job(
    state: &Arc<AppState>,
    tool: &str,
    purpose: &str,
    input_path: &Path,
    mut config: Value,
    timeout: Duration,
) -> AppResult<Value> {
    ensure_resources_free(state)?;
    let job_id = uuid::Uuid::new_v4().to_string();
    let storage: Storage = state.storage();
    let temp_dir = storage.tmp_dir().join(format!("audio-{job_id}"));
    fs::create_dir_all(&temp_dir)?;
    let cancel = match state
        .audio_tools
        .begin(&job_id, tool, &clean_path(input_path))
    {
        Ok(flag) => flag,
        Err(e) => {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(e);
        }
    };
    let cleanup = |temp_dir: &Path| {
        let _ = fs::remove_dir_all(temp_dir);
    };
    if let Some(obj) = config.as_object_mut() {
        obj.insert("tool".into(), json!(tool));
        obj.insert("temp_dir".into(), json!(clean_path(&temp_dir)));
    }
    let config_path = temp_dir.join("config.json");
    if let Err(e) = fs::write(&config_path, serde_json::to_string(&config)?) {
        state.audio_tools.clear(&job_id);
        cleanup(&temp_dir);
        return Err(AppError::Message(format!(
            "No se pudo preparar la configuracion de la tarea: {e}"
        )));
    }
    let mut cmd = state.engine.python_command("audio_tools_worker.py");
    cmd.arg(&config_path)
        .current_dir(&state.engine.rvc_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (proc_id, mut child) =
        match process::manager().spawn_child("python-audio-tools", purpose, &mut cmd) {
            Ok(pair) => pair,
            Err(e) => {
                state.audio_tools.clear(&job_id);
                cleanup(&temp_dir);
                return Err(AppError::Message(format!(
                    "No se pudo iniciar el motor de {tool}: {e}"
                )));
            }
        };
    let pid = child.id();
    state.audio_tools.attach_process(&job_id, pid, &proc_id);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = process::kill_tree(pid);
        process::finish_by_id(
            &proc_id,
            None,
            Some("Canales del worker de audio no disponibles".into()),
        );
        state.audio_tools.clear(&job_id);
        cleanup(&temp_dir);
        return Err(AppError::Message(
            "No se pudieron abrir los canales del worker de audio.".into(),
        ));
    };
    let result_slot: Arc<Mutex<Option<Value>>> = Arc::new(Mutex::new(None));
    let error_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stderr_slot: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let stdout_state = Arc::clone(state);
    let stdout_job = job_id.clone();
    let stdout_tool = tool.to_string();
    let stdout_result = Arc::clone(&result_slot);
    let stdout_error = Arc::clone(&error_slot);
    let stdout_thread = thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            let Some(payload) = trimmed.strip_prefix("PAR2_AUDIO_EVENT ") else {
                continue;
            };
            let Ok(event) = serde_json::from_str::<Value>(payload) else {
                continue;
            };
            match event.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "progress" => {
                    let mut payload = event;
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("jobId".into(), json!(stdout_job));
                        obj.insert("tool".into(), json!(stdout_tool));
                    }
                    stdout_state.emit("audio://progress", payload);
                }
                "result" => {
                    *stdout_result.lock() = Some(event);
                }
                "error" => {
                    let msg = event
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Error del motor de audio")
                        .to_string();
                    *stdout_error.lock() = Some(msg);
                }
                _ => {}
            }
        }
    });
    let stderr_slot_thread = Arc::clone(&stderr_slot);
    let stderr_thread = thread::spawn(move || {
        *stderr_slot_thread.lock() = read_stderr_tail(stderr);
    });

    let started = Instant::now();
    let mut cancelled = false;
    let mut timed_out = false;
    let mut exit_code: Option<i32> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {}
            Err(e) => {
                let _ = process::kill_tree(pid);
                *error_slot.lock() = Some(format!("No se pudo esperar al worker de audio: {e}"));
                break;
            }
        }
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            let _ = process::kill_tree(pid);
            let _ = child.wait();
            exit_code = child.try_wait().ok().flatten().and_then(|s| s.code());
            break;
        }
        if started.elapsed() > timeout {
            timed_out = true;
            let _ = process::kill_tree(pid);
            let _ = child.wait();
            exit_code = child.try_wait().ok().flatten().and_then(|s| s.code());
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }
    let _ = stdout_thread.join();
    let _ = stderr_thread.join();
    state.audio_tools.clear(&job_id);
    cleanup(&temp_dir);

    if cancelled {
        process::finish_by_id(&proc_id, exit_code, Some("Cancelado por el usuario".into()));
        return Err(AppError::Message(
            "Trabajo de audio cancelado por el usuario.".into(),
        ));
    }
    if timed_out {
        let msg = format!(
            "La tarea de audio supero el tiempo maximo permitido ({} s) y se detuvo.",
            timeout.as_secs()
        );
        process::finish_by_id(&proc_id, exit_code, Some(msg.clone()));
        return Err(AppError::Message(msg));
    }
    let result = result_slot.lock().clone();
    let worker_error = error_slot.lock().clone();
    let stderr_tail = stderr_slot.lock().clone();
    let success_status = exit_code == Some(0);
    if success_status && result.is_some() {
        process::finish_by_id(&proc_id, exit_code, None);
        let mut result = result.unwrap();
        if let Some(obj) = result.as_object_mut() {
            obj.insert("jobId".into(), json!(job_id));
        }
        let result = finalize_result(state, tool, result);
        return Ok(result);
    }
    let detail = worker_error
        .or_else(|| {
            if stderr_tail.trim().is_empty() {
                None
            } else {
                Some(tail_text(stderr_tail.as_bytes(), 1200))
            }
        })
        .unwrap_or_else(|| "sin detalle del motor".to_string());
    let message = format!(
        "La tarea de audio fallo (codigo {}): {}",
        exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "?".into()),
        detail
    );
    process::finish_by_id(&proc_id, exit_code, Some(message.clone()));
    state.log_activity("audio", "Error en tarea de audio", &message, "error");
    Err(AppError::Message(message))
}

pub fn get_info(state: &Arc<AppState>) -> Value {
    tools_info(state)
}

pub fn start_separation(state: &Arc<AppState>, input: SeparateInput) -> AppResult<Value> {
    let storage = state.storage();
    let prepared = prepare_separate(&input, storage.outputs_dir().join("separaciones"))?;
    let models_dir = audio_models_dir(&state.engine);
    let Some(spec) = demucs_spec(&prepared.model) else {
        return Err(AppError::Message(
            "Modelo de separacion no disponible.".into(),
        ));
    };
    let weights = models_dir.join("demucs").join(spec.weights);
    verify_model_file(&weights, spec.size, Some(spec.sha256))
        .map_err(|e| AppError::Message(format!("{e} (modelo {})", prepared.model)))?;
    let yaml = models_dir.join("demucs").join(spec.yaml);
    if !yaml.is_file() {
        return Err(AppError::Message(format!(
            "Falta la definicion del modelo {}: {}",
            prepared.model,
            clean_path(&yaml)
        )));
    }
    let ffmpeg = state
        .engine
        .ffmpeg
        .as_ref()
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            AppError::Message("No se encontro ffmpeg en el runtime del motor.".into())
        })?;
    let ffprobe = state
        .engine
        .ffprobe
        .as_ref()
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            AppError::Message("No se encontro ffprobe en el runtime del motor.".into())
        })?;
    fs::create_dir_all(&prepared.output_dir).map_err(|e| {
        AppError::Message(format!(
            "No se pudo crear la carpeta de salida {}: {e}",
            clean_path(&prepared.output_dir)
        ))
    })?;
    let config = json!({
        "input": clean_path(&prepared.input),
        "output_dir": clean_path(&prepared.output_dir),
        "ffmpeg": clean_path(ffmpeg),
        "ffprobe": clean_path(ffprobe),
        "models_dir": clean_path(&models_dir.join("demucs")),
        "model": prepared.model,
        "mode": prepared.mode,
        "quality": prepared.quality,
        "format": prepared.format,
        "base_name": prepared.base_name,
    });
    run_worker_job(
        state,
        "separate",
        "Separacion de pistas (Demucs)",
        &prepared.input,
        config,
        Duration::from_secs(3600),
    )
}

pub fn start_denoise(state: &Arc<AppState>, input: DenoiseInput) -> AppResult<Value> {
    let storage = state.storage();
    let prepared = prepare_denoise(&input, storage.outputs_dir().join("reduccion_ruido"))?;
    let models_dir = audio_models_dir(&state.engine);
    let model_path = models_dir.join("rnnoise").join(RNNOISE_MODEL_FILE);
    verify_model_file(&model_path, RNNOISE_MODEL_SIZE, Some(RNNOISE_MODEL_SHA256))?;
    let ffmpeg = state
        .engine
        .ffmpeg
        .as_ref()
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            AppError::Message("No se encontro ffmpeg en el runtime del motor.".into())
        })?;
    let ffprobe = state
        .engine
        .ffprobe
        .as_ref()
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            AppError::Message("No se encontro ffprobe en el runtime del motor.".into())
        })?;
    fs::create_dir_all(&prepared.output_dir).map_err(|e| {
        AppError::Message(format!(
            "No se pudo crear la carpeta de salida {}: {e}",
            clean_path(&prepared.output_dir)
        ))
    })?;
    let config = json!({
        "input": clean_path(&prepared.input),
        "output_dir": clean_path(&prepared.output_dir),
        "ffmpeg": clean_path(ffmpeg),
        "ffprobe": clean_path(ffprobe),
        "model_path": clean_path(&model_path),
        "method": prepared.method,
        "intensity": prepared.intensity,
        "format": prepared.format,
        "base_name": prepared.base_name,
    });
    let result = run_worker_job(
        state,
        "denoise",
        "Reduccion de ruido (RNNoise)",
        &prepared.input,
        config,
        Duration::from_secs(1800),
    )?;
    Ok(result)
}

pub fn cancel(state: &Arc<AppState>) -> Value {
    state.audio_tools.cancel()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch_temp(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "par2rvc-audio-test-{}-{}",
            name,
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn denoise_input_validation_and_defaults() {
        let wav = touch_temp("voz.wav", b"RIFF....");
        let prepared = prepare_denoise(
            &DenoiseInput {
                input: wav.to_string_lossy().to_string(),
                output_dir: None,
                intensity: None,
                method: None,
                format: None,
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap();
        assert_eq!(prepared.method, "rnnoise");
        assert_eq!(prepared.intensity, 100);
        assert_eq!(prepared.format, "wav");
        assert_eq!(prepared.base_name, "voz");
        assert_eq!(prepared.output_dir, PathBuf::from("C:/fallback"));

        let err = prepare_denoise(
            &DenoiseInput {
                input: wav.to_string_lossy().to_string(),
                intensity: Some(120),
                ..DenoiseInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("intensidad"), "{err}");

        let err_method = prepare_denoise(
            &DenoiseInput {
                input: wav.to_string_lossy().to_string(),
                method: Some("otro".into()),
                ..DenoiseInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(err_method.contains("RNNoise"), "{err_method}");

        let err_missing = prepare_denoise(
            &DenoiseInput {
                input: "C:/no/existe/archivo.wav".into(),
                ..DenoiseInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            err_missing.contains("No se encontro el archivo"),
            "{err_missing}"
        );

        let err_fmt = prepare_denoise(
            &DenoiseInput {
                input: wav.to_string_lossy().to_string(),
                format: Some("ogg".into()),
                ..DenoiseInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            err_fmt.contains("Formato de salida no soportado"),
            "{err_fmt}"
        );
        let _ = fs::remove_dir_all(wav.parent().unwrap());
    }

    #[test]
    fn separation_validation_models_and_modes() {
        let wav = touch_temp("tema con espacios.mp3", b"ID3....");
        let prepared = prepare_separate(
            &SeparateInput {
                input: wav.to_string_lossy().to_string(),
                output_dir: Some("C:/salida".into()),
                model: "htdemucs".into(),
                mode: "two_stems".into(),
                quality: Some("fast".into()),
                format: Some("FLAC".into()),
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap();
        assert_eq!(prepared.model, "htdemucs");
        assert_eq!(prepared.mode, "two_stems");
        assert_eq!(prepared.quality, "fast");
        assert_eq!(prepared.format, "flac");
        assert_eq!(prepared.output_dir, PathBuf::from("C:/salida"));
        assert!(!prepared.base_name.is_empty());

        let six_fail = prepare_separate(
            &SeparateInput {
                input: wav.to_string_lossy().to_string(),
                model: "htdemucs".into(),
                mode: "six_stems".into(),
                ..SeparateInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(six_fail.contains("6 pistas"), "{six_fail}");

        let six_ok = prepare_separate(
            &SeparateInput {
                input: wav.to_string_lossy().to_string(),
                model: "htdemucs_6s".into(),
                mode: "six_stems".into(),
                quality: Some("high".into()),
                format: Some("mp3".into()),
                output_dir: None,
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap();
        assert_eq!(six_ok.model, "htdemucs_6s");
        assert_eq!(six_ok.output_dir, PathBuf::from("C:/fallback"));

        let bad_model = prepare_separate(
            &SeparateInput {
                input: wav.to_string_lossy().to_string(),
                model: "mdx_extra".into(),
                ..SeparateInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(bad_model.contains("no disponible"), "{bad_model}");

        let bad_quality = prepare_separate(
            &SeparateInput {
                input: wav.to_string_lossy().to_string(),
                model: "htdemucs".into(),
                mode: "four_stems".into(),
                quality: Some("ultra".into()),
                ..SeparateInput::default()
            },
            PathBuf::from("C:/fallback"),
        )
        .unwrap_err()
        .to_string();
        assert!(bad_quality.contains("Calidad"), "{bad_quality}");
        let _ = fs::remove_dir_all(wav.parent().unwrap());
    }

    #[test]
    fn models_modes_and_manifest_are_consistent() {
        for spec in DEMUCS_MODELS {
            let modes = separation_modes(spec.id);
            assert!(!modes.is_empty());
            assert!(modes.iter().any(|m| m["id"] == "two_stems"));
            assert!(modes.iter().any(|m| m["id"] == "four_stems"));
            let has_six = modes.iter().any(|m| m["id"] == "six_stems");
            assert_eq!(has_six, spec.id == "htdemucs_6s");
            if spec.id == "htdemucs_6s" {
                assert!(spec.sources.contains(&"guitar"));
                assert!(spec.sources.contains(&"piano"));
            } else {
                assert!(!spec.sources.contains(&"guitar"));
            }
        }
        // Los hashes del codigo deben coincidir con el manifiesto de modelos.
        let manifest_raw = include_str!("../../engines/audio_models/manifest.json");
        let manifest: Value = serde_json::from_str(manifest_raw).unwrap();
        for spec in DEMUCS_MODELS {
            let entry = manifest["models"]
                .as_object()
                .unwrap()
                .values()
                .find(|m| m["model"] == spec.id)
                .expect("modelo en manifiesto");
            assert_eq!(entry["size"].as_u64().unwrap(), spec.size);
            assert_eq!(entry["sha256"].as_str().unwrap(), spec.sha256);
            assert_eq!(
                entry["file"].as_str().unwrap(),
                format!("demucs/{}", spec.weights)
            );
        }
        let rn = manifest["models"]
            .as_object()
            .unwrap()
            .values()
            .find(|m| m["model"] == RNNOISE_MODEL_FILE)
            .expect("rnnoise en manifiesto");
        assert_eq!(rn["size"].as_u64().unwrap(), RNNOISE_MODEL_SIZE);
        assert_eq!(rn["sha256"].as_str().unwrap(), RNNOISE_MODEL_SHA256);
    }

    #[test]
    fn verify_model_file_checks_size_and_sha256() {
        let path = touch_temp("peso.bin", b"contenido-de-prueba");
        let size = b"contenido-de-prueba".len() as u64;
        let sha = sha256_file(&path).unwrap();
        verify_model_file(&path, size, Some(&sha)).unwrap();
        let err_size = verify_model_file(&path, size + 1, Some(&sha))
            .unwrap_err()
            .to_string();
        assert!(err_size.contains("tamano inesperado"), "{err_size}");
        let err_sha = verify_model_file(&path, size, Some("0000"))
            .unwrap_err()
            .to_string();
        assert!(err_sha.contains("SHA-256"), "{err_sha}");
        let missing = PathBuf::from("C:/no/existe/modelo.bin");
        assert!(verify_model_file(&missing, 10, Some("x")).is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
