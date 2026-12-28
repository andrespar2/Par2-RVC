use crate::error::{AppError, AppResult};
use crate::models::TtsItem;
use crate::rows::{get_tts_item, list_tts_items as rows_list_tts_items};
use crate::state::AppState;
use crate::tts::{self, TtsDraftInput, TtsGenerateInput};
use serde_json::Value;
use std::fs;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn get_tts_voices(
    state: State<'_, Arc<AppState>>,
    refresh: Option<bool>,
) -> AppResult<Value> {
    let state = Arc::clone(&state);
    let result = tauri::async_runtime::spawn_blocking(move || {
        tts::catalog(&state, refresh.unwrap_or(false))
    })
    .await
    .map_err(|e| AppError::Message(format!("No se pudieron listar las voces TTS: {e}")))?;
    Ok(result)
}

#[tauri::command]
pub fn tts_autosave(state: State<'_, Arc<AppState>>, draft: TtsDraftInput) -> AppResult<TtsItem> {
    tts::autosave_draft(&state, draft)
}

#[tauri::command]
pub async fn tts_generate(
    state: State<'_, Arc<AppState>>,
    input: TtsGenerateInput,
) -> AppResult<TtsItem> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || tts::generate_blocking(&state, input))
        .await
        .map_err(|e| {
            AppError::Message(format!("La generacion TTS fallo de forma inesperada: {e}"))
        })?
}

#[tauri::command]
pub fn list_tts_items(state: State<'_, Arc<AppState>>) -> AppResult<Vec<TtsItem>> {
    let db = state.db();
    let conn = db.lock();
    rows_list_tts_items(&conn, 300)
}

#[tauri::command]
pub fn delete_tts_item(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_files: bool,
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    let Some(item) = get_tts_item(&conn, &id)? else {
        return Err(AppError::Message("El elemento TTS no existe.".into()));
    };
    conn.execute("DELETE FROM tts_items WHERE id = ?1", rusqlite::params![id])?;
    drop(conn);
    if delete_files {
        let dir = state.storage().tts_dir().join(&id);
        if dir.starts_with(state.storage().tts_dir()) {
            let _ = fs::remove_dir_all(dir);
        }
    }
    state.log_activity(
        "tts",
        "Elemento TTS eliminado",
        &format!(
            "{}… ({})",
            item.text.chars().take(40).collect::<String>(),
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
