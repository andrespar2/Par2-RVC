use crate::engine::inspect_model;
use crate::error::{AppError, AppResult};
use crate::models::{Character, Model};
use crate::rows::{get_character, get_model, list_models as rows_list_models};
use crate::state::AppState;
use crate::storage::{
    atomic_write, clean_path, copy_atomic, now_iso, safe_file_name, sha256_file, slugify,
    unique_path,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportModelInput {
    pub character_id: Option<String>,
    pub character_name: String,
    pub description: Option<String>,
    pub model_path: String,
    pub index_path: Option<String>,
    pub name: Option<String>,
    pub notes: Option<String>,
}

fn validate_name(name: &str) -> AppResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AppError::Message(
            "El nombre del personaje es obligatorio.".into(),
        ));
    }
    if trimmed.chars().count() > 80 {
        return Err(AppError::Message(
            "El nombre del personaje no puede superar 80 caracteres.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn ensure_character(
    conn: &rusqlite::Connection,
    character_id: Option<&str>,
    name: &str,
    description: &str,
) -> AppResult<Character> {
    if let Some(cid) = character_id.filter(|s| !s.trim().is_empty()) {
        if let Some(c) = get_character(conn, cid)? {
            return Ok(c);
        }
        return Err(AppError::Message("El personaje indicado no existe.".into()));
    }
    if let Some(existing) = crate::rows::list_characters(conn)?
        .into_iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
    {
        return Ok(existing);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_iso();
    conn.execute(
        "INSERT INTO characters(id, name, description, tags, status, created_at, updated_at) VALUES (?1,?2,?3,'[]','ready',?4,?4)",
        rusqlite::params![id, name, description, now],
    )?;
    get_character(conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo crear el personaje.".into()))
}

#[tauri::command]
pub fn list_characters(state: State<'_, Arc<AppState>>) -> AppResult<Vec<Character>> {
    let db = state.db();
    let conn = db.lock();
    crate::rows::list_characters(&conn)
}

#[tauri::command]
pub fn list_models(state: State<'_, Arc<AppState>>) -> AppResult<Vec<Model>> {
    let db = state.db();
    let conn = db.lock();
    rows_list_models(&conn)
}

#[tauri::command]
pub fn create_character(
    state: State<'_, Arc<AppState>>,
    name: String,
    description: Option<String>,
) -> AppResult<Character> {
    let name = validate_name(&name)?;
    let desc = description.unwrap_or_default().trim().to_string();
    let db = state.db();
    let conn = db.lock();
    let dup: i64 = conn.query_row(
        "SELECT COUNT(*) FROM characters WHERE LOWER(name) = LOWER(?1)",
        rusqlite::params![name],
        |r| r.get(0),
    )?;
    if dup > 0 {
        return Err(AppError::Message(format!(
            "Ya existe un personaje llamado «{name}»."
        )));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_iso();
    conn.execute(
        "INSERT INTO characters(id, name, description, tags, status, created_at, updated_at) VALUES (?1,?2,?3,'[]','ready',?4,?4)",
        rusqlite::params![id, name, desc, now],
    )?;
    drop(conn);
    state.log_activity("library", "Personaje creado", &name, "info");
    let conn = db.lock();
    get_character(&conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el personaje creado.".into()))
}

#[tauri::command]
pub fn update_character(
    state: State<'_, Arc<AppState>>,
    id: String,
    name: String,
    description: Option<String>,
    tags: Option<Vec<String>>,
) -> AppResult<Character> {
    let name = validate_name(&name)?;
    let db = state.db();
    let conn = db.lock();
    let Some(existing) = get_character(&conn, &id)? else {
        return Err(AppError::Message("El personaje no existe.".into()));
    };
    let dup: i64 = conn.query_row(
        "SELECT COUNT(*) FROM characters WHERE LOWER(name) = LOWER(?1) AND id <> ?2",
        rusqlite::params![name, id],
        |r| r.get(0),
    )?;
    if dup > 0 {
        return Err(AppError::Message(format!(
            "Ya existe otro personaje llamado «{name}»."
        )));
    }
    let desc = description.unwrap_or(existing.description);
    let tags_json = serde_json::to_string(&tags.unwrap_or(existing.tags))?;
    conn.execute(
        "UPDATE characters SET name = ?1, description = ?2, tags = ?3, updated_at = ?4 WHERE id = ?5",
        rusqlite::params![name, desc.trim(), tags_json, now_iso(), id],
    )?;
    drop(conn);
    state.log_activity("library", "Personaje actualizado", &name, "info");
    let conn = db.lock();
    get_character(&conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el personaje.".into()))
}

#[tauri::command]
pub fn delete_character(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_files: bool,
) -> AppResult<()> {
    if let Some(active_training) = state.training.active_job_id() {
        let db = state.db();
        let conn = db.lock();
        let job = crate::rows::get_training_job(&conn, &active_training)?;
        drop(conn);
        if let Some(j) = job {
            if j.character_id.as_deref() == Some(id.as_str()) {
                return Err(AppError::Message(
                    "No se puede eliminar el personaje mientras se entrena su modelo.".into(),
                ));
            }
        }
    }
    let db = state.db();
    let conn = db.lock();
    let Some(character) = get_character(&conn, &id)? else {
        return Err(AppError::Message("El personaje no existe.".into()));
    };
    let model_paths: Vec<String> = character
        .models
        .iter()
        .flat_map(|m| {
            let mut v = vec![m.file_path.clone()];
            if let Some(idx) = m.index_path.clone() {
                if !idx.is_empty() {
                    v.push(idx);
                }
            }
            v
        })
        .collect();
    conn.execute(
        "DELETE FROM models WHERE character_id = ?1",
        rusqlite::params![id],
    )?;
    conn.execute(
        "DELETE FROM characters WHERE id = ?1",
        rusqlite::params![id],
    )?;
    drop(conn);
    if delete_files {
        for model in &character.models {
            if let Some(parent) = Path::new(&model.file_path).parent() {
                if parent.starts_with(state.storage().models_dir()) {
                    let _ = fs::remove_dir_all(parent);
                }
            }
        }
        if let Some(avatar) = &character.avatar_path {
            let _ = fs::remove_file(avatar);
        }
    }
    let _ = model_paths;
    state.log_activity(
        "library",
        "Personaje eliminado",
        &format!(
            "{} ({})",
            character.name,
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

#[tauri::command]
pub fn duplicate_character(state: State<'_, Arc<AppState>>, id: String) -> AppResult<Character> {
    let db = state.db();
    let conn = db.lock();
    let Some(original) = get_character(&conn, &id)? else {
        return Err(AppError::Message("El personaje no existe.".into()));
    };
    let new_id = uuid::Uuid::new_v4().to_string();
    let now = now_iso();
    let mut new_name = format!("{} (copia)", original.name);
    if new_name.chars().count() > 80 {
        new_name = format!("{} copia", &original.name[..original.name.len().min(73)]);
    }
    let mut avatar_path = original.avatar_path.clone();
    if let Some(av) = &original.avatar_path {
        if let Some(ext) = Path::new(av).extension().and_then(|e| e.to_str()) {
            let dest = state
                .storage()
                .avatars_dir()
                .join(format!("{new_id}.{ext}"));
            if fs::copy(av, &dest).is_ok() {
                avatar_path = Some(clean_path(&dest));
            }
        }
    }
    let tags_json = serde_json::to_string(&original.tags)?;
    conn.execute(
        "INSERT INTO characters(id, name, description, avatar_path, tags, status, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,'ready',?6,?6)",
        rusqlite::params![new_id, new_name, original.description, avatar_path, tags_json, now],
    )?;
    let mut active_clone: Option<String> = None;
    for model in &original.models {
        let mid = uuid::Uuid::new_v4().to_string();
        let dir = state.storage().models_dir().join(&mid);
        fs::create_dir_all(&dir)?;
        let pth_name = Path::new(&model.file_path)
            .file_name()
            .map(|n| safe_file_name(&n.to_string_lossy(), "modelo.pth"))
            .unwrap_or_else(|| "modelo.pth".into());
        let dest_pth = dir.join(&pth_name);
        copy_atomic(Path::new(&model.file_path), &dest_pth)?;
        let mut dest_idx: Option<String> = None;
        if let Some(idx) = model
            .index_path
            .as_ref()
            .filter(|p| !p.is_empty() && Path::new(p).is_file())
        {
            let idx_name = Path::new(idx)
                .file_name()
                .map(|n| safe_file_name(&n.to_string_lossy(), "modelo.index"))
                .unwrap_or_else(|| "modelo.index".into());
            let dest = dir.join(idx_name);
            copy_atomic(Path::new(idx), &dest)?;
            dest_idx = Some(clean_path(&dest));
        }
        conn.execute(
            "INSERT INTO models(id, character_id, name, version, architecture, sample_rate, f0, file_path, index_path, sha256, index_sha256, size_bytes, index_size_bytes, engine_version, training_params, dataset_info, info, speaker_count, source, status, notes, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?22)",
            rusqlite::params![
                mid, new_id, model.name, model.version, model.architecture, model.sample_rate,
                if model.f0 { 1 } else { 0 }, clean_path(&dest_pth), dest_idx, model.sha256, model.index_sha256,
                model.size_bytes, model.index_size_bytes, model.engine_version,
                serde_json::to_string(&model.training_params)?, serde_json::to_string(&model.dataset_info)?,
                model.info, model.speaker_count, model.source, model.status, model.notes, now
            ],
        )?;
        if original.active_model_id.as_deref() == Some(model.id.as_str()) {
            active_clone = Some(mid);
        }
    }
    if active_clone.is_none() {
        // Si no habia modelo activo explicito, el primero clonado pasa a ser activo.
        active_clone = conn
            .query_row(
                "SELECT id FROM models WHERE character_id = ?1 ORDER BY created_at DESC LIMIT 1",
                rusqlite::params![new_id],
                |r| r.get::<_, String>(0),
            )
            .ok();
    }
    conn.execute(
        "UPDATE characters SET active_model_id = ?1 WHERE id = ?2",
        rusqlite::params![active_clone, new_id],
    )?;
    drop(conn);
    state.log_activity(
        "library",
        "Personaje duplicado",
        &format!("{} -> {}", original.name, new_name),
        "info",
    );
    let conn = db.lock();
    get_character(&conn, &new_id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar la copia.".into()))
}

#[tauri::command]
pub fn set_character_avatar(
    state: State<'_, Arc<AppState>>,
    id: String,
    source_path: String,
) -> AppResult<Character> {
    let src = PathBuf::from(&source_path);
    if !src.is_file() {
        return Err(AppError::Message(
            "La imagen seleccionada no existe.".into(),
        ));
    }
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&ext.as_str()) {
        return Err(AppError::Message(
            "Formato de imagen no soportado. Usa PNG, JPG, WEBP, GIF o BMP.".into(),
        ));
    }
    let db = state.db();
    let conn = db.lock();
    let Some(old) = get_character(&conn, &id)? else {
        return Err(AppError::Message("El personaje no existe.".into()));
    };
    let dest = state.storage().avatars_dir().join(format!("{id}.{ext}"));
    copy_atomic(&src, &dest)?;
    conn.execute(
        "UPDATE characters SET avatar_path = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![clean_path(&dest), now_iso(), id],
    )?;
    if let Some(old_path) = old.avatar_path {
        if old_path != clean_path(&dest) {
            let _ = fs::remove_file(old_path);
        }
    }
    drop(conn);
    let conn = db.lock();
    get_character(&conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el personaje.".into()))
}

#[tauri::command]
pub fn set_active_model(
    state: State<'_, Arc<AppState>>,
    character_id: String,
    model_id: String,
) -> AppResult<Character> {
    let db = state.db();
    let conn = db.lock();
    let Some(model) = get_model(&conn, &model_id)? else {
        return Err(AppError::Message("El modelo no existe.".into()));
    };
    if model.character_id.as_deref() != Some(character_id.as_str()) {
        return Err(AppError::Message(
            "El modelo no pertenece al personaje indicado.".into(),
        ));
    }
    if !Path::new(&model.file_path).is_file() {
        return Err(AppError::Message(
            "El archivo del modelo no existe en disco. No se puede activar.".into(),
        ));
    }
    conn.execute(
        "UPDATE characters SET active_model_id = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![model_id, now_iso(), character_id],
    )?;
    drop(conn);
    state.log_activity(
        "library",
        "Modelo activo cambiado",
        &format!("{} · {}", state.settings().language, model.name),
        "info",
    );
    let conn = db.lock();
    get_character(&conn, &character_id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el personaje.".into()))
}

#[tauri::command]
pub async fn import_model(
    state: State<'_, Arc<AppState>>,
    input: ImportModelInput,
) -> AppResult<Character> {
    state.security.require_active()?;
    let state = Arc::clone(&state);
    let character_name = validate_name(&input.character_name)?;
    let model_src = PathBuf::from(input.model_path.trim());
    if !model_src.is_file() {
        return Err(AppError::Message(
            "El archivo del modelo seleccionado no existe.".into(),
        ));
    }
    if model_src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.eq_ignore_ascii_case("pth"))
        .unwrap_or(true)
    {
        return Err(AppError::Message(
            "El modelo debe ser un archivo .pth de RVC.".into(),
        ));
    }
    let index_src = input
        .index_path
        .as_ref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    if let Some(idx) = &index_src {
        if !idx.is_file() {
            return Err(AppError::Message(
                "El archivo de indice FAISS seleccionado no existe.".into(),
            ));
        }
        if idx
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| !e.eq_ignore_ascii_case("index"))
            .unwrap_or(true)
        {
            return Err(AppError::Message(
                "El indice debe ser un archivo .index de FAISS.".into(),
            ));
        }
    }
    state.check_engine_files()?;
    let engine = state.engine.clone();
    let inspect_input = inspect_model(&engine, &model_src, index_src.as_deref());
    if inspect_input.get("valid").and_then(|v| v.as_bool()) != Some(true) {
        return Err(AppError::Message(format!(
            "El modelo no es un RVC valido: {}",
            inspect_input
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("error desconocido")
        )));
    }
    let model_id = uuid::Uuid::new_v4().to_string();
    let dir = state.storage().models_dir().join(&model_id);
    fs::create_dir_all(&dir)?;
    let orig_stem = model_src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "modelo".into());
    let safe_stem = safe_file_name(&orig_stem, "modelo");
    let dest_pth = dir.join(format!("{safe_stem}.pth"));
    copy_atomic(&model_src, &dest_pth)?;
    let mut dest_idx: Option<PathBuf> = None;
    if let Some(idx) = &index_src {
        let dest = dir.join(format!("{safe_stem}.index"));
        copy_atomic(idx, &dest)?;
        dest_idx = Some(dest);
    }
    let inspect = inspect_model(&engine, &dest_pth, dest_idx.as_deref());
    if inspect.get("valid").and_then(|v| v.as_bool()) != Some(true) {
        let _ = fs::remove_dir_all(&dir);
        return Err(AppError::Message(format!(
            "La validacion del modelo copiado fallo: {}",
            inspect
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("error desconocido")
        )));
    }
    let sha = sha256_file(&dest_pth)?;
    let idx_sha = match &dest_idx {
        Some(p) => Some(sha256_file(p)?),
        None => None,
    };
    let size = fs::metadata(&dest_pth).map(|m| m.len() as i64).unwrap_or(0);
    let idx_size = dest_idx
        .as_ref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    let model_name = input
        .name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| orig_stem.clone());
    let version = inspect
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("v2")
        .to_string();
    let sr = inspect
        .get("sample_rate")
        .and_then(|v| v.as_i64())
        .unwrap_or(40000);
    let f0 = inspect.get("f0").and_then(|v| v.as_i64()).unwrap_or(1);
    let info = inspect
        .get("info")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let speakers = inspect
        .get("speaker_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let now = now_iso();
    let db = state.db();
    let conn = db.lock();
    let character = ensure_character(
        &conn,
        input.character_id.as_deref(),
        &character_name,
        input.description.as_deref().unwrap_or(""),
    )?;
    let params = json!({
        "importedFrom": clean_path(&model_src),
        "originalName": orig_stem,
        "indexVectors": inspect.get("index_vectors"),
        "importedAt": now,
    });
    let dataset_info = json!({"source": "external", "hasIndex": dest_idx.is_some()});
    conn.execute(
        "INSERT INTO models(id, character_id, name, version, architecture, sample_rate, f0, file_path, index_path, sha256, index_sha256, size_bytes, index_size_bytes, engine_version, training_params, dataset_info, info, speaker_count, source, status, notes, created_at, updated_at)
         VALUES (?1,?2,?3,?4,'RVC',?5,?6,?7,?8,?9,?10,?11,?12,'externo',?13,?14,?15,?16,'imported','ready',?17,?18,?18)",
        rusqlite::params![
            model_id, character.id, model_name.trim(), version, sr, if f0 != 0 { 1 } else { 0 },
            clean_path(&dest_pth), dest_idx.as_ref().map(|p| clean_path(p)), sha, idx_sha, size, idx_size,
            serde_json::to_string(&params)?, serde_json::to_string(&dataset_info)?, info, speakers,
            input.notes.unwrap_or_default().trim(), now
        ],
    )?;
    conn.execute(
        "UPDATE characters SET active_model_id = ?1, status = 'ready', updated_at = ?2 WHERE id = ?3",
        rusqlite::params![model_id, now, character.id],
    )?;
    drop(conn);
    state.log_activity(
        "library",
        "Modelo importado",
        &format!(
            "{} · {} · {} Hz · {}",
            character.name,
            model_name.trim(),
            sr,
            if dest_idx.is_some() {
                "con indice"
            } else {
                "sin indice"
            }
        ),
        "success",
    );
    let conn = db.lock();
    get_character(&conn, &character.id)?
        .ok_or_else(|| AppError::Message("No se pudo recuperar el personaje.".into()))
}

#[tauri::command]
pub fn verify_model_integrity(
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> AppResult<Value> {
    let db = state.db();
    let conn = db.lock();
    let Some(model) = get_model(&conn, &model_id)? else {
        return Err(AppError::Message("El modelo no existe.".into()));
    };
    drop(conn);
    let mut file_ok = false;
    let mut sha_ok = false;
    let mut size_ok = false;
    let mut actual_sha = None;
    let path = PathBuf::from(&model.file_path);
    if path.is_file() {
        file_ok = true;
        let size = fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(-1);
        size_ok = model.size_bytes == 0 || size == model.size_bytes;
        if let Ok(actual) = sha256_file(&path) {
            sha_ok = match model.sha256.as_ref().filter(|s| !s.is_empty()) {
                Some(expected) => expected.eq_ignore_ascii_case(&actual),
                None => true,
            };
            actual_sha = Some(actual);
        }
    }
    let mut index_ok = true;
    let mut index_actual_sha = None;
    if let Some(idx) = model.index_path.as_ref().filter(|p| !p.is_empty()) {
        let ip = PathBuf::from(idx);
        if !ip.is_file() {
            index_ok = false;
        } else if let Ok(actual) = sha256_file(&ip) {
            index_ok = match model.index_sha256.as_ref().filter(|s| !s.is_empty()) {
                Some(expected) => expected.eq_ignore_ascii_case(&actual),
                None => true,
            };
            index_actual_sha = Some(actual);
        } else {
            index_ok = false;
        }
    }
    let ok = file_ok && sha_ok && size_ok && index_ok;
    let message = if ok {
        "Integridad verificada: el modelo y su indice coinciden con los metadatos guardados."
            .to_string()
    } else if !file_ok {
        "El archivo .pth del modelo no existe en disco.".to_string()
    } else if !index_ok {
        "El indice FAISS falta o su SHA-256 no coincide.".to_string()
    } else {
        "El SHA-256 o el tamano del modelo no coinciden con los metadatos guardados.".to_string()
    };
    Ok(json!({
        "ok": ok,
        "modelId": model.id,
        "fileOk": file_ok,
        "shaOk": sha_ok,
        "sizeOk": size_ok,
        "indexOk": index_ok,
        "expectedSha256": model.sha256,
        "actualSha256": actual_sha,
        "expectedIndexSha256": model.index_sha256,
        "actualIndexSha256": index_actual_sha,
        "message": message,
        "checkedAt": now_iso(),
    }))
}

fn add_file_to_zip(zip: &mut ZipWriter<File>, name: &str, path: &Path) -> AppResult<()> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6));
    zip.start_file(name, options)
        .map_err(|e| AppError::Message(format!("No se pudo agregar {name} al ZIP: {e}")))?;
    let mut f = File::open(path)?;
    std::io::copy(&mut f, zip)?;
    Ok(())
}

fn add_bytes_to_zip(zip: &mut ZipWriter<File>, name: &str, bytes: &[u8]) -> AppResult<()> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6));
    zip.start_file(name, options)
        .map_err(|e| AppError::Message(format!("No se pudo agregar {name} al ZIP: {e}")))?;
    zip.write_all(bytes)?;
    Ok(())
}

fn finish_zip(mut zip: ZipWriter<File>, dest: &Path) -> AppResult<Value> {
    zip.finish()
        .map_err(|e| AppError::Message(format!("No se pudo finalizar el ZIP: {e}")))?;
    let size = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    Ok(json!({"path": clean_path(dest), "sizeBytes": size}))
}

fn ensure_zip_path(dest: &str) -> AppResult<PathBuf> {
    let mut d = PathBuf::from(dest.trim());
    if d.as_os_str().is_empty() {
        return Err(AppError::Message(
            "Selecciona un archivo de destino .zip.".into(),
        ));
    }
    if d.extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.eq_ignore_ascii_case("zip"))
        .unwrap_or(true)
    {
        d.set_extension("zip");
    }
    if let Some(parent) = d.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(d)
}

#[tauri::command]
pub fn export_model(
    state: State<'_, Arc<AppState>>,
    model_id: String,
    dest_zip: String,
    include_checkpoints: bool,
) -> AppResult<Value> {
    state.security.require_active()?;
    let db = state.db();
    let conn = db.lock();
    let Some(model) = get_model(&conn, &model_id)? else {
        return Err(AppError::Message("El modelo no existe.".into()));
    };
    let character = match model.character_id.as_ref() {
        Some(cid) => get_character(&conn, cid)?,
        None => None,
    };
    drop(conn);
    let src = PathBuf::from(&model.file_path);
    if !src.is_file() {
        return Err(AppError::Message(
            "El archivo .pth del modelo no existe; no se puede exportar.".into(),
        ));
    }
    let dest = ensure_zip_path(&dest_zip)?;
    let tmp = unique_path(
        dest.parent().unwrap_or(Path::new(".")),
        &format!(".export-{}", uuid::Uuid::new_v4().simple()),
        "zip",
    );
    let file = File::create(&tmp)?;
    let mut zip = ZipWriter::new(file);
    let stem = safe_file_name(&model.name, "modelo");
    add_file_to_zip(&mut zip, &format!("{stem}/{stem}.pth"), &src)?;
    if let Some(idx) = model
        .index_path
        .as_ref()
        .filter(|p| !p.is_empty() && Path::new(p).is_file())
    {
        add_file_to_zip(&mut zip, &format!("{stem}/{stem}.index"), Path::new(idx))?;
    }
    let meta = json!({
        "kind": "par2rvc.model",
        "schemaVersion": 1,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "exportedAt": now_iso(),
        "character": character.as_ref().map(|c| json!({"name": c.name, "description": c.description, "tags": c.tags})),
        "model": {
            "name": model.name, "version": model.version, "architecture": model.architecture,
            "sampleRate": model.sample_rate, "f0": model.f0, "info": model.info,
            "speakerCount": model.speaker_count, "source": model.source, "notes": model.notes,
            "sha256": model.sha256, "indexSha256": model.index_sha256,
            "trainingParams": model.training_params, "datasetInfo": model.dataset_info,
            "createdAt": model.created_at,
        },
        "aiGenerated": true,
        "notice": "Modelo de voz sintetica entrenado o importado con Par2 RVC. Usalo solo con consentimiento y de forma transparente.",
    });
    add_bytes_to_zip(
        &mut zip,
        "metadata.json",
        serde_json::to_string_pretty(&meta)?.as_bytes(),
    )?;
    if include_checkpoints {
        if let Some(cp_dir) = model
            .dataset_info
            .get("checkpointDir")
            .and_then(|v| v.as_str())
        {
            let base = Path::new(cp_dir);
            if base.is_dir() {
                if let Ok(entries) = fs::read_dir(base) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let p = entry.path();
                        if p.is_file() {
                            if let Some(name) =
                                p.file_name().map(|n| n.to_string_lossy().to_string())
                            {
                                add_file_to_zip(
                                    &mut zip,
                                    &format!("{stem}/checkpoints/{name}"),
                                    &p,
                                )?;
                            }
                        }
                    }
                }
            }
        }
    }
    finish_zip(zip, &tmp)?;
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest)?;
    state.log_activity(
        "library",
        "Modelo exportado",
        &format!("{} -> {}", model.name, clean_path(&dest)),
        "info",
    );
    Ok(
        json!({"path": clean_path(&dest), "sizeBytes": fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)}),
    )
}

#[tauri::command]
pub fn export_character(
    state: State<'_, Arc<AppState>>,
    character_id: String,
    dest_zip: String,
) -> AppResult<Value> {
    state.security.require_active()?;
    let db = state.db();
    let conn = db.lock();
    let Some(character) = get_character(&conn, &character_id)? else {
        return Err(AppError::Message("El personaje no existe.".into()));
    };
    drop(conn);
    let dest = ensure_zip_path(&dest_zip)?;
    let tmp = unique_path(
        dest.parent().unwrap_or(Path::new(".")),
        &format!(".export-char-{}", uuid::Uuid::new_v4().simple()),
        "zip",
    );
    let file = File::create(&tmp)?;
    let mut zip = ZipWriter::new(file);
    let cslug = slugify(&character.name, "personaje");
    add_bytes_to_zip(
        &mut zip,
        &format!("{cslug}/personaje.json"),
        serde_json::to_string_pretty(&json!({
            "kind": "par2rvc.character", "schemaVersion": 1, "exportedAt": now_iso(),
            "name": character.name, "description": character.description, "tags": character.tags,
            "avatarIncluded": character.avatar_path.as_ref().map(|p| Path::new(p).is_file()).unwrap_or(false),
        }))?
        .as_bytes(),
    )?;
    if let Some(av) = character
        .avatar_path
        .as_ref()
        .filter(|p| Path::new(p).is_file())
    {
        let ext = Path::new(av)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png");
        add_file_to_zip(&mut zip, &format!("{cslug}/avatar.{ext}"), Path::new(av))?;
    }
    for (idx, model) in character.models.iter().enumerate() {
        let mslug = format!("{:02}_{}", idx + 1, slugify(&model.name, "modelo"));
        let src = Path::new(&model.file_path);
        if !src.is_file() {
            continue;
        }
        add_file_to_zip(&mut zip, &format!("{cslug}/{mslug}/model.pth"), src)?;
        if let Some(index) = model
            .index_path
            .as_ref()
            .filter(|p| !p.is_empty() && Path::new(p).is_file())
        {
            add_file_to_zip(
                &mut zip,
                &format!("{cslug}/{mslug}/model.index"),
                Path::new(index),
            )?;
        }
        let meta = json!({
            "name": model.name, "version": model.version, "sampleRate": model.sample_rate, "f0": model.f0,
            "sha256": model.sha256, "indexSha256": model.index_sha256, "info": model.info,
            "trainingParams": model.training_params, "datasetInfo": model.dataset_info,
            "notes": model.notes, "source": model.source, "createdAt": model.created_at,
        });
        add_bytes_to_zip(
            &mut zip,
            &format!("{cslug}/{mslug}/metadata.json"),
            serde_json::to_string_pretty(&meta)?.as_bytes(),
        )?;
    }
    finish_zip(zip, &tmp)?;
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest)?;
    state.log_activity(
        "library",
        "Personaje exportado",
        &format!("{} -> {}", character.name, clean_path(&dest)),
        "info",
    );
    Ok(
        json!({"path": clean_path(&dest), "sizeBytes": fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)}),
    )
}

#[tauri::command]
pub fn delete_model(
    state: State<'_, Arc<AppState>>,
    model_id: String,
    delete_files: bool,
) -> AppResult<()> {
    let db = state.db();
    let conn = db.lock();
    let Some(model) = get_model(&conn, &model_id)? else {
        return Err(AppError::Message("El modelo no existe.".into()));
    };
    if let Some(active) = state.training.active_job_id() {
        let job = crate::rows::get_training_job(&conn, &active)?;
        if job.as_ref().and_then(|j| j.model_id.as_deref()) == Some(model_id.as_str()) {
            return Err(AppError::Message(
                "No se puede eliminar el modelo de un entrenamiento en curso.".into(),
            ));
        }
    }
    conn.execute(
        "DELETE FROM models WHERE id = ?1",
        rusqlite::params![model_id],
    )?;
    conn.execute(
        "UPDATE characters SET active_model_id = NULL, updated_at = ?1 WHERE active_model_id = ?2",
        rusqlite::params![now_iso(), model_id],
    )?;
    // Si el personaje tiene mas modelos, activar el mas reciente.
    if let Some(cid) = &model.character_id {
        let replacement: Option<String> = conn
            .query_row(
                "SELECT id FROM models WHERE character_id = ?1 ORDER BY created_at DESC LIMIT 1",
                rusqlite::params![cid],
                |r| r.get(0),
            )
            .ok();
        if let Some(rep) = replacement {
            conn.execute(
                "UPDATE characters SET active_model_id = ?1 WHERE id = ?2",
                rusqlite::params![rep, cid],
            )?;
        }
    }
    drop(conn);
    if delete_files {
        if let Some(dir) = Path::new(&model.file_path).parent() {
            if dir.starts_with(state.storage().models_dir()) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
    state.log_activity(
        "library",
        "Modelo eliminado",
        &format!(
            "{} ({})",
            model.name,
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

#[allow(dead_code)]
pub fn path_to_data_url(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "image/png",
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[allow(dead_code)]
pub fn read_head(path: &Path, n: usize) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; n];
    let k = f.read(&mut buf)?;
    buf.truncate(k);
    Ok(buf)
}

#[allow(dead_code)]
pub fn write_marker(path: &Path, text: &str) -> AppResult<()> {
    atomic_write(path, text.as_bytes())
}
