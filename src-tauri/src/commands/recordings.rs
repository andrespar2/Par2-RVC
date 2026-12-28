use crate::error::{AppError, AppResult};
use crate::models::{Activity, Recording};
use crate::rows::{get_recording, list_activity, list_recordings as rows_list_recordings};
use crate::state::AppState;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn list_recordings(state: State<'_, Arc<AppState>>) -> AppResult<Vec<Recording>> {
    let db = state.db();
    let conn = db.lock();
    rows_list_recordings(&conn)
}

#[tauri::command]
pub fn rename_recording(
    state: State<'_, Arc<AppState>>,
    id: String,
    title: String,
) -> AppResult<Recording> {
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err(AppError::Message("El titulo no puede estar vacio.".into()));
    }
    if title.chars().count() > 120 {
        return Err(AppError::Message(
            "El titulo no puede superar 120 caracteres.".into(),
        ));
    }
    let db = state.db();
    let conn = db.lock();
    if get_recording(&conn, &id)?.is_none() {
        return Err(AppError::Message("La grabacion no existe.".into()));
    }
    conn.execute(
        "UPDATE recordings SET title = ?1 WHERE id = ?2",
        rusqlite::params![title, id],
    )?;
    get_recording(&conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar la grabacion.".into()))
}

#[tauri::command]
pub fn delete_recording(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_file: bool,
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    let Some(rec) = get_recording(&conn, &id)? else {
        return Err(AppError::Message("La grabacion no existe.".into()));
    };
    conn.execute(
        "DELETE FROM recordings WHERE id = ?1",
        rusqlite::params![id],
    )?;
    drop(conn);
    if delete_file {
        let path = Path::new(&rec.file_path);
        let storage = state.storage();
        // Solo borrar archivos dentro del almacenamiento de la aplicacion.
        if path.starts_with(storage.recordings_dir())
            || path.starts_with(storage.outputs_dir())
            || path.starts_with(storage.tts_dir())
        {
            let _ = fs::remove_file(path);
        }
    }
    state.log_activity(
        "recording",
        "Grabacion eliminada",
        &format!(
            "{} ({})",
            rec.title,
            if delete_file {
                "archivo eliminado"
            } else {
                "archivo conservado"
            }
        ),
        "warning",
    );
    Ok(())
}

#[tauri::command]
pub fn list_activity_log(
    state: State<'_, Arc<AppState>>,
    limit: Option<i64>,
    category: Option<String>,
    level: Option<String>,
) -> AppResult<Vec<Activity>> {
    let db = state.db();
    let conn = db.lock();
    let cat = category.as_deref().filter(|s| !s.is_empty() && *s != "all");
    let lvl = level.as_deref().filter(|s| !s.is_empty() && *s != "all");
    list_activity(&conn, limit.unwrap_or(300).clamp(1, 2000), cat, lvl)
}

#[tauri::command]
pub fn clear_activity_log(state: State<'_, Arc<AppState>>) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    conn.execute("DELETE FROM activity_log", [])?;
    drop(conn);
    state.log_activity(
        "system",
        "Historial limpiado",
        "Se elimino el historial de actividades",
        "warning",
    );
    Ok(())
}
