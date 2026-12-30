use crate::audio_tools::AudioToolsManager;
use crate::db::Db;
use crate::engine::{probe_engine, probe_engine_with, EnginePaths};
use crate::error::{AppError, AppResult};
use crate::models::Settings;
use crate::realtime::RealtimeManager;
use crate::security::SecurityService;
use crate::storage::{atomic_write, clean_path, now_iso, Storage};
use crate::training::TrainingManager;
use once_cell::sync::OnceCell;
use parking_lot::RwLock;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

pub struct AppState {
    pub storage: RwLock<Storage>,
    pub db: RwLock<Arc<Db>>,
    pub settings: RwLock<Settings>,
    pub engine: EnginePaths,
    pub engine_probe: RwLock<Option<Value>>,
    pub probe_running: AtomicBool,
    pub realtime: RealtimeManager,
    pub training: TrainingManager,
    pub audio_tools: AudioToolsManager,
    pub security: Arc<SecurityService>,
    pub handle: OnceCell<AppHandle>,
    pub storage_switch: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn new(storage: Storage, db: Arc<Db>, settings: Settings, engine: EnginePaths) -> Self {
        Self {
            storage: RwLock::new(storage),
            db: RwLock::new(db),
            settings: RwLock::new(settings),
            engine,
            engine_probe: RwLock::new(None),
            probe_running: AtomicBool::new(false),
            realtime: RealtimeManager::new(),
            training: TrainingManager::new(),
            audio_tools: AudioToolsManager::default(),
            security: Arc::new(SecurityService::new_default()),
            handle: OnceCell::new(),
            storage_switch: tokio::sync::Mutex::new(()),
        }
    }

    pub fn db(&self) -> Arc<Db> {
        self.db.read().clone()
    }

    pub fn storage(&self) -> Storage {
        self.storage.read().clone()
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    pub fn emit<T: Serialize + Clone>(&self, event: &str, payload: T) {
        if let Some(handle) = self.handle.get() {
            let _ = handle.emit(event, payload);
        }
    }

    pub fn log_activity(&self, category: &str, action: &str, detail: &str, level: &str) {
        let _ = self.db().log_activity(category, action, detail, level);
    }

    /// Persiste la configuracion en SQLite (transaccional) y actualiza la copia en memoria.
    pub fn save_settings(&self, mut settings: Settings) -> AppResult<Settings> {
        settings.storage_root = clean_path(&self.storage().root);
        let db = self.db();
        db.set_setting("app_settings", &serde_json::to_string(&settings)?)?;
        *self.settings.write() = settings.clone();
        Ok(settings)
    }

    /// Lanza la sonda del motor en segundo plano si no hay una en curso.
    pub fn spawn_engine_probe(self: &Arc<Self>) {
        if self.engine_probe.read().is_some() {
            return;
        }
        if self.probe_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            let result = probe_engine(&state.engine);
            *state.engine_probe.write() = Some(result.clone());
            state.probe_running.store(false, Ordering::SeqCst);
            state.emit("engine://probe", result);
        });
    }

    pub fn refresh_engine_probe(self: &Arc<Self>) {
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            if state.probe_running.swap(true, Ordering::SeqCst) {
                return;
            }
            // El refresco manual si sondea DirectML (experimental, solo relevante en modo GPU).
            let result = probe_engine_with(&state.engine, true);
            *state.engine_probe.write() = Some(result.clone());
            state.probe_running.store(false, Ordering::SeqCst);
            state.emit("engine://probe", result);
        });
    }

    pub fn probe_summary(&self) -> Value {
        if let Some(v) = self.engine_probe.read().clone() {
            return v;
        }
        serde_json::json!({
            "ok": null,
            "probing": self.probe_running.load(Ordering::SeqCst),
            "engine_dir": clean_path(&self.engine.engine_dir),
            "message": "Analizando el motor de IA en segundo plano..."
        })
    }

    /// Comprobacion rapida de archivos del motor (sin cargar PyTorch).
    pub fn check_engine_files(&self) -> AppResult<()> {
        if !self.engine.python_ready() {
            return Err(AppError::Message(format!(
                "El runtime Python del motor no esta instalado (se esperaba {}). Ejecuta scripts\\setup_engine.ps1 o instala el paquete del motor.",
                clean_path(&self.engine.python)
            )));
        }
        if !self.engine.worker_dir.join("training_worker.py").is_file() {
            return Err(AppError::Message(
                "No se encontro engines/worker/training_worker.py. El motor de IA esta incompleto."
                    .into(),
            ));
        }
        if !self.engine.rvc_dir.join("train").join("train.py").is_file() {
            return Err(AppError::Message(
                "No se encontro el codigo de RVC en engines/rvc. Reinstala el motor con scripts\\setup_engine.ps1.".into(),
            ));
        }
        Ok(())
    }

    pub fn check_rvc_assets(&self) -> AppResult<()> {
        let rvc = &self.engine.rvc_dir;
        let required = [
            "assets/hubert_base/pytorch_model.bin",
            "assets/hubert_base/config.json",
            "assets/astraf0.pt",
            "assets/pretrained_v2/f0G40k.pth",
            "assets/pretrained_v2/f0D40k.pth",
            "logs/mute/0_gt_wavs/mute40k.wav",
            "logs/mute/3_feature768/mute.npy",
        ];
        let missing: Vec<&str> = required
            .iter()
            .filter(|rel| !rvc.join(rel).is_file())
            .copied()
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(AppError::Message(format!(
                "Faltan archivos del motor RVC: {}. Ejecuta scripts\\setup_engine.ps1.",
                missing.join(", ")
            )))
        }
    }
}

pub fn load_settings(db: &Db, storage: &Storage) -> Settings {
    let mut settings = db
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
        .unwrap_or_default();
    settings.storage_root = clean_path(&storage.root);
    settings
}

pub fn write_version_marker(storage: &Storage, text: &str) {
    let _ = atomic_write(&storage.root.join("VERSION.txt"), text.as_bytes());
}

pub fn archive_database_backup(storage: &Storage) -> AppResult<()> {
    let db_path = storage.db_path();
    if !db_path.is_file() {
        return Ok(());
    }
    // Checkpoint WAL para que la copia incluya todas las transacciones.
    if let Ok(conn) = rusqlite::Connection::open(&db_path) {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dest = storage.backups_dir().join(format!("par2rvc-{stamp}.db"));
    std::fs::create_dir_all(storage.backups_dir())?;
    std::fs::copy(&db_path, &dest)?;
    // Conservar las 5 copias mas recientes.
    if let Ok(entries) = std::fs::read_dir(storage.backups_dir()) {
        let mut files: Vec<_> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("db"))
            .collect();
        files.sort();
        while files.len() > 5 {
            let old = files.remove(0);
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(())
}

pub fn recover_interrupted_jobs(db: &Db) {
    let _ = db.lock().execute(
        "UPDATE training_jobs SET status = 'interrupted', message = 'La aplicacion se cerro durante el entrenamiento. Puedes reanudarlo desde el ultimo checkpoint.', updated_at = ?1 WHERE status IN ('preparing','running','paused')",
        rusqlite::params![now_iso()],
    );
    let _ = db.lock().execute(
        "UPDATE tts_items SET status = 'error', error = 'La generacion TTS se interrumpio al cerrar la aplicacion. Puedes volver a generarla.', updated_at = ?1 WHERE status = 'generating'",
        rusqlite::params![now_iso()],
    );
}

pub fn ensure_engine_assets_present(engine: &EnginePaths, asset: &str) -> AppResult<()> {
    let path = Path::new(asset);
    if path.is_absolute() {
        if path.exists() {
            return Ok(());
        }
    } else if engine.rvc_dir.join(asset).exists() {
        return Ok(());
    }
    Err(AppError::Message(format!(
        "No se encontro el recurso del motor: {asset}"
    )))
}
