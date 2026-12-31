use crate::audio_tools::{self, DenoiseInput, SeparateInput};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde_json::Value;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn get_audio_tools_info(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || audio_tools::get_info(&state))
        .await
        .map_err(|e| {
            AppError::Message(format!(
                "No se pudo consultar el estado de las herramientas de audio: {e}"
            ))
        })
}

#[tauri::command]
pub async fn separate_audio(
    state: State<'_, Arc<AppState>>,
    input: SeparateInput,
) -> AppResult<Value> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || audio_tools::start_separation(&state, input))
        .await
        .map_err(|e| {
            AppError::Message(format!(
                "La separacion de pistas fallo de forma inesperada: {e}"
            ))
        })?
}

#[tauri::command]
pub async fn denoise_audio(
    state: State<'_, Arc<AppState>>,
    input: DenoiseInput,
) -> AppResult<Value> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || audio_tools::start_denoise(&state, input))
        .await
        .map_err(|e| {
            AppError::Message(format!(
                "La reduccion de ruido fallo de forma inesperada: {e}"
            ))
        })?
}

#[tauri::command]
pub fn cancel_audio_tool(state: State<'_, Arc<AppState>>) -> Value {
    audio_tools::cancel(&state)
}
