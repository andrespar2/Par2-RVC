use crate::audio::{
    compute_waveform, list_audio_devices as enumerate_audio_devices, probe_audio, AudioDevice,
    AudioInfo, Waveform,
};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{Settings, SystemStatus};
use crate::state::{load_settings, write_version_marker, AppState};
use crate::storage::{
    atomic_write, canonical_or_absolute, clean_path, default_storage_root, normalize_storage_root,
    now_iso, read_bootstrap, unique_path, write_bootstrap, Storage,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::State;
use walkdir::WalkDir;

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn save_settings(state: State<'_, Arc<AppState>>, settings: Settings) -> AppResult<Settings> {
    state.security.require_active()?;
    if !["auto", "cpu", "gpu"].contains(&settings.engine_mode.as_str()) {
        return Err(AppError::Message(
            "Modo de motor invalido (auto, cpu o gpu).".into(),
        ));
    }
    let saved = state.save_settings(settings)?;
    state.log_activity(
        "settings",
        "Configuracion guardada",
        "Preferencias actualizadas",
        "info",
    );
    Ok(saved)
}

#[tauri::command]
pub fn list_audio_devices() -> Vec<AudioDevice> {
    enumerate_audio_devices()
}

#[tauri::command]
pub fn get_waveform(
    state: State<'_, Arc<AppState>>,
    path: String,
    buckets: Option<usize>,
) -> AppResult<Waveform> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(AppError::Message(format!(
            "El archivo de audio no existe: {path}"
        )));
    }
    compute_waveform(&state.engine, &p, buckets.unwrap_or(900))
}

#[tauri::command]
pub fn get_audio_info(state: State<'_, Arc<AppState>>, path: String) -> AppResult<AudioInfo> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(AppError::Message(format!(
            "El archivo de audio no existe: {path}"
        )));
    }
    probe_audio(&state.engine, &p)
}

#[tauri::command]
pub fn copy_file(src: String, dest: String) -> AppResult<String> {
    let s = PathBuf::from(&src);
    if !s.is_file() {
        return Err(AppError::Message(format!(
            "El archivo de origen no existe: {src}"
        )));
    }
    let d = PathBuf::from(&dest);
    if canonical_or_absolute(&s) == canonical_or_absolute(&d) {
        return Ok(clean_path(&d));
    }
    if let Some(parent) = d.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = d.with_file_name(format!(
        ".{}.{}.tmp",
        d.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "archivo".into()),
        uuid::Uuid::new_v4().simple()
    ));
    fs::copy(&s, &tmp)?;
    if d.exists() {
        let _ = fs::remove_file(&d);
    }
    fs::rename(&tmp, &d).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::Message(format!("No se pudo guardar el archivo copiado: {e}"))
    })?;
    Ok(clean_path(&d))
}

#[tauri::command]
pub fn refresh_engine_probe(state: State<'_, Arc<AppState>>) -> Value {
    state.refresh_engine_probe();
    state.probe_summary()
}

#[tauri::command]
pub fn get_engine_probe(state: State<'_, Arc<AppState>>) -> Value {
    state.spawn_engine_probe();
    state.probe_summary()
}

fn collect_gpus(probe: &Value) -> Vec<Value> {
    let mut gpus: Vec<Value> = Vec::new();
    if let Some(nv) = crate::engine::which("nvidia-smi") {
        let mut cmd = std::process::Command::new(nv);
        cmd.args([
            "--query-gpu=name,memory.total,memory.used,utilization.gpu,driver_version",
            "--format=csv,noheader,nounits",
        ]);
        if let Ok(out) = crate::process::manager().run_command(
            "nvidia-smi",
            "Consultar GPU NVIDIA",
            &mut cmd,
            None,
            std::time::Duration::from_secs(5),
        ) {
            if out.success {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 5 {
                        gpus.push(json!({
                            "name": parts[0],
                            "type": "NVIDIA CUDA",
                            "memoryTotalMb": parts[1].parse::<f64>().unwrap_or(0.0),
                            "memoryUsedMb": parts[2].parse::<f64>().unwrap_or(0.0),
                            "utilization": parts[3].parse::<f64>().unwrap_or(0.0),
                            "driver": parts[4],
                        }));
                    }
                }
            }
        }
    }
    if let Some(cuda) = probe.get("cuda_devices").and_then(|v| v.as_array()) {
        for dev in cuda {
            let name = dev
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("GPU NVIDIA");
            if !gpus
                .iter()
                .any(|g| g.get("name").and_then(|v| v.as_str()) == Some(name))
            {
                gpus.push(json!({
                    "name": name,
                    "type": "NVIDIA CUDA",
                    "memoryTotalMb": dev.get("memory_mb").and_then(|v| v.as_u64()).unwrap_or(0),
                    "memoryUsedMb": null,
                    "utilization": null,
                }));
            }
        }
    }
    if gpus.is_empty() && probe.get("directml_available").and_then(|v| v.as_bool()) == Some(true) {
        gpus.push(json!({
            "name": probe.get("directml_device_name").and_then(|v| v.as_str()).unwrap_or("GPU DirectML"),
            "type": "DirectML (experimental, solo modo GPU)",
            "memoryTotalMb": null,
            "memoryUsedMb": null,
            "utilization": null,
        }));
    }
    gpus
}

async fn build_system_status(state: Arc<AppState>) -> AppResult<SystemStatus> {
    use sysinfo::System;
    let probe = state.probe_summary();
    let gpus = collect_gpus(&probe);
    let engine_ready = probe.get("ok").and_then(|v| v.as_bool()) == Some(true)
        && probe
            .get("missing_assets")
            .and_then(|v| v.as_array())
            .map(|a| a.is_empty())
            .unwrap_or(false);
    let storage_root = clean_path(&state.storage().root);
    let engine_dir = clean_path(&state.engine.engine_dir);
    let ffmpeg_path = state.engine.ffmpeg.as_ref().map(|p| clean_path(p));
    let counts = {
        let db = state.db();
        let conn = db.lock();
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or(0)
        };
        let training_running: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM training_jobs WHERE status IN ('preparing','running','paused','exporting')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        json!({
            "characters": count("characters"),
            "models": count("models"),
            "recordings": count("recordings"),
            "ttsItems": count("tts_items"),
            "datasets": count("datasets"),
            "trainingRunning": training_running,
        })
    };
    let (os_name, os_version, arch, cpu_name, cpu_cores, cpu_usage, ram_total_mb, ram_used_mb) =
        tauri::async_runtime::spawn_blocking(|| {
            let mut sys = System::new_all();
            std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            let cpu_name = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_else(|| "CPU desconocida".into());
            let cpu_cores = sys.cpus().len();
            let cpu_usage = sys.global_cpu_usage();
            let ram_total_mb = sys.total_memory() / 1_048_576;
            let ram_used_mb = sys.used_memory() / 1_048_576;
            (
                System::name().unwrap_or_else(|| "Windows".into()),
                System::os_version().unwrap_or_default(),
                std::env::consts::ARCH.to_string(),
                cpu_name,
                cpu_cores,
                cpu_usage,
                ram_total_mb,
                ram_used_mb,
            )
        })
        .await
        .map_err(|e| AppError::Message(format!("No se pudo consultar el sistema: {e}")))?;
    Ok(SystemStatus {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os_name,
        os_version,
        arch,
        cpu_name,
        cpu_cores,
        cpu_usage,
        ram_total_mb,
        ram_used_mb,
        gpus,
        engine: json!({
            "probe": probe,
            "engineDir": engine_dir,
            "rvcDir": clean_path(&state.engine.rvc_dir),
            "python": clean_path(&state.engine.python),
            "ffmpeg": ffmpeg_path,
            "demo": false,
        }),
        engine_ready,
        storage_root,
        counts,
        webview2: true,
        ffmpeg_path,
    })
}

#[tauri::command]
pub async fn get_system_status(state: State<'_, Arc<AppState>>) -> AppResult<SystemStatus> {
    let state = Arc::clone(&state);
    state.spawn_engine_probe();
    build_system_status(state).await
}

fn copy_dir_contents(src: &Path, dst: &Path) -> AppResult<()> {
    fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src).into_iter().filter_map(|e| e.ok()) {
        let path = entry.path();
        let rel = match path.strip_prefix(src) {
            Ok(r) => r,
            Err(_) => continue,
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let first = rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .unwrap_or_default();
        if first == "tmp" || first == "logs" {
            continue; // temporales y registros no se migran
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.ends_with("-wal") || name.ends_with("-shm") || name.ends_with("-journal") {
            continue;
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(path, &target)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn change_storage_root(
    state: State<'_, Arc<AppState>>,
    new_root: String,
) -> AppResult<Settings> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    if state.realtime.is_active() {
        return Err(AppError::Message(
            "Deten la conversion en tiempo real antes de cambiar la carpeta de almacenamiento."
                .into(),
        ));
    }
    if state.training.active_job_id().is_some() {
        return Err(AppError::Message(
            "Hay un entrenamiento en curso. Espera o cancelalo antes de mover el almacenamiento."
                .into(),
        ));
    }
    let _guard = state.storage_switch.lock().await;
    let new_path = normalize_storage_root(&new_root)?;
    let old_storage = state.storage();
    if canonical_or_absolute(&old_storage.root) == canonical_or_absolute(&new_path) {
        return Ok(state.settings());
    }
    if new_path.starts_with(&old_storage.root) || old_storage.root.starts_with(&new_path) {
        return Err(AppError::Message(
            "La nueva carpeta no puede estar dentro de la carpeta actual (ni al reves). Elige una ruta independiente.".into(),
        ));
    }
    let old_root = old_storage.root.clone();
    let old_root_display = clean_path(&old_storage.root);
    let new_root_display = clean_path(&new_path);
    let new_root_clone = new_path.clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || -> AppResult<(Storage, Arc<Db>, Settings)> {
            // Checkpoint del WAL para copiar una base consistente.
            if let Ok(conn) = rusqlite::Connection::open(old_storage.db_path()) {
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            }
            copy_dir_contents(&old_root, &new_root_clone)?;
            let new_storage = Storage::new(new_root_clone);
            new_storage.ensure()?;
            // Asegurar que la base migrada abre y migra correctamente.
            let new_db = Arc::new(Db::open(&new_storage.db_path())?);
            let settings = load_settings(&new_db, &new_storage);
            Ok((new_storage, new_db, settings))
        })
        .await
        .map_err(|e| AppError::Message(format!("No se pudo mover el almacenamiento: {e}")))?;

    match result {
        Ok((new_storage, new_db, mut settings)) => {
            settings.storage_root = clean_path(&new_storage.root);
            let _ = write_bootstrap(&clean_path(&new_storage.root));
            *state.storage.write() = new_storage.clone();
            *state.db.write() = new_db.clone();
            *state.settings.write() = settings.clone();
            write_version_marker(
                &new_storage,
                &format!(
                    "Par2 RVC {} · almacenamiento migrado {}\n",
                    env!("CARGO_PKG_VERSION"),
                    now_iso()
                ),
            );
            let _ = new_db.log_activity(
                "settings",
                "Carpeta de almacenamiento cambiada",
                &format!("{old_root_display} -> {new_root_display}"),
                "info",
            );
            Ok(settings)
        }
        Err(e) => {
            // Limpiar copia parcial si la carpeta destino la creo esta operacion.
            let _ = fs::remove_dir_all(&new_path);
            Err(AppError::Message(format!(
                "No se pudo migrar el almacenamiento: {e}"
            )))
        }
    }
}

pub fn default_storage_display() -> String {
    clean_path(&default_storage_root())
}

pub fn bootstrap_display() -> Option<String> {
    read_bootstrap()
}

#[allow(dead_code)]
pub fn store_marker(storage: &Storage, name: &str, text: &str) {
    let _ = atomic_write(&storage.root.join(name), text.as_bytes());
}

#[allow(dead_code)]
pub fn unique_export_path(storage: &Storage, stem: &str, ext: &str) -> PathBuf {
    unique_path(&storage.exports_dir(), stem, ext)
}

#[allow(dead_code)]
pub fn probe_running(state: &AppState) -> bool {
    state.probe_running.load(Ordering::SeqCst)
}
