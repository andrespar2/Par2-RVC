use crate::error::AppResult;
use crate::storage::now_iso;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock()
    }

    pub fn log_activity(
        &self,
        category: &str,
        action: &str,
        detail: &str,
        level: &str,
    ) -> AppResult<i64> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO activity_log(category, action, detail, level, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![category, action, detail, level, now_iso()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.conn.lock();
        let value = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO settings(key, value, updated_at) VALUES (?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now_iso()],
        )?;
        Ok(())
    }
}

fn user_version(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn migrations_create_latest_schema_and_persist_settings() {
        let dir =
            std::env::temp_dir().join(format!("par2rvc-db-test-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        let db = Db::open(&path).unwrap();
        {
            let conn = db.lock();
            let version: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(version, 5);
            let has_status: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('characters') WHERE name='status'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(has_status, 1);
            let tables: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('settings','characters','models','datasets','training_jobs','recordings','conversions','tts_items','activity_log','sync_queue','sync_history')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(tables, 11);
            let has_active: i64 = conn
                .query_row("SELECT COUNT(*) FROM pragma_table_info('characters') WHERE name='active_model_id'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(has_active, 1);
            let has_stage: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('training_jobs') WHERE name='stage'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(has_stage, 1);
            let has_phases: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('training_jobs') WHERE name='phases_json'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(has_phases, 1);
        }
        db.set_setting("clave", "valor").unwrap();
        assert_eq!(db.get_setting("clave").unwrap().as_deref(), Some("valor"));
        db.set_setting("clave", "nuevo").unwrap();
        assert_eq!(db.get_setting("clave").unwrap().as_deref(), Some("nuevo"));
        assert!(db.get_setting("inexistente").unwrap().is_none());
        let activity_id = db
            .log_activity("test", "AcciÃ³n", "Detalle", "info")
            .unwrap();
        assert!(activity_id > 0);
        drop(db);
        // Reabrir no debe re-ejecutar migraciones ni perder datos.
        let db2 = Db::open(&path).unwrap();
        assert_eq!(db2.get_setting("clave").unwrap().as_deref(), Some("nuevo"));
        let count: i64 = db2
            .lock()
            .query_row("SELECT COUNT(*) FROM activity_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
        drop(db2);
        let _ = fs::remove_dir_all(&dir);
    }
}

fn migrate(conn: &mut Connection) -> AppResult<()> {
    let mut version = user_version(conn)?;
    if version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS characters (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    avatar_path TEXT,
    tags TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS models (
    id TEXT PRIMARY KEY,
    character_id TEXT,
    name TEXT NOT NULL,
    version TEXT NOT NULL DEFAULT 'v2',
    architecture TEXT NOT NULL DEFAULT 'RVC',
    sample_rate INTEGER NOT NULL DEFAULT 40000,
    f0 INTEGER NOT NULL DEFAULT 1,
    file_path TEXT NOT NULL,
    index_path TEXT,
    sha256 TEXT,
    index_sha256 TEXT,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    index_size_bytes INTEGER NOT NULL DEFAULT 0,
    engine_version TEXT,
    training_params TEXT NOT NULL DEFAULT '{}',
    dataset_info TEXT NOT NULL DEFAULT '{}',
    info TEXT NOT NULL DEFAULT '',
    speaker_count INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'trained',
    status TEXT NOT NULL DEFAULT 'ready',
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS datasets (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    folder_path TEXT NOT NULL,
    audio_count INTEGER NOT NULL DEFAULT 0,
    total_duration REAL NOT NULL DEFAULT 0,
    sample_rate INTEGER NOT NULL DEFAULT 40000,
    rejected_json TEXT NOT NULL DEFAULT '[]',
    consent INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'ready'
);
CREATE TABLE IF NOT EXISTS training_jobs (
    id TEXT PRIMARY KEY,
    character_id TEXT,
    dataset_id TEXT,
    name TEXT NOT NULL,
    exp_name TEXT NOT NULL UNIQUE,
    params_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    current_epoch INTEGER NOT NULL DEFAULT 0,
    total_epochs INTEGER NOT NULL DEFAULT 1,
    progress REAL NOT NULL DEFAULT 0,
    losses_json TEXT NOT NULL DEFAULT '{}',
    eta_seconds INTEGER,
    elapsed_seconds INTEGER NOT NULL DEFAULT 0,
    message TEXT NOT NULL DEFAULT '',
    log_path TEXT,
    model_id TEXT,
    error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    started_at TEXT,
    finished_at TEXT
);
CREATE TABLE IF NOT EXISTS recordings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    file_path TEXT NOT NULL,
    duration REAL NOT NULL DEFAULT 0,
    sample_rate INTEGER NOT NULL DEFAULT 0,
    source TEXT NOT NULL DEFAULT 'microphone',
    structure TEXT NOT NULL DEFAULT 'mono',
    character_id TEXT,
    model_id TEXT,
    ai_generated INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    tags TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS conversions (
    id TEXT PRIMARY KEY,
    source_path TEXT NOT NULL,
    output_path TEXT NOT NULL,
    format TEXT NOT NULL DEFAULT 'wav',
    model_id TEXT,
    params_json TEXT NOT NULL DEFAULT '{}',
    duration REAL NOT NULL DEFAULT 0,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'completed',
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tts_items (
    id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    language TEXT NOT NULL DEFAULT 'es',
    engine TEXT NOT NULL DEFAULT 'sapi',
    voice TEXT NOT NULL DEFAULT '',
    rate REAL NOT NULL DEFAULT 1.0,
    pitch REAL NOT NULL DEFAULT 0.0,
    character_id TEXT,
    model_id TEXT,
    raw_audio_path TEXT,
    output_path TEXT,
    params_json TEXT NOT NULL DEFAULT '{}',
    duration REAL NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'draft',
    error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS activity_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    category TEXT NOT NULL,
    action TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    level TEXT NOT NULL DEFAULT 'info',
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL,
    action TEXT NOT NULL DEFAULT 'upload',
    local_path TEXT NOT NULL,
    remote_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'pending',
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    next_attempt_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    queue_id INTEGER,
    action TEXT NOT NULL,
    status TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    duration_ms INTEGER NOT NULL DEFAULT 0
);
"#,
        )?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
        version = 1;
        let _ = version;
    }
    if version < 2 {
        // v2: estado de etapa en entrenamientos y modelo activo por personaje.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
ALTER TABLE training_jobs ADD COLUMN stage TEXT NOT NULL DEFAULT 'queued';
ALTER TABLE characters ADD COLUMN active_model_id TEXT;
"#,
        )?;
        tx.pragma_update(None, "user_version", 2)?;
        tx.commit()?;
        version = 2;
        let _ = version;
    }
    if version < 3 {
        // v3: indices para consultas frecuentes y cola de sincronizacion.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
CREATE INDEX IF NOT EXISTS idx_models_character ON models(character_id);
CREATE INDEX IF NOT EXISTS idx_training_status ON training_jobs(status);
CREATE INDEX IF NOT EXISTS idx_recordings_created ON recordings(created_at);
CREATE INDEX IF NOT EXISTS idx_tts_created ON tts_items(created_at);
CREATE INDEX IF NOT EXISTS idx_activity_created ON activity_log(created_at);
CREATE INDEX IF NOT EXISTS idx_sync_status ON sync_queue(status, next_attempt_at);
CREATE INDEX IF NOT EXISTS idx_sync_remote ON sync_queue(remote_path, status);
CREATE INDEX IF NOT EXISTS idx_conversions_created ON conversions(created_at);
"#,
        )?;
        tx.pragma_update(None, "user_version", 3)?;
        tx.commit()?;
        version = 3;
        let _ = version;
    }
    if version < 4 {
        // v4: estado del personaje (ready/training) usado por la biblioteca y el entrenamiento.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
ALTER TABLE characters ADD COLUMN status TEXT NOT NULL DEFAULT 'ready';
"#,
        )?;
        tx.pragma_update(None, "user_version", 4)?;
        tx.commit()?;
        version = 4;
        let _ = version;
    }
    if version < 5 {
        // v5: fases del entrenamiento con estado y avance reales (preprocess, pitch, hubert, train...).
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
ALTER TABLE training_jobs ADD COLUMN phases_json TEXT NOT NULL DEFAULT '[]';
"#,
        )?;
        tx.pragma_update(None, "user_version", 5)?;
        tx.commit()?;
    }
    Ok(())
}
