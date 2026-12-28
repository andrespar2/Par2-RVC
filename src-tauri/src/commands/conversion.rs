use crate::convert::{convert_files_blocking, ConvertInput};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde_json::Value;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn convert_files(
    state: State<'_, Arc<AppState>>,
    input: ConvertInput,
) -> AppResult<Value> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || convert_files_blocking(&state, input))
        .await
        .map_err(|e| AppError::Message(format!("La conversion fallo de forma inesperada: {e}")))?
}
