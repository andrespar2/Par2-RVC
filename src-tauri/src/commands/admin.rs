//! Comandos del panel de administración local y de la activación temporal offline.
//!
//! - `get_activation_status` es público porque el frontend lo necesita para decidir si muestra
//!   la pantalla de activación o la aplicación.
//! - El resto de comandos administrativos exigen un token de sesión válido (salvo setup/login).
//! - Nunca se registran ni devuelven contraseñas.

use crate::error::AppResult;
use crate::process::{self, ProcessRecord};
use crate::security::ActivationStatus;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn get_activation_status(state: State<'_, Arc<AppState>>) -> ActivationStatus {
    state.security.status()
}

#[tauri::command]
pub fn admin_setup(
    state: State<'_, Arc<AppState>>,
    username: String,
    password: String,
) -> AppResult<Value> {
    let token = state.security.setup_admin(&username, &password)?;
    state.log_activity(
        "admin",
        "Administrador local inicializado",
        "Credenciales guardadas localmente con Argon2id y DPAPI",
        "info",
    );
    Ok(json!({
        "token": token,
        "status": state.security.status(),
        "processes": process::manager().records(),
    }))
}

#[tauri::command]
pub fn admin_login(
    state: State<'_, Arc<AppState>>,
    username: String,
    password: String,
) -> AppResult<Value> {
    match state.security.login(&username, &password) {
        Ok(token) => {
            state.log_activity(
                "admin",
                "Sesión de administrador iniciada",
                "Acceso local verificado",
                "info",
            );
            Ok(json!({
                "token": token,
                "status": state.security.status(),
                "processes": process::manager().records(),
            }))
        }
        Err(e) => {
            state.log_activity(
                "admin",
                "Intento de acceso de administrador fallido",
                "Credenciales no válidas o acceso bloqueado temporalmente",
                "warning",
            );
            Err(e)
        }
    }
}

#[tauri::command]
pub fn admin_logout(state: State<'_, Arc<AppState>>, token: String) -> Value {
    state.security.admin_logout(&token);
    json!({ "ok": true })
}

#[tauri::command]
pub fn admin_validate(state: State<'_, Arc<AppState>>, token: String) -> bool {
    state.security.validate_session(&token).is_ok()
}

#[tauri::command]
pub fn admin_change_password(
    state: State<'_, Arc<AppState>>,
    token: String,
    current_password: String,
    new_password: String,
) -> AppResult<Value> {
    state
        .security
        .change_password(&token, &current_password, &new_password)?;
    state.log_activity(
        "admin",
        "Contraseña de administrador actualizada",
        "Hash Argon2id regenerado con sal nueva y protegido con DPAPI",
        "info",
    );
    Ok(json!({ "ok": true, "status": state.security.status() }))
}

#[tauri::command]
pub fn admin_activate(
    state: State<'_, Arc<AppState>>,
    token: String,
    days: f64,
) -> AppResult<ActivationStatus> {
    let status = state.security.activate(&token, days)?;
    state.log_activity(
        "admin",
        "Activación establecida",
        &format!(
            "Duración: {} días · vence: {}",
            status.duration_days.unwrap_or(days),
            status.expires_at.clone().unwrap_or_else(|| "?".into())
        ),
        "info",
    );
    Ok(status)
}

#[tauri::command]
pub fn admin_deactivate(
    state: State<'_, Arc<AppState>>,
    token: String,
) -> AppResult<ActivationStatus> {
    let status = state.security.deactivate(&token)?;
    state.log_activity(
        "admin",
        "Activación desactivada",
        "Las funciones protegidas quedan bloqueadas; los datos del usuario se conservan",
        "warning",
    );
    Ok(status)
}

#[tauri::command]
pub fn admin_processes(
    state: State<'_, Arc<AppState>>,
    token: String,
) -> AppResult<Vec<ProcessRecord>> {
    state.security.validate_session(&token)?;
    Ok(process::manager().records())
}
