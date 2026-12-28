use crate::error::AppResult;
use crate::models::{
    Activity, Character, Dataset, Model, Recording, SyncHistory, SyncJob, TrainingJob, TtsItem,
};
use rusqlite::{params, Connection, Row};
use serde_json::Value;

pub fn json_or(raw: &str, default: Value) -> Value {
    serde_json::from_str::<Value>(raw).unwrap_or(default)
}

pub const MODEL_COLS: &str = "m.id, m.character_id, m.name, m.version, m.architecture, m.sample_rate, m.f0, m.file_path, m.index_path, m.sha256, m.index_sha256, m.size_bytes, m.index_size_bytes, m.engine_version, m.training_params, m.dataset_info, m.info, m.speaker_count, m.source, m.status, m.notes, m.created_at, m.updated_at, c.name";

pub fn model_from_row(row: &Row) -> rusqlite::Result<Model> {
    let file_path: String = row.get(7)?;
    let index_path: Option<String> = row.get(8)?;
    let files_ok = std::path::Path::new(&file_path).is_file()
        && index_path
            .as_ref()
            .map(|p| p.is_empty() || std::path::Path::new(p).is_file())
            .unwrap_or(true);
    Ok(Model {
        id: row.get(0)?,
        character_id: row.get(1)?,
        name: row.get(2)?,
        version: row.get(3)?,
        architecture: row.get(4)?,
        sample_rate: row.get(5)?,
        f0: row.get::<_, i64>(6)? != 0,
        file_path,
        index_path,
        sha256: row.get(9)?,
        index_sha256: row.get(10)?,
        size_bytes: row.get(11)?,
        index_size_bytes: row.get(12)?,
        engine_version: row.get(13)?,
        training_params: json_or(
            &row.get::<_, String>(14)?,
            Value::Object(Default::default()),
        ),
        dataset_info: json_or(
            &row.get::<_, String>(15)?,
            Value::Object(Default::default()),
        ),
        info: row.get(16)?,
        speaker_count: row.get(17)?,
        source: row.get(18)?,
        status: row.get(19)?,
        notes: row.get(20)?,
        created_at: row.get(21)?,
        updated_at: row.get(22)?,
        character_name: row.get(23)?,
        files_ok,
    })
}

pub fn list_models_for(conn: &Connection, character_id: &str) -> AppResult<Vec<Model>> {
    let sql = format!(
        "SELECT {MODEL_COLS} FROM models m LEFT JOIN characters c ON c.id = m.character_id WHERE m.character_id = ?1 ORDER BY m.created_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![character_id], model_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn get_model(conn: &Connection, id: &str) -> AppResult<Option<Model>> {
    let sql = format!(
        "SELECT {MODEL_COLS} FROM models m LEFT JOIN characters c ON c.id = m.character_id WHERE m.id = ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params![id], model_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub fn list_models(conn: &Connection) -> AppResult<Vec<Model>> {
    let sql = format!(
        "SELECT {MODEL_COLS} FROM models m LEFT JOIN characters c ON c.id = m.character_id ORDER BY m.created_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], model_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

fn character_from_row(conn: &Connection, row: &Row) -> rusqlite::Result<Character> {
    let id: String = row.get(0)?;
    let tags_raw: String = row.get(4)?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
    let mut character = Character {
        id: id.clone(),
        name: row.get(1)?,
        description: row.get(2)?,
        avatar_path: row.get(3)?,
        tags,
        active_model_id: row.get(5)?,
        status: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        active_model: None,
        models_count: 0,
        models: Vec::new(),
    };
    if let Ok(models) = list_models_for(conn, &id) {
        character.models_count = models.len() as i64;
        character.active_model = character
            .active_model_id
            .as_ref()
            .and_then(|mid| models.iter().find(|m| &m.id == mid).cloned())
            .or_else(|| models.first().cloned());
        character.models = models;
    }
    Ok(character)
}

pub fn list_characters(conn: &Connection) -> AppResult<Vec<Character>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, description, avatar_path, tags, active_model_id, status, created_at, updated_at FROM characters ORDER BY updated_at DESC, name COLLATE NOCASE ASC",
    )?;
    let rows: Vec<Character> = stmt
        .query_map([], |row| character_from_row(conn, row))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows)
}

pub fn get_character(conn: &Connection, id: &str) -> AppResult<Option<Character>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, description, avatar_path, tags, active_model_id, status, created_at, updated_at FROM characters WHERE id = ?1",
    )?;
    let mut rows = stmt.query_map(params![id], |row| character_from_row(conn, row))?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub const JOB_COLS: &str = "id, character_id, dataset_id, name, exp_name, params_json, status, stage, current_epoch, total_epochs, progress, losses_json, eta_seconds, elapsed_seconds, message, log_path, model_id, error, created_at, updated_at, started_at, finished_at";

pub fn training_from_row(row: &Row) -> rusqlite::Result<TrainingJob> {
    Ok(TrainingJob {
        id: row.get(0)?,
        character_id: row.get(1)?,
        dataset_id: row.get(2)?,
        name: row.get(3)?,
        exp_name: row.get(4)?,
        params: json_or(&row.get::<_, String>(5)?, Value::Object(Default::default())),
        status: row.get(6)?,
        stage: row.get(7)?,
        current_epoch: row.get(8)?,
        total_epochs: row.get(9)?,
        progress: row.get(10)?,
        losses: json_or(
            &row.get::<_, String>(11)?,
            Value::Object(Default::default()),
        ),
        eta_seconds: row.get(12)?,
        elapsed_seconds: row.get(13)?,
        message: row.get(14)?,
        log_path: row.get(15)?,
        model_id: row.get(16)?,
        error: row.get(17)?,
        created_at: row.get(18)?,
        updated_at: row.get(19)?,
        started_at: row.get(20)?,
        finished_at: row.get(21)?,
    })
}

pub fn get_training_job(conn: &Connection, id: &str) -> AppResult<Option<TrainingJob>> {
    let sql = format!("SELECT {JOB_COLS} FROM training_jobs WHERE id = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params![id], training_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub fn list_training_jobs(conn: &Connection, limit: i64) -> AppResult<Vec<TrainingJob>> {
    let sql = format!("SELECT {JOB_COLS} FROM training_jobs ORDER BY created_at DESC LIMIT ?1");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], training_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn dataset_from_row(row: &Row) -> rusqlite::Result<Dataset> {
    Ok(Dataset {
        id: row.get(0)?,
        name: row.get(1)?,
        folder_path: row.get(2)?,
        audio_count: row.get(3)?,
        total_duration: row.get(4)?,
        sample_rate: row.get(5)?,
        rejected: serde_json::from_str::<Vec<Value>>(&row.get::<_, String>(6)?).unwrap_or_default(),
        consent: row.get::<_, i64>(7)? != 0,
        created_at: row.get(8)?,
        status: row.get(9)?,
    })
}

pub const DATASET_COLS: &str = "id, name, folder_path, audio_count, total_duration, sample_rate, rejected_json, consent, created_at, status";

pub fn get_dataset(conn: &Connection, id: &str) -> AppResult<Option<Dataset>> {
    let sql = format!("SELECT {DATASET_COLS} FROM datasets WHERE id = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params![id], dataset_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub fn list_datasets(conn: &Connection) -> AppResult<Vec<Dataset>> {
    let sql = format!("SELECT {DATASET_COLS} FROM datasets ORDER BY created_at DESC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], dataset_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub const RECORDING_COLS: &str = "r.id, r.title, r.file_path, r.duration, r.sample_rate, r.source, r.character_id, r.model_id, c.name, r.ai_generated, r.size_bytes, r.tags, r.created_at";

pub fn recording_from_row(row: &Row) -> rusqlite::Result<Recording> {
    let file_path: String = row.get(2)?;
    let exists = std::path::Path::new(&file_path).is_file();
    Ok(Recording {
        id: row.get(0)?,
        title: row.get(1)?,
        file_path,
        duration: row.get(3)?,
        sample_rate: row.get(4)?,
        source: row.get(5)?,
        character_id: row.get(6)?,
        model_id: row.get(7)?,
        character_name: row.get(8)?,
        ai_generated: row.get::<_, i64>(9)? != 0,
        size_bytes: row.get(10)?,
        tags: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
        created_at: row.get(12)?,
        exists,
    })
}

pub fn get_recording(conn: &Connection, id: &str) -> AppResult<Option<Recording>> {
    let sql = format!(
        "SELECT {RECORDING_COLS} FROM recordings r LEFT JOIN characters c ON c.id = r.character_id WHERE r.id = ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params![id], recording_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub fn list_recordings(conn: &Connection) -> AppResult<Vec<Recording>> {
    let sql = format!(
        "SELECT {RECORDING_COLS} FROM recordings r LEFT JOIN characters c ON c.id = r.character_id ORDER BY r.created_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], recording_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub const TTS_COLS: &str = "t.id, t.text, t.language, t.engine, t.voice, t.rate, t.pitch, t.character_id, t.model_id, c.name, t.raw_audio_path, t.output_path, t.params_json, t.duration, t.status, t.error, t.created_at, t.updated_at";

pub fn tts_from_row(row: &Row) -> rusqlite::Result<TtsItem> {
    Ok(TtsItem {
        id: row.get(0)?,
        text: row.get(1)?,
        language: row.get(2)?,
        engine: row.get(3)?,
        voice: row.get(4)?,
        rate: row.get(5)?,
        pitch: row.get(6)?,
        character_id: row.get(7)?,
        model_id: row.get(8)?,
        character_name: row.get(9)?,
        raw_audio_path: row.get(10)?,
        output_path: row.get(11)?,
        params: json_or(
            &row.get::<_, String>(12)?,
            Value::Object(Default::default()),
        ),
        duration: row.get(13)?,
        status: row.get(14)?,
        error: row.get(15)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

pub fn get_tts_item(conn: &Connection, id: &str) -> AppResult<Option<TtsItem>> {
    let sql = format!(
        "SELECT {TTS_COLS} FROM tts_items t LEFT JOIN characters c ON c.id = t.character_id WHERE t.id = ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params![id], tts_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

pub fn list_tts_items(conn: &Connection, limit: i64) -> AppResult<Vec<TtsItem>> {
    let sql = format!(
        "SELECT {TTS_COLS} FROM tts_items t LEFT JOIN characters c ON c.id = t.character_id ORDER BY t.updated_at DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], tts_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_activity(
    conn: &Connection,
    limit: i64,
    category: Option<&str>,
    level: Option<&str>,
) -> AppResult<Vec<Activity>> {
    let mut stmt = conn.prepare(
        "SELECT id, category, action, detail, level, created_at FROM activity_log
         WHERE (?1 IS NULL OR category = ?1) AND (?2 IS NULL OR level = ?2)
         ORDER BY id DESC LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![category, level, limit], |row| {
        Ok(Activity {
            id: row.get(0)?,
            category: row.get(1)?,
            action: row.get(2)?,
            detail: row.get(3)?,
            level: row.get(4)?,
            created_at: row.get(5)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn sync_job_from_row(row: &Row) -> rusqlite::Result<SyncJob> {
    Ok(SyncJob {
        id: row.get(0)?,
        entity_type: row.get(1)?,
        entity_id: row.get(2)?,
        category: row.get(3)?,
        action: row.get(4)?,
        local_path: row.get(5)?,
        remote_path: row.get(6)?,
        sha256: row.get(7)?,
        size_bytes: row.get(8)?,
        status: row.get(9)?,
        attempts: row.get(10)?,
        last_error: row.get(11)?,
        next_attempt_at: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

pub const SYNC_COLS: &str = "id, entity_type, entity_id, category, action, local_path, remote_path, sha256, size_bytes, status, attempts, last_error, next_attempt_at, created_at, updated_at";

pub fn list_sync_jobs(conn: &Connection, limit: i64) -> AppResult<Vec<SyncJob>> {
    let sql = format!("SELECT {SYNC_COLS} FROM sync_queue ORDER BY id DESC LIMIT ?1");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], sync_job_from_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_sync_history(conn: &Connection, limit: i64) -> AppResult<Vec<SyncHistory>> {
    let mut stmt = conn.prepare(
        "SELECT id, queue_id, action, status, detail, created_at, duration_ms FROM sync_history ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(SyncHistory {
            id: row.get(0)?,
            queue_id: row.get(1)?,
            action: row.get(2)?,
            status: row.get(3)?,
            detail: row.get(4)?,
            created_at: row.get(5)?,
            duration_ms: row.get(6)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
