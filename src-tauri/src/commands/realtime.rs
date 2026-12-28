use crate::error::{AppError, AppResult};
use crate::realtime::{self, RealtimeParams};
use crate::state::AppState;
use serde_json::Value;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn realtime_start(
    state: State<'_, Arc<AppState>>,
    params: RealtimeParams,
) -> AppResult<Value> {
    state.security.require_active()?;
    let state_task = Arc::clone(&state);
    let params_for_settings = params.clone();
    let info = tauri::async_runtime::spawn_blocking(move || realtime::start(&state_task, params))
        .await
        .map_err(|e| AppError::Message(format!("No se pudo iniciar el tiempo real: {e}")))??;
    if let Err(e) = realtime::update_settings_from_session(&state, &params_for_settings) {
        state.log_activity(
            "realtime",
            "No se guardo la configuracion de tiempo real",
            &e.to_string(),
            "warning",
        );
    }
    Ok(info)
}

#[tauri::command]
pub async fn realtime_stop(state: State<'_, Arc<AppState>>) -> AppResult<Value> {
    let state = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || realtime::stop(&state))
        .await
        .map_err(|e| AppError::Message(format!("No se pudo detener el tiempo real: {e}")))?
}

#[tauri::command]
pub fn realtime_status(state: State<'_, Arc<AppState>>) -> Value {
    realtime::status(&state)
}
