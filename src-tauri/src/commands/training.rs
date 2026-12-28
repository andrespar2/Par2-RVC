use crate::audio::{normalize_to_dataset_wav, probe_audio};
use crate::error::{AppError, AppResult};
use crate::models::{Dataset, TrainingJob};
use crate::rows::{get_dataset, list_datasets as rows_list_datasets};
use crate::state::AppState;
use crate::storage::{clean_path, now_iso, safe_file_name};
use crate::training::{self, StartTrainingInput};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;
use walkdir::WalkDir;

const AUDIO_EXTENSIONS: [&str; 11] = [
    "wav", "mp3", "flac", "m4a", "ogg", "opus", "aac", "wma", "mp4", "mkv", "webm",
];

#[tauri::command]
pub fn scan_audio_folder(path: String) -> AppResult<Vec<String>> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(AppError::Message(
            "La carpeta seleccionada no existe.".into(),
        ));
    }
    let mut files: Vec<String> = Vec::new();
    for entry in WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let ext = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
            files.push(clean_path(entry.path()));
            if files.len() >= 500 {
                break;
            }
        }
    }
    files.sort();
    Ok(files)
}

#[tauri::command]
pub async fn import_dataset_files(
    state: State<'_, Arc<AppState>>,
    name: String,
    files: Vec<String>,
    consent: bool,
) -> AppResult<Dataset> {
    state.security.require_active()?;
    if !consent {
        return Err(AppError::Message(
            "Debes confirmar que tienes derechos y consentimiento para usar estos audios antes de importarlos.".into(),
        ));
    }
    if files.is_empty() {
        return Err(AppError::Message(
            "Selecciona al menos un archivo de audio.".into(),
        ));
    }
    if files.len() > 400 {
        return Err(AppError::Message(
            "Demasiados archivos en una sola importacion (maximo 400).".into(),
        ));
    }
    let state = Arc::clone(&state);
    let dataset_name = {
        let n = name.trim().to_string();
        if n.is_empty() {
            format!("Dataset {}", chrono::Local::now().format("%d/%m/%Y %H:%M"))
        } else if n.chars().count() > 90 {
            return Err(AppError::Message(
                "El nombre del dataset no puede superar 90 caracteres.".into(),
            ));
        } else {
            n
        }
    };
    tauri::async_runtime::spawn_blocking(move || -> AppResult<Dataset> {
        let id = uuid::Uuid::new_v4().to_string();
        let storage = state.storage();
        let dataset_dir = storage.datasets_dir().join(&id);
        let audio_dir = dataset_dir.join("audio");
        fs::create_dir_all(&audio_dir)?;
        let mut accepted = 0i64;
        let mut total_duration = 0.0f64;
        let mut rejected: Vec<Value> = Vec::new();
        for (idx, file) in files.iter().enumerate() {
            let src = PathBuf::from(file);
            let label = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| file.clone());
            if !src.is_file() {
                rejected.push(json!({"file": file, "reason": "El archivo no existe."}));
                continue;
            }
            let info = match probe_audio(&state.engine, &src) {
                Ok(i) => i,
                Err(e) => {
                    rejected.push(json!({"file": file, "reason": e.to_string()}));
                    continue;
                }
            };
            if info.duration < 1.5 {
                rejected.push(json!({"file": file, "reason": format!("Duracion insuficiente ({:.1} s); se requieren al menos 1.5 s utiles.", info.duration)}));
                continue;
            }
            if info.duration > 3600.0 {
                rejected.push(json!({"file": file, "reason": "Duracion excesiva (mas de 60 minutos) para un dataset de voz."}));
                continue;
            }
            let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| format!("audio{}", idx + 1));
            let out_name = format!("{:03}_{}.wav", idx + 1, safe_file_name(&stem, "audio"));
            let out_path = audio_dir.join(out_name);
            match normalize_to_dataset_wav(&state.engine, &src, &out_path) {
                Ok(()) => match probe_audio(&state.engine, &out_path) {
                    Ok(out_info) if out_info.duration >= 1.0 => {
                        accepted += 1;
                        total_duration += out_info.duration;
                    }
                    Ok(out_info) => {
                        let _ = fs::remove_file(&out_path);
                        rejected.push(json!({"file": file, "reason": format!("El audio normalizado quedo demasiado corto ({:.1} s).", out_info.duration)}));
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&out_path);
                        rejected.push(json!({"file": file, "reason": format!("No se pudo verificar el WAV normalizado: {e}")}));
                    }
                },
                Err(e) => rejected.push(json!({"file": file, "reason": e.to_string()})),
            }
        }
        if accepted == 0 {
            let _ = fs::remove_dir_all(&dataset_dir);
            return Err(AppError::Message(format!(
                "Ningun audio pudo importarse. Revisa los motivos: {}",
                rejected
                    .iter()
                    .take(4)
                    .map(|r| format!("{}: {}", r["file"].as_str().unwrap_or(""), r["reason"].as_str().unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join(" | ")
            )));
        }
        let now = now_iso();
        let rejected_json = serde_json::to_string(&rejected)?;
        {
            let db = state.db();
            let conn = db.lock();
            conn.execute(
                "INSERT INTO datasets(id, name, folder_path, audio_count, total_duration, sample_rate, rejected_json, consent, created_at, status)
                 VALUES (?1,?2,?3,?4,?5,44100,?6,?7,?8,'ready')",
                rusqlite::params![id, dataset_name, clean_path(&audio_dir), accepted, total_duration, rejected_json, if consent { 1 } else { 0 }, now],
            )?;
        }
        state.log_activity(
            "dataset",
            "Dataset importado",
            &format!("{} · {} audios aceptados · {:.1} s · {} rechazados", dataset_name, accepted, total_duration, rejected.len()),
            if rejected.is_empty() { "success" } else { "warning" },
        );
        let db = state.db();
        let conn = db.lock();
        get_dataset(&conn, &id)?.ok_or_else(|| AppError::Message("No se pudo recuperar el dataset importado.".into()))
    })
    .await
    .map_err(|e| AppError::Message(format!("La importacion del dataset fallo: {e}")))?
}

#[tauri::command]
pub fn list_datasets(state: State<'_, Arc<AppState>>) -> AppResult<Vec<Dataset>> {
    let db = state.db();
    let conn = db.lock();
    rows_list_datasets(&conn)
}

#[tauri::command]
pub fn delete_dataset(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_files: bool,
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    let Some(ds) = get_dataset(&conn, &id)? else {
        return Err(AppError::Message("El dataset no existe.".into()));
    };
    if let Some(active) = state.training.active_job_id() {
        let job = crate::rows::get_training_job(&conn, &active)?;
        if job.as_ref().and_then(|j| j.dataset_id.as_deref()) == Some(id.as_str()) {
            return Err(AppError::Message(
                "No se puede eliminar el dataset de un entrenamiento en curso.".into(),
            ));
        }
    }
    conn.execute("DELETE FROM datasets WHERE id = ?1", rusqlite::params![id])?;
    drop(conn);
    if delete_files {
        let dir = Path::new(&ds.folder_path).parent().map(|p| p.to_path_buf());
        if let Some(dir) = dir {
            if dir.starts_with(state.storage().datasets_dir()) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
    state.log_activity(
        "dataset",
        "Dataset eliminado",
        &format!(
            "{} ({})",
            ds.name,
            if delete_files {
                "archivos eliminados"
            } else {
                "archivos conservados"
            }
        ),
        "warning",
    );
    Ok(())
}

#[tauri::command]
pub fn start_training_job(
    state: State<'_, Arc<AppState>>,
    input: StartTrainingInput,
) -> AppResult<TrainingJob> {
    state.security.require_active()?;
    training::start_training(&state, input)
}

#[tauri::command]
pub fn get_training_state(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    training::training_snapshot(&state)
}

#[tauri::command]
pub fn training_control(
    state: State<'_, Arc<AppState>>,
    job_id: String,
    command: String,
) -> AppResult<()> {
    training::send_control(&state, &job_id, &command)
}

#[tauri::command]
pub fn resume_training_job(
    state: State<'_, Arc<AppState>>,
    job_id: String,
) -> AppResult<TrainingJob> {
    state.security.require_active()?;
    training::resume_training(&state, &job_id)
}

#[tauri::command]
pub fn get_training_log(
    state: State<'_, Arc<AppState>>,
    job_id: String,
    max_lines: Option<usize>,
) -> AppResult<Vec<String>> {
    let path = state
        .storage()
        .training_dir()
        .join(&job_id)
        .join("worker.log");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).unwrap_or_default();
    let limit = max_lines.unwrap_or(400).clamp(1, 5000);
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(limit)
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(lines)
}
