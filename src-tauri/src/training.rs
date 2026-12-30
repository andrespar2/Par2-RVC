use crate::engine::{inspect_model, probe_engine};
use crate::error::{AppError, AppResult};
use crate::process;
use crate::rows::{get_character, get_dataset, get_model, get_training_job, list_training_jobs};
use crate::state::AppState;
use crate::storage::{
    atomic_write_json, canonical_or_absolute, clean_path, copy_atomic, now_iso, safe_file_name,
    sha256_file, slugify, Storage,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MAX_EPOCHS: u32 = 1200;

pub struct ActiveTraining {
    pub job_id: String,
    pub stdin: ChildStdin,
    pub cancel_sent: bool,
    pub pid: u32,
    pub process_id: String,
    pub cancel_requested_at: Option<Instant>,
}

pub struct TrainingManager {
    pub active: Mutex<Option<ActiveTraining>>,
}

impl TrainingManager {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }
    pub fn active_job_id(&self) -> Option<String> {
        self.active.lock().as_ref().map(|a| a.job_id.clone())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StartTrainingInput {
    pub character_id: Option<String>,
    pub character_name: String,
    pub description: Option<String>,
    pub dataset_id: String,
    pub epochs: u32,
    pub batch_size: u32,
    pub sample_rate: u32,
    #[serde(default = "default_save_every")]
    pub save_every: u32,
    #[serde(default = "default_true")]
    pub keep_latest: bool,
    #[serde(default)]
    pub cache_gpu: bool,
    #[serde(default = "default_device")]
    pub device: String,
    #[serde(default = "default_segment")]
    pub segment_seconds: f32,
    #[serde(default = "default_workers")]
    pub num_workers: u32,
    #[serde(default)]
    pub gpu_index: u32,
}

fn default_save_every() -> u32 {
    5
}
fn default_true() -> bool {
    true
}
fn default_device() -> String {
    "auto".into()
}
fn default_segment() -> f32 {
    3.7
}
fn default_workers() -> u32 {
    1
}

/// Peso de cada etapa en el progreso general. La suma maxima durante la ejecucion es 0.99:
/// el 100 % solo se alcanza cuando el modelo se ha exportado y verificado (status completed).
fn stage_bounds(stage: &str) -> (f64, f64) {
    match stage {
        "preprocess" => (0.00, 0.05),
        "pitch" => (0.05, 0.11),
        "hubert" => (0.16, 0.18),
        "prepare" => (0.34, 0.02),
        "train" => (0.36, 0.54),
        "export" => (0.90, 0.02),
        "index" => (0.92, 0.05),
        "verify" => (0.97, 0.02),
        _ => (0.0, 0.0),
    }
}

const RUNNING_PROGRESS_CAP: f64 = 0.99;

fn clamp_running(value: f64) -> f64 {
    value.clamp(0.0, RUNNING_PROGRESS_CAP)
}

/// Progreso general a partir de un evento `stage`.
/// En error/cancelado devuelve `None` para conservar el ultimo progreso real y no retroceder.
fn stage_progress_for(status: &str, base: f64, weight: f64, fraction: f64) -> Option<f64> {
    match status {
        "error" | "cancelled" => None,
        "done" => Some(clamp_running(base + weight)),
        _ => Some(clamp_running(base + weight * fraction)),
    }
}

fn phase_progress_before(phases: &Value, id: &str) -> Option<f64> {
    phases
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(id))
        })
        .and_then(|p| p.get("progress").and_then(|v| v.as_f64()))
}

pub const PHASE_IDS: [&str; 8] = [
    "preprocess",
    "pitch",
    "hubert",
    "prepare",
    "train",
    "export",
    "index",
    "verify",
];

fn phase_label(id: &str) -> &'static str {
    match id {
        "preprocess" => "Preparación del dataset (audio)",
        "pitch" => "Extracción de pitch (AstraF0)",
        "hubert" => "Extracción de características (HuBERT)",
        "prepare" => "Lista de entrenamiento y configuración",
        "train" => "Entrenamiento",
        "export" => "Generación del modelo de inferencia",
        "index" => "Índice FAISS",
        "verify" => "Verificación de artefactos",
        _ => "Motor",
    }
}

fn fresh_phases() -> Value {
    Value::Array(
        PHASE_IDS
            .iter()
            .map(|id| {
                json!({
                    "id": id,
                    "label": phase_label(id),
                    "status": "pending",
                    "progress": 0.0,
                    "detail": "",
                })
            })
            .collect(),
    )
}

fn set_phase(phases: &mut Value, id: &str, status: &str, progress: f64, detail: &str) {
    let progress = progress.clamp(0.0, 1.0);
    if let Some(list) = phases.as_array_mut() {
        if let Some(item) = list
            .iter_mut()
            .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(id))
        {
            item["status"] = json!(status);
            item["progress"] = json!(progress);
            if !detail.is_empty() {
                item["detail"] = json!(detail);
            }
            return;
        }
        list.push(json!({
            "id": id,
            "label": phase_label(id),
            "status": status,
            "progress": progress,
            "detail": detail,
        }));
    }
}

/// Marca como finalizadas todas las fases pendientes/en curso tras completar el trabajo.
fn mark_all_phases_done(phases: &mut Value) {
    if let Some(list) = phases.as_array_mut() {
        for item in list.iter_mut() {
            item["status"] = json!("done");
            item["progress"] = json!(1.0);
        }
    }
}

/// Al fallar o cancelarse, marca las fases no completadas con el estado final.
fn mark_unfinished_phases(phases: &mut Value, status: &str) {
    if let Some(list) = phases.as_array_mut() {
        for item in list.iter_mut() {
            let current = item
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("pending");
            if current != "done" {
                item["status"] = json!(status);
            }
        }
    }
}

fn update_phases(state: &AppState, job_id: &str, phases: &Value) {
    let db = state.db();
    let _ = db.lock().execute(
        "UPDATE training_jobs SET phases_json = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![phases.to_string(), now_iso(), job_id],
    );
}

fn update_job(
    state: &AppState,
    job_id: &str,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    conn.execute(sql, params)?;
    Ok(())
}

fn emit_job(state: &AppState, job_id: &str) {
    let db = state.db();
    let job = {
        let conn = db.lock();
        get_training_job(&conn, job_id).ok().flatten()
    };
    if let Some(job) = job {
        state.emit("training://progress", json!({ "job": job }));
    }
}

fn persist_progress(
    state: &AppState,
    job_id: &str,
    status: Option<&str>,
    stage: Option<&str>,
    progress: Option<f64>,
    epoch: Option<i64>,
    total_epochs: Option<i64>,
    losses: Option<&str>,
    eta: Option<Option<f64>>,
    elapsed: Option<f64>,
    message: Option<&str>,
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    let now = now_iso();
    let mut sets: Vec<String> = vec!["updated_at = ?1".into()];
    let mut values: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Text(now)];
    macro_rules! push {
        ($col:expr, $val:expr) => {{
            values.push($val);
            sets.push(format!("{} = ?{}", $col, values.len()));
        }};
    }
    if let Some(v) = status {
        push!("status", rusqlite::types::Value::Text(v.to_string()));
    }
    if let Some(v) = stage {
        push!("stage", rusqlite::types::Value::Text(v.to_string()));
    }
    if let Some(v) = progress {
        push!("progress", rusqlite::types::Value::Real(v.clamp(0.0, 1.0)));
    }
    if let Some(v) = epoch {
        push!("current_epoch", rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = total_epochs {
        push!("total_epochs", rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = losses {
        push!("losses_json", rusqlite::types::Value::Text(v.to_string()));
    }
    if let Some(v) = eta {
        push!(
            "eta_seconds",
            match v {
                Some(x) => rusqlite::types::Value::Real(x),
                None => rusqlite::types::Value::Null,
            }
        );
    }
    if let Some(v) = elapsed {
        push!("elapsed_seconds", rusqlite::types::Value::Real(v));
    }
    if let Some(v) = message {
        push!("message", rusqlite::types::Value::Text(v.to_string()));
    }
    values.push(rusqlite::types::Value::Text(job_id.to_string()));
    let sql = format!(
        "UPDATE training_jobs SET {} WHERE id = ?{}",
        sets.join(", "),
        values.len()
    );
    let refs: Vec<&dyn rusqlite::ToSql> =
        values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    conn.execute(&sql, refs.as_slice())?;
    Ok(())
}

fn read_config(config_path: &Path) -> AppResult<Value> {
    let text = fs::read_to_string(config_path).map_err(|e| {
        AppError::Message(format!(
            "No se pudo leer la configuracion del entrenamiento: {e}"
        ))
    })?;
    Ok(serde_json::from_str(&text)?)
}

pub fn start_training(
    state: &Arc<AppState>,
    input: StartTrainingInput,
) -> AppResult<crate::models::TrainingJob> {
    if let Some(active) = state.training.active_job_id() {
        return Err(AppError::Message(format!(
            "Ya hay un entrenamiento en curso ({active}). Espera a que termine o cancelalo antes de iniciar otro."
        )));
    }
    crate::audio_tools::ensure_no_audio_job(state)?;
    state.check_engine_files()?;
    state.check_rvc_assets()?;
    if input.sample_rate == 48000 {
        for rel in [
            "assets/pretrained_v2/f0G48k.pth",
            "assets/pretrained_v2/f0D48k.pth",
        ] {
            if !state.engine.rvc_dir.join(rel).is_file() {
                return Err(AppError::Message(format!(
                    "Falta el peso preentrenado {rel} para modelos de 48 kHz. Ejecuta scripts\\setup_engine.ps1."
                )));
            }
        }
    }
    let name = input.character_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Message(
            "El nombre del personaje es obligatorio.".into(),
        ));
    }
    if name.chars().count() > 80 {
        return Err(AppError::Message(
            "El nombre del personaje no puede superar 80 caracteres.".into(),
        ));
    }
    if input.epochs < 1 || input.epochs > MAX_EPOCHS {
        return Err(AppError::Message(format!(
            "El motor RVC admite entre 1 y {MAX_EPOCHS} epocas por entrenamiento (recibido: {}).",
            input.epochs
        )));
    }
    if input.batch_size < 1 || input.batch_size > 64 {
        return Err(AppError::Message(
            "El tamano de batch debe estar entre 1 y 64.".into(),
        ));
    }
    if input.sample_rate != 40000 && input.sample_rate != 48000 {
        return Err(AppError::Message(
            "La frecuencia de muestreo debe ser 40000 o 48000 Hz.".into(),
        ));
    }
    if input.save_every < 1 || input.save_every > input.epochs {
        return Err(AppError::Message(
            "La frecuencia de guardado de checkpoints debe estar entre 1 y el total de epocas."
                .into(),
        ));
    }
    if !(0.5..=30.0).contains(&input.segment_seconds) {
        return Err(AppError::Message(
            "La duracion de segmento debe estar entre 0.5 y 30 segundos.".into(),
        ));
    }
    if input.num_workers < 1 || input.num_workers > 8 {
        return Err(AppError::Message(
            "Los procesos de preprocesado deben estar entre 1 y 8.".into(),
        ));
    }
    let device = input.device.to_lowercase();
    if !["auto", "cpu", "gpu"].contains(&device.as_str()) {
        return Err(AppError::Message(
            "Dispositivo de entrenamiento invalido (auto, cpu o gpu).".into(),
        ));
    }
    if device == "gpu" {
        if let Some(probe) = state.engine_probe.read().clone() {
            if probe.get("cuda_available").and_then(|v| v.as_bool()) != Some(true) {
                return Err(AppError::Message(
                    "No hay una GPU NVIDIA con CUDA utilizable en el motor. Cambia el dispositivo a CPU o Auto.".into(),
                ));
            }
        } else if crate::engine::which("nvidia-smi").is_none() {
            return Err(AppError::Message(
                "No se detecto una GPU NVIDIA/CUDA en este equipo. Cambia el dispositivo a CPU o Auto.".into(),
            ));
        }
    }

    let db = state.db();
    let dataset = {
        let conn = db.lock();
        get_dataset(&conn, &input.dataset_id)?
            .ok_or_else(|| AppError::Message("El dataset seleccionado no existe.".into()))?
    };
    if !dataset.consent {
        return Err(AppError::Message(
            "El dataset no tiene confirmacion de derechos de uso. Importalo de nuevo aceptando la declaracion.".into(),
        ));
    }
    let audio_dir = PathBuf::from(&dataset.folder_path);
    let has_audio = fs::read_dir(&audio_dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .any(|e| e.path().extension().and_then(|x| x.to_str()) == Some("wav"))
        })
        .unwrap_or(false);
    if !has_audio {
        return Err(AppError::Message(
            "La carpeta del dataset no contiene audios WAV. Reimporta el dataset.".into(),
        ));
    }

    // Personaje: usar el indicado, buscar por nombre o crear uno nuevo.
    let character = {
        let conn = db.lock();
        let mut character = if let Some(cid) = input.character_id.as_ref().filter(|s| !s.is_empty())
        {
            get_character(&conn, cid)?
                .ok_or_else(|| AppError::Message("El personaje seleccionado no existe.".into()))?
        } else {
            let existing = crate::rows::list_characters(&conn)?
                .into_iter()
                .find(|c| c.name.eq_ignore_ascii_case(&name));
            match existing {
                Some(c) => c,
                None => {
                    let cid = uuid::Uuid::new_v4().to_string();
                    let now = now_iso();
                    conn.execute(
                        "INSERT INTO characters(id, name, description, tags, status, created_at, updated_at) VALUES (?1,?2,?3,'[]','training',?4,?4)",
                        rusqlite::params![cid, name, input.description.clone().unwrap_or_default(), now],
                    )?;
                    get_character(&conn, &cid)?
                        .ok_or_else(|| AppError::Message("No se pudo crear el personaje.".into()))?
                }
            }
        };
        if character.name != name && input.character_id.is_none() {
            // Nombre distinto al del personaje existente: se mantiene el personaje elegido.
        }
        if let Some(desc) = input.description.as_ref().filter(|d| !d.trim().is_empty()) {
            if character.description.trim().is_empty() {
                let now = now_iso();
                conn.execute(
                    "UPDATE characters SET description = ?1, updated_at = ?2 WHERE id = ?3",
                    rusqlite::params![desc.trim(), now, character.id],
                )?;
                character.description = desc.trim().to_string();
            }
        }
        conn.execute(
            "UPDATE characters SET status = 'training', updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now_iso(), character.id],
        )?;
        character
    };

    let job_id = uuid::Uuid::new_v4().to_string();
    let exp_name = format!(
        "{}_{}",
        slugify(&name, "voz"),
        &job_id.replace('-', "")[..8]
    );
    let job_dir = state.storage().training_dir().join(&job_id);
    fs::create_dir_all(&job_dir)?;
    let log_path = job_dir.join("worker.log");
    let config_path = job_dir.join("job-config.json");
    let config = json!({
        "rvc_dir": clean_path(&state.engine.rvc_dir),
        "exp_name": exp_name,
        "raw_dir": clean_path(&audio_dir),
        "sample_rate": input.sample_rate,
        "version": "v2",
        "epochs": input.epochs,
        "batch_size": input.batch_size,
        "save_every": input.save_every,
        "keep_latest": input.keep_latest,
        "cache_gpu": input.cache_gpu,
        "device": device,
        "gpu_index": input.gpu_index,
        "segment_seconds": input.segment_seconds,
        "num_workers": input.num_workers,
        "resume": false,
        "log_path": clean_path(&log_path)
    });
    atomic_write_json(&config_path, &config)?;
    let params_json = serde_json::to_string(&json!({
        "input": input,
        "config": config,
        "engine_version": "RVC WebUI 918fd76 / worker 1.0.0",
        "save_interval_seconds": null
    }))?;
    let total_epochs = input.epochs as i64;
    let name_for_job = name.clone();
    {
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "INSERT INTO training_jobs(id, character_id, dataset_id, name, exp_name, params_json, status, stage, total_epochs, created_at, updated_at, message)
             VALUES (?1,?2,?3,?4,?5,?6,'preparing','preparing',?7,?8,?8,'Preparando entrenamiento...')",
            rusqlite::params![job_id, character.id, dataset.id, name_for_job, exp_name, params_json, total_epochs, now],
        )?;
    }
    state.log_activity(
        "training",
        "Entrenamiento iniciado",
        &format!(
            "{} · {} epocas · {} · batch {}",
            name,
            input.epochs,
            if input.sample_rate == 48000 {
                "48 kHz"
            } else {
                "40 kHz"
            },
            input.batch_size
        ),
        "info",
    );

    spawn_worker(Arc::clone(state), &job_id, &config_path)?;
    let conn = db.lock();
    get_training_job(&conn, &job_id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el trabajo creado.".into()))
}

fn spawn_worker(state: Arc<AppState>, job_id: &str, config_path: &Path) -> AppResult<()> {
    let mut cmd = state.engine.python_command("training_worker.py");
    cmd.arg(config_path)
        .current_dir(&state.engine.rvc_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Proceso registrado en el gestor central (CREATE_NO_WINDOW, PID, estado y salida).
    let (proc_id, mut child) = process::manager()
        .spawn_child("python-training", "Entrenamiento RVC", &mut cmd)
        .map_err(|e| {
            AppError::Message(format!(
                "No se pudo iniciar el proceso de entrenamiento: {e}"
            ))
        })?;
    let pid = child.id();
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        process::kill_tree(pid);
        process::finish_by_id(
            &proc_id,
            None,
            Some("No se pudieron abrir stdin/stdout/stderr del worker.".into()),
        );
        return Err(AppError::Message(
            "No se pudieron abrir los canales del worker de entrenamiento.".into(),
        ));
    };
    {
        let mut active = state.training.active.lock();
        *active = Some(ActiveTraining {
            job_id: job_id.to_string(),
            stdin,
            cancel_sent: false,
            pid,
            process_id: proc_id.clone(),
            cancel_requested_at: None,
        });
    }
    let phases_init = fresh_phases();
    {
        let db = state.db();
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "UPDATE training_jobs SET status = 'running', stage = 'starting', progress = 0.0, phases_json = ?3, message = 'Iniciando motor RVC...', started_at = COALESCE(started_at, ?1), finished_at = NULL, error = NULL, updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, job_id, phases_init.to_string()],
        )?;
    }
    emit_job(&state, job_id);

    let job_dir = state.storage().training_dir().join(job_id);
    let stderr_path = job_dir.join("worker-stderr.log");
    let job_id_owned = job_id.to_string();
    let stderr_handle = std::thread::spawn(move || {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&stderr_path)
            .ok();
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(f) = file.as_mut() {
                let _ = writeln!(f, "{line}");
            }
        }
    });

    let proc_id_for_thread = proc_id;
    let worker_pid_for_thread = pid;
    std::thread::spawn(move || {
        let mut result_event: Option<Value> = None;
        let mut last_error: Option<String> = None;
        let mut losses = serde_json::Map::new();
        let mut phases = fresh_phases();
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            let Some(payload) = trimmed.strip_prefix("PAR2_EVENT ") else {
                continue;
            };
            let event: Value = match serde_json::from_str(payload) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let kind = event.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match kind {
                "stage" => {
                    let stage = event.get("stage").and_then(|v| v.as_str()).unwrap_or("");
                    let st = event.get("status").and_then(|v| v.as_str()).unwrap_or("");
                    let fraction = event
                        .get("progress")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(if st == "done" { 1.0 } else { 0.0 })
                        .clamp(0.0, 1.0);
                    let (base, weight) = stage_bounds(stage);
                    let progress = stage_progress_for(st, base, weight, fraction);
                    let message = event.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    let stage_label = stage_to_spanish(stage);
                    let msg = if st == "running" {
                        format!("{stage_label}: en curso")
                    } else if st == "done" {
                        format!("{stage_label}: completada")
                    } else if message.is_empty() {
                        format!("{stage_label}: {st}")
                    } else {
                        message.to_string()
                    };
                    let status = match st {
                        "error" => "failed",
                        "cancelled" => "cancelled",
                        _ => "running",
                    };
                    let phase_status = match st {
                        "done" => "done",
                        "error" => "error",
                        "cancelled" => "cancelled",
                        _ => "running",
                    };
                    let phase_fraction = if st == "done" {
                        1.0
                    } else if matches!(st, "error" | "cancelled") {
                        phase_progress_before(&phases, stage).unwrap_or(fraction)
                    } else {
                        fraction
                    };
                    set_phase(&mut phases, stage, phase_status, phase_fraction, message);
                    update_phases(&state, &job_id_owned, &phases);
                    let _ = persist_progress(
                        &state,
                        &job_id_owned,
                        Some(status),
                        Some(stage),
                        progress,
                        None,
                        None,
                        None,
                        None,
                        event.get("elapsed_seconds").and_then(|v| v.as_f64()),
                        Some(&msg),
                    );
                    emit_job(&state, &job_id_owned);
                    if st == "cancelled" {
                        // El worker ya emitio el estado cancelado. Si su cierre tarda (p. ej.
                        // finalizacion de Python/PyTorch), terminar su arbol de forma proactiva
                        // para no dejar procesos residuales.
                        let state_kill = Arc::clone(&state);
                        let job_kill = job_id_owned.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(400));
                            let still_active = state_kill
                                .training
                                .active
                                .lock()
                                .as_ref()
                                .map(|a| a.job_id == job_kill && a.pid == worker_pid_for_thread)
                                .unwrap_or(false);
                            if still_active {
                                let _ = process::kill_tree(worker_pid_for_thread);
                            }
                        });
                    }
                }
                "stage_progress" => {
                    let stage = event.get("stage").and_then(|v| v.as_str()).unwrap_or("");
                    let fraction = event
                        .get("progress")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    let (base, weight) = stage_bounds(stage);
                    let progress = clamp_running(base + weight * fraction);
                    let message = event.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    let percent = (fraction * 100.0).round() as i64;
                    let stage_label = stage_to_spanish(stage);
                    let msg = format!("{stage_label}: {percent} %");
                    set_phase(&mut phases, stage, "running", fraction, message);
                    update_phases(&state, &job_id_owned, &phases);
                    let _ = persist_progress(
                        &state,
                        &job_id_owned,
                        Some("running"),
                        Some(stage),
                        Some(progress),
                        None,
                        None,
                        None,
                        None,
                        event.get("elapsed_seconds").and_then(|v| v.as_f64()),
                        Some(&msg),
                    );
                    emit_job(&state, &job_id_owned);
                }
                "progress" => {
                    let fraction = event
                        .get("progress")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    let (base, weight) = stage_bounds("train");
                    let overall = clamp_running(base + weight * fraction);
                    let epoch = event.get("epoch").and_then(|v| v.as_i64()).unwrap_or(0);
                    let total = event.get("total_epochs").and_then(|v| v.as_i64());
                    let batch = event.get("batch").and_then(|v| v.as_i64());
                    let total_batches = event.get("total_batches").and_then(|v| v.as_i64());
                    for key in ["loss_disc", "loss_gen", "loss_fm", "loss_mel", "loss_kl"] {
                        if let Some(v) = event.get(key) {
                            if !v.is_null() {
                                losses.insert(key.to_string(), v.clone());
                            }
                        }
                    }
                    let eta = event.get("eta_seconds").and_then(|v| v.as_f64());
                    let elapsed = event.get("elapsed_seconds").and_then(|v| v.as_f64());
                    let losses_text = serde_json::to_string(&Value::Object(losses.clone()))
                        .unwrap_or_else(|_| "{}".into());
                    let checkpoint = event.get("checkpoint").filter(|v| v.is_object());
                    let phase_detail = match (epoch, total, batch, total_batches) {
                        (e, Some(t), Some(b), Some(tb)) if e > 0 => {
                            format!("Época {e}/{t} · batch {b}/{tb}")
                        }
                        (e, Some(t), _, _) if e > 0 => format!("Época {e}/{t}"),
                        _ => String::new(),
                    };
                    let message = if let Some(cp) = checkpoint {
                        format!(
                            "Checkpoint guardado: época {} · paso {}",
                            cp.get("epoch").and_then(|v| v.as_i64()).unwrap_or(epoch),
                            cp.get("step").and_then(|v| v.as_i64()).unwrap_or(0)
                        )
                    } else if epoch > 0 {
                        format!("Entrenando: época {epoch} de {}", total.unwrap_or(0))
                    } else {
                        "Entrenando...".to_string()
                    };
                    set_phase(&mut phases, "train", "running", fraction, &phase_detail);
                    update_phases(&state, &job_id_owned, &phases);
                    let _ = persist_progress(
                        &state,
                        &job_id_owned,
                        Some("running"),
                        Some("train"),
                        Some(overall),
                        Some(epoch),
                        total,
                        Some(&losses_text),
                        Some(eta),
                        elapsed,
                        Some(&message),
                    );
                    emit_job(&state, &job_id_owned);
                }
                "log" => {
                    let stage = event.get("stage").and_then(|v| v.as_str()).unwrap_or("");
                    let level = event
                        .get("level")
                        .and_then(|v| v.as_str())
                        .unwrap_or("info");
                    let message = event.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    state.emit(
                        "training://log",
                        json!({"jobId": job_id_owned, "stage": stage, "level": level, "message": message, "createdAt": now_iso()}),
                    );
                }
                "control" => {
                    let ctrl = event.get("state").and_then(|v| v.as_str()).unwrap_or("");
                    let (status, message) = match ctrl {
                        "paused" => ("paused", "Entrenamiento pausado"),
                        "running" => ("running", "Entrenamiento reanudado"),
                        "cancelling" => ("cancelling", "Cancelando entrenamiento..."),
                        _ => ("running", ""),
                    };
                    let _ = persist_progress(
                        &state,
                        &job_id_owned,
                        Some(status),
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        Some(message),
                    );
                    emit_job(&state, &job_id_owned);
                }
                "error" => {
                    let message = event
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Error desconocido del motor");
                    last_error = Some(message.to_string());
                }
                "result" => {
                    result_event = Some(event);
                }
                _ => {}
            }
        }
        let exit = child.wait();
        let exit_code_opt = exit.as_ref().ok().and_then(|s| s.code());
        let exit_code = exit_code_opt.unwrap_or(-1);
        let _ = stderr_handle.join();
        let cancel_sent = {
            let mut active = state.training.active.lock();
            if active
                .as_ref()
                .map(|a| a.job_id == job_id_owned)
                .unwrap_or(false)
            {
                let a = active.take().unwrap();
                a.cancel_sent
            } else {
                false
            }
        };

        let status_after_exit = {
            let db = state.db();
            let conn = db.lock();
            let result = get_training_job(&conn, &job_id_owned)
                .ok()
                .flatten()
                .map(|j| j.status);
            result
        };
        if let Some(result) = result_event {
            if exit_code == 0 && result.get("type").and_then(|v| v.as_str()) == Some("result") {
                process::finish_by_id(&proc_id_for_thread, exit_code_opt, None);
                if let Err(err) = finalize_training_success(&state, &job_id_owned, &result) {
                    let message = format!(
                        "El entrenamiento finalizo pero no se pudo exportar el modelo: {err}"
                    );
                    mark_unfinished_phases(&mut phases, "error");
                    set_phase(&mut phases, "verify", "error", 0.0, &message);
                    update_phases(&state, &job_id_owned, &phases);
                    let _ = persist_progress(
                        &state,
                        &job_id_owned,
                        Some("failed"),
                        Some("export"),
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        Some(&message),
                    );
                    {
                        let db = state.db();
                        let conn = db.lock();
                        let _ = conn.execute(
                            "UPDATE training_jobs SET error = ?1, finished_at = ?2, updated_at = ?2 WHERE id = ?3",
                            rusqlite::params![message, now_iso(), &job_id_owned],
                        );
                    }
                    state.log_activity("training", "Error al exportar modelo", &message, "error");
                    emit_job(&state, &job_id_owned);
                    state.emit(
                        "training://completed",
                        json!({"jobId": job_id_owned, "status": "failed", "error": message}),
                    );
                }
                return;
            }
        }
        let cancelled =
            cancel_sent || status_after_exit.as_deref() == Some("cancelled") || exit_code == 130;
        let status = if cancelled { "cancelled" } else { "failed" };
        let message = if cancelled {
            "Entrenamiento cancelado. El trabajo local y los checkpoints se conservan.".to_string()
        } else {
            last_error.unwrap_or_else(|| {
                format!("El motor de entrenamiento termino con codigo {exit_code}.")
            })
        };
        process::finish_by_id(
            &proc_id_for_thread,
            exit_code_opt,
            Some(if cancelled {
                "Cancelado por el usuario".to_string()
            } else {
                message.clone()
            }),
        );
        mark_unfinished_phases(&mut phases, if cancelled { "cancelled" } else { "error" });
        update_phases(&state, &job_id_owned, &phases);
        {
            let db = state.db();
            let conn = db.lock();
            let now = now_iso();
            let _ = conn.execute(
                "UPDATE training_jobs SET status = ?1, message = ?2, error = ?3, finished_at = ?4, updated_at = ?4 WHERE id = ?5",
                rusqlite::params![status, message, if cancelled { None } else { Some(message.clone()) }, now, &job_id_owned],
            );
        }
        state.log_activity(
            "training",
            if cancelled {
                "Entrenamiento cancelado"
            } else {
                "Entrenamiento fallido"
            },
            &message,
            if cancelled { "warning" } else { "error" },
        );
        emit_job(&state, &job_id_owned);
        state.emit("training://completed", json!({"jobId": job_id_owned, "status": status, "error": if cancelled { Value::Null } else { Value::String(message) }}));
    });
    Ok(())
}

fn stage_to_spanish(stage: &str) -> &'static str {
    match stage {
        "preprocess" => "Preparación del dataset (audio)",
        "pitch" => "Extracción de pitch (AstraF0)",
        "hubert" => "Extracción de características (HuBERT)",
        "prepare" => "Lista de entrenamiento y configuración",
        "train" => "Entrenamiento",
        "export" => "Generación del modelo de inferencia",
        "index" => "Índice FAISS",
        "verify" => "Verificación de artefactos",
        _ => "Motor",
    }
}

fn finalize_training_success(state: &AppState, job_id: &str, result: &Value) -> AppResult<()> {
    let storage = state.storage();
    let db = state.db();
    let job = {
        let conn = db.lock();
        get_training_job(&conn, job_id)?
            .ok_or_else(|| AppError::Message("Trabajo de entrenamiento no encontrado.".into()))?
    };
    let raw_model = PathBuf::from(
        result
            .get("model_path")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    if !raw_model.is_file() {
        return Err(AppError::Message(
            "El archivo del modelo generado por RVC no existe.".into(),
        ));
    }
    let raw_index = result
        .get("index_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    let _ = persist_progress(
        state,
        job_id,
        Some("exporting"),
        Some("verify"),
        Some(0.985),
        None,
        None,
        None,
        None,
        result.get("total_elapsed_seconds").and_then(|v| v.as_f64()),
        Some("Exportando modelo e indice al almacenamiento..."),
    );
    emit_job(state, job_id);

    let model_id = uuid::Uuid::new_v4().to_string();
    let model_dir = storage.models_dir().join(&model_id);
    fs::create_dir_all(&model_dir)?;
    let exp_name = job.exp_name.clone();
    let model_dest = model_dir.join(format!("{exp_name}.pth"));
    copy_atomic(&raw_model, &model_dest)?;
    let mut index_dest: Option<PathBuf> = None;
    if let Some(raw_idx) = raw_index {
        let dest = model_dir.join(format!("{exp_name}.index"));
        copy_atomic(&raw_idx, &dest)?;
        index_dest = Some(dest);
    }
    let inspect = inspect_model(&state.engine, &model_dest, index_dest.as_deref());
    if inspect.get("valid").and_then(|v| v.as_bool()) != Some(true) {
        let _ = fs::remove_dir_all(&model_dir);
        return Err(AppError::Message(format!(
            "El modelo generado no paso la validacion RVC: {}",
            inspect
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("desconocido")
        )));
    }
    let sha256 = sha256_file(&model_dest)?;
    let size_bytes = fs::metadata(&model_dest)
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    let index_sha = match &index_dest {
        Some(p) => Some(sha256_file(p)?),
        None => None,
    };
    let index_size = index_dest
        .as_ref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    let version = inspect
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("v2")
        .to_string();
    let sample_rate = inspect
        .get("sample_rate")
        .and_then(|v| v.as_i64())
        .unwrap_or(
            job.params
                .pointer("/input/sampleRate")
                .and_then(|v| v.as_i64())
                .unwrap_or(40000),
        );
    let info = inspect
        .get("info")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let speaker_count = inspect
        .get("speaker_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);

    // Copiar checkpoints y metadatos del experimento para reanudar/auditar.
    let checkpoint_dir = storage.training_dir().join(job_id).join("checkpoints");
    let mut copied_checkpoints: Vec<String> = Vec::new();
    if let Some(list) = result.get("checkpoint_files").and_then(|v| v.as_array()) {
        fs::create_dir_all(&checkpoint_dir)?;
        for item in list {
            if let Some(src) = item.as_str().map(PathBuf::from) {
                if src.is_file() {
                    if let Some(name) = src.file_name() {
                        let dest = checkpoint_dir.join(name);
                        if copy_atomic(&src, &dest).is_ok() {
                            copied_checkpoints
                                .push(safe_file_name(&name.to_string_lossy(), "checkpoint"));
                        }
                    }
                }
            }
        }
    }
    let exp_dir = result
        .get("experiment_dir")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    if let Some(exp) = &exp_dir {
        for name in ["config.json", "filelist.txt"] {
            let src = exp.join(name);
            if src.is_file() {
                let _ = copy_atomic(&src, &storage.training_dir().join(job_id).join(name));
            }
        }
    }
    let checkpoints_info = json!({
        "checkpointDir": clean_path(&checkpoint_dir),
        "checkpointFiles": copied_checkpoints,
        "experimentDir": exp_dir.as_ref().map(|p| clean_path(p)).unwrap_or_default(),
        "epochs": result.get("epochs"),
        "device": result.get("device"),
        "totalElapsedSeconds": result.get("total_elapsed_seconds"),
        "dataset": {
            "id": job.dataset_id,
            "name": job.name,
        }
    });
    let training_params = job.params.clone();
    let now = now_iso();
    let mut final_phases =
        if job.phases.is_array() && !job.phases.as_array().map(|a| a.is_empty()).unwrap_or(true) {
            job.phases.clone()
        } else {
            fresh_phases()
        };
    mark_all_phases_done(&mut final_phases);
    {
        let conn = db.lock();
        conn.execute(
            "INSERT INTO models(id, character_id, name, version, architecture, sample_rate, f0, file_path, index_path, sha256, index_sha256, size_bytes, index_size_bytes, engine_version, training_params, dataset_info, info, speaker_count, source, status, notes, created_at, updated_at)
             VALUES (?1,?2,?3,?4,'RVC',?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,'trained','ready','',?18,?18)",
            rusqlite::params![
                model_id,
                job.character_id,
                job.name,
                version,
                sample_rate,
                if inspect.get("f0").and_then(|v| v.as_i64()).unwrap_or(1) != 0 { 1 } else { 0 },
                clean_path(&model_dest),
                index_dest.as_ref().map(|p| clean_path(p)),
                sha256,
                index_sha,
                size_bytes,
                index_size,
                "RVC WebUI 918fd76 / Par2 worker 1.0.0",
                serde_json::to_string(&training_params)?,
                serde_json::to_string(&checkpoints_info)?,
                info,
                speaker_count,
                now,
            ],
        )?;
        if let Some(cid) = &job.character_id {
            conn.execute(
                "UPDATE characters SET active_model_id = ?1, status = 'ready', updated_at = ?2 WHERE id = ?3",
                rusqlite::params![model_id, now, cid],
            )?;
        }
        conn.execute(
            "UPDATE training_jobs SET status = 'completed', stage = 'completed', progress = 1.0, current_epoch = total_epochs, eta_seconds = 0, phases_json = ?4, model_id = ?1, message = 'Entrenamiento completado. Modelo listo para usar.', error = NULL, finished_at = ?2, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![model_id, now, job_id, final_phases.to_string()],
        )?;
    }
    state.log_activity(
        "training",
        "Entrenamiento completado",
        &format!(
            "{} · modelo {} · indice {}",
            job.name,
            &model_id[..8],
            if index_dest.is_some() {
                "generado"
            } else {
                "no generado"
            }
        ),
        "success",
    );
    emit_job(state, job_id);
    state.emit(
        "training://completed",
        json!({"jobId": job_id, "status": "completed", "modelId": model_id}),
    );
    Ok(())
}

pub fn send_control(state: &Arc<AppState>, job_id: &str, command: &str) -> AppResult<()> {
    if !["pause", "resume", "cancel"].contains(&command) {
        return Err(AppError::Message("Comando de control no soportado.".into()));
    }
    let mut active = state.training.active.lock();
    let Some(a) = active.as_mut() else {
        return Err(AppError::Message(
            "No hay ningun entrenamiento activo.".into(),
        ));
    };
    if a.job_id != job_id {
        return Err(AppError::Message(
            "El entrenamiento indicado no es el que esta en curso.".into(),
        ));
    }
    if command == "cancel" {
        if a.cancel_sent {
            return Ok(());
        }
        a.cancel_sent = true;
        a.cancel_requested_at = Some(std::time::Instant::now());
    }
    let line = format!("{command}\n");
    a.stdin
        .write_all(line.as_bytes())
        .and_then(|_| a.stdin.flush())
        .map_err(|e| AppError::Message(format!("No se pudo enviar el comando al motor: {e}")))?;
    if command == "cancel" {
        let job = job_id.to_string();
        let state_clone = Arc::clone(state);
        // Respaldo acotado: si el worker no termina en ~11 s, se mata su arbol de procesos
        // (sin taskkill) y el hilo sale en cuanto el trabajo deja de estar activo.
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(12);
            loop {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
                let (should_kill, pid) = {
                    let active = state_clone.training.active.lock();
                    match active.as_ref() {
                        Some(a) if a.job_id == job && a.cancel_sent => {
                            let expired = a
                                .cancel_requested_at
                                .map(|t| t.elapsed() >= Duration::from_secs(11))
                                .unwrap_or(false);
                            (expired, a.pid)
                        }
                        _ => break,
                    }
                };
                if should_kill {
                    process::kill_tree(pid);
                    break;
                }
            }
        });
    }
    Ok(())
}

/// Detiene el entrenamiento activo al cerrar la aplicacion: cancelacion cooperativa acotada y,
/// si no responde, terminacion del arbol de procesos.
pub fn shutdown_active(state: &Arc<AppState>) {
    let (job_id, pid) = {
        let mut active = state.training.active.lock();
        match active.as_mut() {
            Some(a) => {
                a.cancel_sent = true;
                if a.cancel_requested_at.is_none() {
                    a.cancel_requested_at = Some(Instant::now());
                }
                let _ = a.stdin.write_all(b"cancel\n");
                let _ = a.stdin.flush();
                (a.job_id.clone(), a.pid)
            }
            None => return,
        }
    };
    let deadline = Instant::now() + Duration::from_millis(1800);
    while Instant::now() < deadline {
        let still = state
            .training
            .active
            .lock()
            .as_ref()
            .map(|a| a.job_id == job_id)
            .unwrap_or(false);
        if !still {
            return;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    process::kill_tree(pid);
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        let still = state
            .training
            .active
            .lock()
            .as_ref()
            .map(|a| a.job_id == job_id)
            .unwrap_or(false);
        if !still {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn resume_training(
    state: &Arc<AppState>,
    job_id: &str,
) -> AppResult<crate::models::TrainingJob> {
    if let Some(active) = state.training.active_job_id() {
        return Err(AppError::Message(format!(
            "Ya hay un entrenamiento en curso ({active})."
        )));
    }
    let db = state.db();
    let job = {
        let conn = db.lock();
        get_training_job(&conn, job_id)?
            .ok_or_else(|| AppError::Message("Trabajo de entrenamiento no encontrado.".into()))?
    };
    if job.status == "completed" {
        return Err(AppError::Message(
            "Este entrenamiento ya se completo.".into(),
        ));
    }
    if ["running", "preparing", "paused", "cancelling", "exporting"].contains(&job.status.as_str())
    {
        return Err(AppError::Message(
            "El entrenamiento sigue activo; espera o cancelalo antes de reanudar.".into(),
        ));
    }
    let job_dir = state.storage().training_dir().join(job_id);
    let config_path = job_dir.join("job-config.json");
    if !config_path.is_file() {
        return Err(AppError::Message(
            "No se encontro job-config.json para reanudar este entrenamiento.".into(),
        ));
    }
    let mut config = read_config(&config_path)?;
    let raw_dir = config
        .get("raw_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if !Path::new(&raw_dir).is_dir() {
        return Err(AppError::Message(format!(
            "La carpeta del dataset original ya no existe ({raw_dir}). No se puede reanudar."
        )));
    }
    config["resume"] = json!(true);
    atomic_write_json(&config_path, &config)?;
    {
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "UPDATE training_jobs SET status = 'preparing', stage = 'preparing', message = 'Reanudando desde el ultimo checkpoint...', error = NULL, finished_at = NULL, updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, job_id],
        )?;
    }
    emit_job(state, job_id);
    if let Err(e) = spawn_worker(Arc::clone(state), job_id, &config_path) {
        let _ = persist_progress(
            state,
            job_id,
            Some("interrupted"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&format!("No se pudo reanudar: {e}")),
        );
        return Err(e);
    }
    state.log_activity(
        "training",
        "Entrenamiento reanudado",
        &format!("{} · desde checkpoint", job.name),
        "info",
    );
    let conn = db.lock();
    get_training_job(&conn, job_id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el trabajo.".into()))
}

pub fn training_snapshot(state: &AppState) -> AppResult<Value> {
    let db = state.db();
    let conn = db.lock();
    let jobs = list_training_jobs(&conn, 100)?;
    let active_job_id = state.training.active_job_id();
    Ok(json!({
        "jobs": jobs,
        "activeJobId": active_job_id,
        "maxEpochs": MAX_EPOCHS
    }))
}

/// Utilidad de diagnostico: sonda directa sin cache (usada por pruebas).
pub fn probe_for_tests(engine: &crate::engine::EnginePaths) -> Value {
    let _ = canonical_or_absolute(&engine.rvc_dir);
    probe_engine(engine)
}

pub fn job_by_id(state: &AppState, id: &str) -> AppResult<Option<crate::models::TrainingJob>> {
    let db = state.db();
    let conn = db.lock();
    get_training_job(&conn, id)
}

#[allow(dead_code)]
pub fn model_exists(state: &AppState, id: &str) -> bool {
    let db = state.db();
    let conn = db.lock();
    matches!(get_model(&conn, id), Ok(Some(_)))
}

#[allow(dead_code)]
pub fn storage_of(state: &AppState) -> Storage {
    state.storage()
}

#[allow(dead_code)]
pub fn unused_map() -> HashMap<String, String> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_keeps_value_on_error_or_cancel_and_caps_running() {
        let (base, weight) = stage_bounds("train");
        let running = stage_progress_for("running", base, weight, 0.5).unwrap();
        assert!((running - 0.63).abs() < 1e-9, "running={running}");
        let done = stage_progress_for("done", base, weight, 0.0).unwrap();
        assert!((done - 0.90).abs() < 1e-9, "done={done}");
        // Cancelar o fallar no debe hacer retroceder el progreso.
        assert_eq!(stage_progress_for("cancelled", base, weight, 0.0), None);
        assert_eq!(stage_progress_for("error", base, weight, 0.0), None);
        // Mientras se ejecuta nunca se alcanza 1.0.
        let (b, w) = stage_bounds("verify");
        assert!(stage_progress_for("done", b, w, 1.0).unwrap() <= 0.99);
        // Fases: todas empiezan pendientes y se marcan completadas al finalizar.
        let mut phases = fresh_phases();
        assert_eq!(phases.as_array().unwrap().len(), 8);
        set_phase(&mut phases, "train", "running", 0.5, "epoca 1/2");
        assert_eq!(phase_progress_before(&phases, "train"), Some(0.5));
        mark_unfinished_phases(&mut phases, "cancelled");
        assert_eq!(phase_progress_before(&phases, "train"), Some(0.5));
        mark_all_phases_done(&mut phases);
        assert!(phases
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["status"] == "done"));
    }
}
