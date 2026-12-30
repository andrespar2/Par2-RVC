use crate::audio::{encode_output, probe_audio};
use crate::error::{AppError, AppResult};
use crate::models::Model;
use crate::process;
use crate::rows::get_model;
use crate::state::AppState;
use crate::storage::{clean_path, now_iso, safe_file_name, sha256_file, slugify, unique_path};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct ConversionParams {
    pub pitch: i32,
    pub index_rate: f32,
    pub protect: f32,
    pub rms_mix_rate: f32,
}

impl Default for ConversionParams {
    fn default() -> Self {
        Self {
            pitch: 0,
            index_rate: 0.5,
            protect: 0.33,
            rms_mix_rate: 1.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConvertInput {
    pub files: Vec<String>,
    pub model_id: String,
    #[serde(default)]
    pub params: ConversionParams,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub suffix: Option<String>,
}

fn default_format() -> String {
    "wav".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversionResult {
    pub input_path: String,
    pub output_path: Option<String>,
    pub format: String,
    pub status: String,
    pub error: Option<String>,
    pub duration: f64,
    pub elapsed_ms: u64,
    pub recording_id: Option<String>,
}

pub fn validate_conversion_params(params: &ConversionParams) -> AppResult<()> {
    if !(-24..=24).contains(&params.pitch) {
        return Err(AppError::Message(
            "El pitch debe estar entre -24 y +24 semitonos.".into(),
        ));
    }
    if !(0.0..=1.0).contains(&params.index_rate) {
        return Err(AppError::Message(
            "El indice de busqueda debe estar entre 0 y 1.".into(),
        ));
    }
    if !(0.0..=0.5).contains(&params.protect) {
        return Err(AppError::Message(
            "La proteccion de consonantes debe estar entre 0 y 0.5.".into(),
        ));
    }
    if !(0.0..=1.0).contains(&params.rms_mix_rate) {
        return Err(AppError::Message(
            "La mezcla RMS debe estar entre 0 y 1.".into(),
        ));
    }
    Ok(())
}

/// Comprueba existencia y SHA-256 antes de usar un modelo.
pub fn load_and_verify_model(state: &AppState, model_id: &str) -> AppResult<Model> {
    let model = {
        let db = state.db();
        let conn = db.lock();
        get_model(&conn, model_id)?
            .ok_or_else(|| AppError::Message("El modelo seleccionado no existe.".into()))?
    };
    let path = PathBuf::from(&model.file_path);
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el archivo del modelo: {}",
            model.file_path
        )));
    }
    if let Some(expected) = model.sha256.as_ref().filter(|s| !s.is_empty()) {
        let actual = sha256_file(&path)?;
        if !expected.eq_ignore_ascii_case(&actual) {
            let db = state.db();
            let _ = db.lock().execute(
                "UPDATE models SET status = 'corrupt' WHERE id = ?1",
                rusqlite::params![model.id],
            );
            return Err(AppError::Message(format!(
                "El modelo «{}» no supera la comprobacion de integridad (SHA-256 distinto). No se usara. Reimportalo o vuelve a entrenarlo.",
                model.name
            )));
        }
    }
    if let Some(index) = model.index_path.as_ref().filter(|p| !p.is_empty()) {
        let ip = PathBuf::from(index);
        if !ip.is_file() {
            return Err(AppError::Message(format!(
                "El indice FAISS del modelo «{}» no existe ({}).",
                model.name, index
            )));
        }
        if let Some(expected) = model.index_sha256.as_ref().filter(|s| !s.is_empty()) {
            let actual = sha256_file(&ip)?;
            if !expected.eq_ignore_ascii_case(&actual) {
                return Err(AppError::Message(format!(
                    "El indice FAISS del modelo «{}» no supera la comprobacion de integridad.",
                    model.name
                )));
            }
        }
    }
    Ok(model)
}

fn device_mode_for_engine(state: &AppState) -> AppResult<String> {
    let mode = state.settings().engine_mode.to_lowercase();
    if mode == "gpu" {
        if let Some(probe) = state.engine_probe.read().clone() {
            let cuda = probe
                .get("cuda_available")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let dml = probe
                .get("directml_available")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !cuda && !dml {
                return Err(AppError::Message(
                    "El modo de motor esta en GPU pero no hay CUDA ni DirectML disponibles. Cambia el modo a Auto o CPU en Configuracion.".into(),
                ));
            }
        }
        Ok("gpu".into())
    } else if mode == "cpu" {
        Ok("cpu".into())
    } else {
        // auto: CUDA si existe; en caso contrario CPU (DirectML solo en modo GPU explicito).
        Ok("auto".into())
    }
}

/// Ejecuta la inferencia RVC real (CLI oficial) sobre un archivo y escribe un WAV temporal.
pub fn run_rvc_cli(
    state: &AppState,
    model: &Model,
    input: &Path,
    output_wav: &Path,
    params: &ConversionParams,
) -> AppResult<()> {
    state.check_engine_files()?;
    validate_conversion_params(params)?;
    let mode = device_mode_for_engine(state)?;
    let index_path = model
        .index_path
        .clone()
        .filter(|p| !p.is_empty() && Path::new(p).is_file());
    if params.index_rate > 0.0 && index_path.is_none() {
        return Err(AppError::Message(
            "El modelo no tiene indice FAISS y el indice de busqueda es mayor que 0. Baja el indice a 0 para convertir.".into(),
        ));
    }
    if let Some(parent) = output_wav.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut cmd = state.engine.python_command("offline_convert.py");
    cmd.arg("--device-mode")
        .arg(&mode)
        .arg("--model")
        .arg(clean_path(Path::new(&model.file_path)))
        .arg("--input")
        .arg(clean_path(input));
    if params.index_rate > 0.0 {
        if let Some(idx) = &index_path {
            cmd.arg("--index").arg(clean_path(Path::new(idx)));
        }
    }
    cmd.arg("--index-rate")
        .arg(format!("{:.4}", params.index_rate))
        .arg("--pitch")
        .arg(params.pitch.to_string())
        .arg("--protect")
        .arg(format!("{:.4}", params.protect))
        .arg("--rms-mix-rate")
        .arg(format!("{:.4}", params.rms_mix_rate))
        .arg("--format")
        .arg("wav")
        .arg("--output")
        .arg(clean_path(output_wav))
        .arg("--overwrite");
    let out = process::manager()
        .run_command(
            "python-offline-convert",
            "Conversion RVC de audio",
            &mut cmd,
            None,
            Duration::from_secs(1800),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar el motor RVC: {e}")))?;
    if out.timed_out {
        return Err(AppError::Message(
            "La conversion RVC supero el tiempo maximo de espera (30 minutos) y se detuvo.".into(),
        ));
    }
    if !out.success {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = stderr
            .lines()
            .chain(stdout.lines())
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(AppError::Message(format!(
            "El motor RVC fallo (codigo {}): {}",
            out.status_code.unwrap_or(-1),
            if tail.is_empty() {
                "sin detalle".to_string()
            } else {
                tail.join(" | ")
            }
        )));
    }
    if !output_wav.is_file() || fs::metadata(output_wav).map(|m| m.len()).unwrap_or(0) < 1000 {
        return Err(AppError::Message(
            "El motor RVC termino sin generar el audio de salida. Revisa el modelo y el archivo de entrada.".into(),
        ));
    }
    Ok(())
}

pub fn convert_files_blocking(state: &Arc<AppState>, input: ConvertInput) -> AppResult<Value> {
    crate::audio_tools::ensure_no_audio_job(state)?;
    validate_conversion_params(&input.params)?;
    if input.files.is_empty() {
        return Err(AppError::Message(
            "Agrega al menos un archivo de audio para convertir.".into(),
        ));
    }
    let format = input.format.to_lowercase();
    if !["wav", "mp3", "flac"].contains(&format.as_str()) {
        return Err(AppError::Message(
            "Formato de salida no soportado. Usa WAV, MP3 o FLAC.".into(),
        ));
    }
    let model = load_and_verify_model(state, &input.model_id)?;
    let storage = state.storage();
    let output_dir = match input
        .output_dir
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        Some(dir) => PathBuf::from(dir),
        None => storage.outputs_dir(),
    };
    fs::create_dir_all(&output_dir)?;
    let batch_id = uuid::Uuid::new_v4().to_string();
    let suffix = input
        .suffix
        .as_ref()
        .map(|s| slugify(s, ""))
        .filter(|s| !s.is_empty())
        .map(|s| format!("_{s}"))
        .unwrap_or_default();
    let model_slug = slugify(&model.name, "modelo");
    let tmp_dir = storage.tmp_dir().join(format!("convert-{batch_id}"));
    fs::create_dir_all(&tmp_dir)?;
    let total = input.files.len();
    let mut results: Vec<ConversionResult> = Vec::new();
    for (idx, file) in input.files.iter().enumerate() {
        let src = PathBuf::from(file);
        let label = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| file.clone());
        state.emit(
            "conversion://progress",
            json!({"batchId": batch_id, "index": idx, "total": total, "file": file, "status": "running", "message": format!("Convirtiendo {label}...")}),
        );
        let started = Instant::now();
        let stem = safe_file_name(
            &src.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "audio".into()),
            "audio",
        );
        let out_name = format!("{stem}_{model_slug}{suffix}.{format}");
        let mut dest = output_dir.join(&out_name);
        if dest.exists() {
            dest = unique_path(
                &output_dir,
                &format!("{stem}_{model_slug}{suffix}"),
                &format,
            );
        }
        let tmp_wav = tmp_dir.join(format!("out_{idx}.wav"));
        let outcome = (|| -> AppResult<(f64, Option<crate::models::Recording>)> {
            if !src.is_file() {
                return Err(AppError::Message(format!(
                    "El archivo de entrada no existe: {file}"
                )));
            }
            // Validar que ffprobe reconoce el audio antes de invocar al motor.
            let _in_info = probe_audio(&state.engine, &src)?;
            run_rvc_cli(state, &model, &src, &tmp_wav, &input.params)?;
            encode_output(&state.engine, &tmp_wav, &dest, &format)?;
            let info = probe_audio(&state.engine, &dest)?;
            let rec_id = uuid::Uuid::new_v4().to_string();
            let now = now_iso();
            let size = fs::metadata(&dest).map(|m| m.len() as i64).unwrap_or(0);
            let conversion_id = uuid::Uuid::new_v4().to_string();
            {
                let db = state.db();
                let conn = db.lock();
                conn.execute(
                    "INSERT INTO conversions(id, source_path, output_path, format, model_id, params_json, duration, elapsed_ms, status, created_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'completed',?9)",
                    rusqlite::params![
                        conversion_id, clean_path(&src), clean_path(&dest), format, model.id,
                        serde_json::to_string(&json!({
                            "pitch": input.params.pitch, "indexRate": input.params.index_rate,
                            "protect": input.params.protect, "rmsMixRate": input.params.rms_mix_rate,
                            "modelName": model.name, "characterId": model.character_id,
                            "format": format, "aiGenerated": true,
                        }))?, info.duration, started.elapsed().as_millis() as i64, now
                    ],
                )?;
                conn.execute(
                    "INSERT INTO recordings(id, title, file_path, duration, sample_rate, source, structure, character_id, model_id, ai_generated, size_bytes, tags, created_at)
                     VALUES (?1,?2,?3,?4,?5,'conversion',?6,?7,?8,1,?9,?10,?11)",
                    rusqlite::params![
                        rec_id, label.clone(), clean_path(&dest), info.duration, info.sample_rate as i64,
                        format!("formato:{format}"), model.character_id, model.id, size,
                        serde_json::to_string(&vec!["conversion", format.as_str(), "ia"])?, now
                    ],
                )?;
            }
            let db = state.db();
            let conn = db.lock();
            let rec = crate::rows::get_recording(&conn, &rec_id).ok().flatten();
            Ok((info.duration, rec))
        })();
        let _ = fs::remove_file(&tmp_wav);
        match outcome {
            Ok((duration, rec)) => {
                let elapsed = started.elapsed().as_millis() as u64;
                let output_path = clean_path(&dest);
                state.log_activity(
                    "conversion",
                    "Archivo convertido",
                    &format!(
                        "{} -> {} · modelo {} · {:.1} s",
                        label,
                        dest.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        model.name,
                        duration
                    ),
                    "success",
                );
                let _ = &rec;
                let result = ConversionResult {
                    input_path: file.clone(),
                    output_path: Some(output_path.clone()),
                    format: format.clone(),
                    status: "completed".into(),
                    error: None,
                    duration,
                    elapsed_ms: elapsed,
                    recording_id: rec.map(|r| r.id),
                };
                state.emit(
                    "conversion://progress",
                    json!({"batchId": batch_id, "index": idx, "total": total, "file": file, "status": "completed", "outputPath": output_path, "duration": duration, "elapsedMs": elapsed, "message": format!("{label} convertido")}),
                );
                results.push(result);
            }
            Err(e) => {
                let message = e.to_string();
                state.log_activity(
                    "conversion",
                    "Error al convertir",
                    &format!("{label}: {message}"),
                    "error",
                );
                state.emit(
                    "conversion://progress",
                    json!({"batchId": batch_id, "index": idx, "total": total, "file": file, "status": "failed", "message": message.clone()}),
                );
                results.push(ConversionResult {
                    input_path: file.clone(),
                    output_path: None,
                    format: format.clone(),
                    status: "failed".into(),
                    error: Some(message),
                    duration: 0.0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    recording_id: None,
                });
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp_dir);
    let completed = results.iter().filter(|r| r.status == "completed").count();
    let failed = results.len() - completed;
    state.emit(
        "conversion://completed",
        json!({"batchId": batch_id, "completed": completed, "failed": failed, "total": total}),
    );
    Ok(json!({
        "batchId": batch_id,
        "completed": completed,
        "failed": failed,
        "total": total,
        "results": results,
    }))
}
