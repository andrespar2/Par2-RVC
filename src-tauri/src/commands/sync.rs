use crate::error::{AppError, AppResult};
use crate::models::SyncConfig;
use crate::state::AppState;
use crate::storage::now_iso;
use crate::sync;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn sync_get_state(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    sync::sync_state_payload(&state)
}

#[tauri::command]
pub fn sync_save_config(state: State<'_, Arc<AppState>>, config: SyncConfig) -> AppResult<Value> {
    let mut cfg = config;
    cfg.owner = cfg.owner.trim().to_string();
    cfg.repo = cfg.repo.trim().to_string();
    cfg.branch = cfg.branch.trim().to_string();
    cfg.release_tag = cfg.release_tag.trim().to_string();
    cfg.include = cfg
        .include
        .into_iter()
        .filter(|c| !c.trim().is_empty())
        .collect();
    for category in &cfg.include {
        if !["models", "audios", "texts", "projects", "config"].contains(&category.as_str()) {
            return Err(AppError::Message(format!(
                "Categoria de sincronizacion no valida: {category}"
            )));
        }
    }
    sync::validate_sync_config(&cfg).map_err(AppError::Message)?;
    let mut settings = state.settings();
    settings.sync = cfg;
    let saved = state.save_settings(settings)?;
    state.log_activity(
        "sync",
        "Configuracion de sincronizacion guardada",
        &format!(
            "{} · {}/{} · rama {} · {} · auto {}",
            if saved.sync.enabled {
                "activada"
            } else {
                "desactivada"
            },
            saved.sync.owner,
            saved.sync.repo,
            saved.sync.branch,
            saved.sync.include.join(", "),
            if saved.sync.auto_sync { "si" } else { "no" }
        ),
        "info",
    );
    sync::notify_sync(&state);
    sync::sync_state_payload(&state)
}

#[tauri::command]
pub fn sync_set_token(state: State<'_, Arc<AppState>>, token: String) -> AppResult<Value> {
    sync::save_token(&token).map_err(AppError::Message)?;
    state.log_activity("sync", "Token de GitHub guardado", "El token se almaceno en el Administrador de credenciales de Windows (no en la base de datos)", "info");
    let (has_token, token_source) = sync::token_status();
    Ok(json!({"hasToken": has_token, "tokenSource": token_source}))
}

#[tauri::command]
pub fn sync_delete_token(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    sync::delete_token().map_err(AppError::Message)?;
    state.log_activity(
        "sync",
        "Token de GitHub eliminado",
        "Se elimino el token del Administrador de credenciales de Windows",
        "warning",
    );
    let (has_token, token_source) = sync::token_status();
    Ok(json!({"hasToken": has_token, "tokenSource": token_source}))
}

#[tauri::command]
pub async fn sync_test_connection(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let state = Arc::clone(&state);
    let result = sync::test_connection(&state).await;
    let _ = state.log_activity(
        "sync",
        "Prueba de conexion con GitHub",
        result.get("message").and_then(|v| v.as_str()).unwrap_or(""),
        if result.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            "success"
        } else {
            "warning"
        },
    );
    Ok(result)
}

#[tauri::command]
pub async fn sync_process_now(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let state = Arc::clone(&state);
    sync::process_pending(&state, true).await
}

#[tauri::command]
pub async fn sync_enqueue_all(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let state_task = Arc::clone(&state);
    let result = tauri::async_runtime::spawn_blocking(move || sync::enqueue_all(&state_task))
        .await
        .map_err(|e| {
            AppError::Message(format!(
                "No se pudo preparar la cola de sincronizacion: {e}"
            ))
        })??;
    state.log_activity(
        "sync",
        "Cola de sincronizacion preparada",
        &format!(
            "{} archivos nuevos encolados",
            result.get("queued").and_then(|v| v.as_u64()).unwrap_or(0)
        ),
        "info",
    );
    Ok(result)
}

#[tauri::command]
pub fn sync_retry_failed(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let updated = {
        let db = state.db();
        let conn = db.lock();
        conn.execute(
            "UPDATE sync_queue SET status='pending', attempts=0, last_error=NULL, next_attempt_at=NULL, updated_at=?1 WHERE status='failed'",
            rusqlite::params![now_iso()],
        )?
    };
    if updated > 0 {
        state.log_activity(
            "sync",
            "Reintento manual",
            &format!("{updated} trabajos fallidos volvieron a la cola"),
            "info",
        );
        sync::notify_sync(&state);
    }
    Ok(json!({"requeued": updated, "counts": sync::queue_counts(&state)}))
}

#[tauri::command]
pub fn sync_clear_completed(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let removed = {
        let db = state.db();
        let conn = db.lock();
        conn.execute("DELETE FROM sync_queue WHERE status='done'", [])?
    };
    Ok(json!({"removed": removed, "counts": sync::queue_counts(&state)}))
}

#[tauri::command]
pub fn sync_delete_job(state: State<'_, Arc<AppState>>, id: i64) -> AppResult<Value> {
    let db = state.db();
    let conn = db.lock();
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM sync_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )
        .ok();
    match status.as_deref() {
        None => {
            return Err(AppError::Message(
                "El trabajo de sincronizacion no existe.".into(),
            ))
        }
        Some("running") => {
            return Err(AppError::Message(
                "No se puede eliminar un trabajo en curso.".into(),
            ))
        }
        _ => {}
    }
    conn.execute(
        "DELETE FROM sync_queue WHERE id = ?1",
        rusqlite::params![id],
    )?;
    drop(conn);
    drop(db);
    Ok(json!({"deleted": id, "counts": sync::queue_counts(&state)}))
}
