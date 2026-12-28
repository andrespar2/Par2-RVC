use crate::error::{AppError, AppResult};
use crate::models::{SyncConfig, SyncHistory, SyncJob, TtsItem};
use crate::rows::{
    get_model, get_recording, get_training_job, get_tts_item, list_activity, list_models,
    list_recordings, list_sync_history, list_sync_jobs, list_training_jobs, list_tts_items,
    sync_job_from_row, SYNC_COLS,
};
use crate::state::AppState;
use crate::storage::{
    atomic_write, atomic_write_json, clean_path, now_iso, safe_file_name, sha256_bytes, sha256_file,
};
use base64::Engine;
use chrono::{Duration, Utc};
use parking_lot::RwLock;
use reqwest::{header, Method, StatusCode};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};
use tokio::sync::{Mutex as AsyncMutex, Notify};

const KEYRING_SERVICE: &str = "Par2RVC.GitHub";
const KEYRING_USER: &str = "token";
const MAX_ATTEMPTS: i64 = 6;
const SYNC_CATEGORIES: [&str; 5] = ["models", "audios", "texts", "projects", "config"];

#[derive(Default)]
pub struct SyncRuntime {
    pub processing: bool,
    pub message: String,
    pub last_error: Option<String>,
    pub last_success_at: Option<String>,
    pub connection: Option<Value>,
    pub updated_at: Option<String>,
}

pub struct SyncManager {
    pub process_lock: AsyncMutex<()>,
    pub notify: Notify,
    pub runtime: RwLock<SyncRuntime>,
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            process_lock: AsyncMutex::new(()),
            notify: Notify::new(),
            runtime: RwLock::new(SyncRuntime::default()),
        }
    }
    pub fn set_status(&self, processing: bool, message: impl Into<String>) {
        let mut rt = self.runtime.write();
        rt.processing = processing;
        rt.message = message.into();
        rt.updated_at = Some(now_iso());
    }
    pub fn set_error(&self, error: impl Into<String>) {
        let mut rt = self.runtime.write();
        rt.last_error = Some(error.into());
        rt.updated_at = Some(now_iso());
    }
}

// ---------------------------------------------------------------------------
// Tokens: nunca se devuelven al frontend ni se guardan en SQLite
// ---------------------------------------------------------------------------
fn keyring_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("Administrador de credenciales: {e}"))
}

pub fn save_token(token: &str) -> Result<(), String> {
    let t = token.trim();
    if t.is_empty() {
        return Err("El token esta vacio.".into());
    }
    if t.len() < 20 || t.contains('\n') || t.contains('\r') {
        return Err("El token no tiene un formato valido.".into());
    }
    keyring_entry()?.set_password(t).map_err(|e| {
        format!("No se pudo guardar el token en el Administrador de credenciales de Windows: {e}")
    })
}

pub fn delete_token() -> Result<(), String> {
    match keyring_entry()?.delete_credential() {
        Ok(_) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("No se pudo eliminar el token: {e}")),
    }
}

fn token_from_keyring() -> Option<String> {
    keyring_entry()
        .ok()?
        .get_password()
        .ok()
        .filter(|t| !t.trim().is_empty())
}

fn token_from_gh() -> Option<String> {
    let gh = crate::engine::which("gh")?;
    let out = Command::new(gh)
        .args(["auth", "token"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

fn token_from_git_credential_manager() -> Option<String> {
    let mut child = Command::new("git")
        .args(["credential", "fill"])
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(b"protocol=https\nhost=github.com\n\n");
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(pass) = line.strip_prefix("password=") {
            if !pass.trim().is_empty() {
                return Some(pass.trim().to_string());
            }
        }
    }
    None
}

pub fn resolve_token() -> Option<(String, String)> {
    if let Ok(t) = std::env::var("PAR2RVC_SYNC_TOKEN") {
        if !t.trim().is_empty() {
            return Some((
                t.trim().to_string(),
                "variable de entorno PAR2RVC_SYNC_TOKEN".into(),
            ));
        }
    }
    if let Some(t) = token_from_keyring() {
        return Some((t, "Administrador de credenciales de Windows".into()));
    }
    if let Some(t) = token_from_gh() {
        return Some((t, "GitHub CLI (gh)".into()));
    }
    if let Some(t) = token_from_git_credential_manager() {
        return Some((t, "Administrador de credenciales de Windows (Git)".into()));
    }
    None
}

pub fn token_status() -> (bool, Option<String>) {
    match resolve_token() {
        Some((_, source)) => (true, Some(source)),
        None => (false, None),
    }
}

// ---------------------------------------------------------------------------
// Utilidades Git / GitHub
// ---------------------------------------------------------------------------
pub fn git_blob_sha1(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn backoff_seconds(attempts: i64) -> i64 {
    let exp = (attempts - 1).clamp(0, 10) as u32;
    (5i64.saturating_mul(1i64 << exp)).min(3600)
}

fn validate_segment(label: &str, value: &str) -> Result<(), String> {
    let v = value.trim();
    if v.is_empty() || v.len() > 100 {
        return Err(format!("{label} no es valido."));
    }
    if !v
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        return Err(format!("{label} contiene caracteres no permitidos."));
    }
    Ok(())
}

pub fn validate_sync_config(cfg: &SyncConfig) -> Result<(), String> {
    validate_segment("El propietario de GitHub", &cfg.owner)?;
    validate_segment("El repositorio", &cfg.repo)?;
    validate_segment("La rama", &cfg.branch)?;
    validate_segment("La etiqueta de release", &cfg.release_tag)?;
    if !(1..=1024).contains(&cfg.large_file_threshold_mb) {
        return Err("El umbral de archivo grande debe estar entre 1 y 1024 MB.".into());
    }
    if cfg.include.is_empty() {
        return Err("Selecciona al menos una categoria para sincronizar.".into());
    }
    for item in &cfg.include {
        if !SYNC_CATEGORIES.contains(&item.as_str()) {
            return Err(format!("Categoria de sincronizacion desconocida: {item}"));
        }
    }
    Ok(())
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|s| urlencoding::encode(s).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Debug, Clone)]
pub struct SyncError {
    pub message: String,
    pub retryable: bool,
    pub status: Option<u16>,
}

impl SyncError {
    fn local(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
            status: None,
        }
    }
    fn retry(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
            status: None,
        }
    }
    fn from_status(status: StatusCode, body: &Value) -> Self {
        let api_msg = body
            .get("message")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| status.canonical_reason().unwrap_or("error").to_string());
        let rate_limited = status.as_u16() == 429
            || (status.as_u16() == 403 && api_msg.to_lowercase().contains("rate limit"))
            || (status.as_u16() == 403 && api_msg.to_lowercase().contains("abuse"));
        let retryable = status.is_server_error() || rate_limited || status.as_u16() == 408;
        Self {
            message: format!("GitHub API {}: {}", status.as_u16(), api_msg),
            retryable,
            status: Some(status.as_u16()),
        }
    }
}

impl From<reqwest::Error> for SyncError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() || e.is_connect() || e.is_request() || e.is_body() || e.is_decode() {
            SyncError::retry(format!("Error de red con GitHub: {}", e.without_url()))
        } else {
            SyncError::local(format!("Error de GitHub: {}", e.without_url()))
        }
    }
}

pub struct GitHubClient {
    http: reqwest::Client,
    token: String,
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub release_tag: String,
    pub threshold_bytes: u64,
}

impl GitHubClient {
    pub fn from_config(cfg: &SyncConfig, token: String) -> Result<Self, SyncError> {
        validate_sync_config(cfg).map_err(SyncError::local)?;
        let http = reqwest::Client::builder()
            .user_agent("Par2RVC/1.0")
            .connect_timeout(StdDuration::from_secs(20))
            .timeout(StdDuration::from_secs(1800))
            .build()?;
        Ok(Self {
            http,
            token,
            owner: cfg.owner.trim().to_string(),
            repo: cfg.repo.trim().to_string(),
            branch: cfg.branch.trim().to_string(),
            release_tag: cfg.release_tag.trim().to_string(),
            threshold_bytes: cfg.large_file_threshold_mb.saturating_mul(1024 * 1024),
        })
    }

    fn repo_api(&self, suffix: &str) -> String {
        format!(
            "https://api.github.com/repos/{}/{}{}",
            self.owner, self.repo, suffix
        )
    }

    async fn request_raw(
        &self,
        method: Method,
        url: &str,
        body: Option<Value>,
    ) -> Result<(StatusCode, Value, header::HeaderMap), SyncError> {
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(&self.token)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let text = resp.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| json!({"message": text.chars().take(300).collect::<String>()}));
        Ok((status, value, headers))
    }

    async fn request_ok(
        &self,
        method: Method,
        url: &str,
        body: Option<Value>,
    ) -> Result<(Value, header::HeaderMap), SyncError> {
        let (status, value, headers) = self.request_raw(method, url, body).await?;
        if status.is_success() {
            Ok((value, headers))
        } else {
            Err(SyncError::from_status(status, &value))
        }
    }

    pub async fn ensure_branch(&self) -> Result<(), SyncError> {
        let url = self.repo_api(&format!("/branches/{}", urlencoding::encode(&self.branch)));
        let (status, value, _) = self.request_raw(Method::GET, &url, None).await?;
        if status.is_success() {
            return Ok(());
        }
        if status.as_u16() != 404 {
            return Err(SyncError::from_status(status, &value));
        }
        // La rama no existe: crearla desde la rama por defecto.
        let (repo, _) = self
            .request_ok(Method::GET, &self.repo_api(""), None)
            .await?;
        let default_branch = repo
            .get("default_branch")
            .and_then(|v| v.as_str())
            .unwrap_or("main")
            .to_string();
        let ref_url = self.repo_api(&format!(
            "/git/ref/heads/{}",
            urlencoding::encode(&default_branch)
        ));
        let (ref_value, _) = self.request_ok(Method::GET, &ref_url, None).await?;
        // (la rama por defecto debe existir; si el repositorio esta vacio se informa el error de GitHub)
        let sha = ref_value
            .pointer("/object/sha")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                SyncError::local(
                    "No se pudo obtener el SHA de la rama por defecto del repositorio.",
                )
            })?
            .to_string();
        let body = json!({"ref": format!("refs/heads/{}", self.branch), "sha": sha});
        let (st, val, _) = self
            .request_raw(Method::POST, &self.repo_api("/git/refs"), Some(body))
            .await?;
        if st.is_success() || st.as_u16() == 422 {
            Ok(())
        } else {
            Err(SyncError::from_status(st, &val))
        }
    }

    async fn get_contents_meta(&self, remote_path: &str) -> Result<Option<Value>, SyncError> {
        let url = self.repo_api(&format!(
            "/contents/{}?ref={}",
            encode_path(remote_path),
            urlencoding::encode(&self.branch)
        ));
        let (status, value, _) = self.request_raw(Method::GET, &url, None).await?;
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(SyncError::from_status(status, &value));
        }
        if value.get("type").and_then(|v| v.as_str()) != Some("file") {
            return Err(SyncError::local(format!(
                "La ruta remota {remote_path} existe pero no es un archivo."
            )));
        }
        Ok(Some(value))
    }

    async fn get_file_text_and_sha(
        &self,
        remote_path: &str,
    ) -> Result<Option<(String, String)>, SyncError> {
        let Some(meta) = self.get_contents_meta(remote_path).await? else {
            return Ok(None);
        };
        let sha = meta
            .get("sha")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(content) = meta.get("content").and_then(|v| v.as_str()) {
            if !content.is_empty() {
                let cleaned: String = content.chars().filter(|c| !c.is_whitespace()).collect();
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(cleaned) {
                    return Ok(Some((String::from_utf8_lossy(&bytes).to_string(), sha)));
                }
            }
        }
        if let Some(download_url) = meta.get("download_url").and_then(|v| v.as_str()) {
            let resp = self
                .http
                .get(download_url)
                .bearer_auth(&self.token)
                .header(header::ACCEPT, "application/vnd.github.raw")
                .send()
                .await?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                let v: Value = serde_json::from_str(&text).unwrap_or_else(
                    |_| json!({"message": text.chars().take(200).collect::<String>()}),
                );
                return Err(SyncError::from_status(status, &v));
            }
            return Ok(Some((text, sha)));
        }
        Err(SyncError::local(format!(
            "No se pudo leer el contenido remoto de {remote_path}."
        )))
    }

    async fn put_contents(
        &self,
        remote_path: &str,
        bytes: &[u8],
        message: &str,
        sha: Option<&str>,
    ) -> Result<(StatusCode, Value), SyncError> {
        let url = self.repo_api(&format!("/contents/{}", encode_path(remote_path)));
        let mut body = json!({
            "message": message,
            "content": base64::engine::general_purpose::STANDARD.encode(bytes),
            "branch": self.branch,
        });
        if let Some(s) = sha {
            body["sha"] = json!(s);
        }
        let (status, value, _) = self.request_raw(Method::PUT, &url, Some(body)).await?;
        Ok((status, value))
    }

    async fn upload_small(&self, remote_path: &str, bytes: &[u8]) -> Result<String, SyncError> {
        let expected_blob = git_blob_sha1(bytes);
        let message = format!("feat(sync): subir {remote_path}");
        let mut last_err: Option<SyncError> = None;
        for attempt in 0..3 {
            let existing = self.get_contents_meta(remote_path).await?;
            if let Some(meta) = &existing {
                if meta.get("sha").and_then(|v| v.as_str()) == Some(expected_blob.as_str()) {
                    return Ok(expected_blob); // Ya esta identico en remoto
                }
            }
            let sha = existing
                .as_ref()
                .and_then(|m| m.get("sha"))
                .and_then(|v| v.as_str());
            let (status, value) = self.put_contents(remote_path, bytes, &message, sha).await?;
            if status.is_success() {
                let remote_sha = value
                    .pointer("/content/sha")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if remote_sha == expected_blob {
                    return Ok(remote_sha);
                }
                // Verificar releyendo metadatos.
                if let Some(meta) = self.get_contents_meta(remote_path).await? {
                    let meta_sha = meta.get("sha").and_then(|v| v.as_str()).unwrap_or("");
                    if meta_sha == expected_blob {
                        return Ok(meta_sha.to_string());
                    }
                }
                return Err(SyncError::local(format!(
                    "La verificacion remota de {remote_path} no coincide con el SHA local (esperado {expected_blob})."
                )));
            }
            let err = SyncError::from_status(status, &value);
            if (status.as_u16() == 409 || status.as_u16() == 422) && attempt < 2 {
                last_err = Some(err);
                tokio::time::sleep(StdDuration::from_millis(600 * (attempt as u64 + 1))).await;
                continue;
            }
            return Err(err);
        }
        Err(last_err.unwrap_or_else(|| {
            SyncError::retry("No se pudo completar la subida tras varios intentos.")
        }))
    }

    async fn ensure_release(&self) -> Result<Value, SyncError> {
        self.ensure_branch().await?;
        let tag_url = self.repo_api(&format!(
            "/releases/tags/{}",
            urlencoding::encode(&self.release_tag)
        ));
        let (status, value, _) = self.request_raw(Method::GET, &tag_url, None).await?;
        if status.is_success() {
            return Ok(value);
        }
        if status.as_u16() != 404 {
            return Err(SyncError::from_status(status, &value));
        }
        let body = json!({
            "tag_name": self.release_tag,
            "target_commitish": self.branch,
            "name": "Par2 RVC · Datos sincronizados",
            "body": "Almacenamiento de archivos grandes (modelos RVC, indices y audios) sincronizados por Par2 RVC. No editar manualmente.",
            "draft": false,
            "prerelease": true
        });
        let (st, val, _) = self
            .request_raw(Method::POST, &self.repo_api("/releases"), Some(body))
            .await?;
        if st.is_success() {
            return Ok(val);
        }
        if st.as_u16() == 422 {
            let (s2, v2, _) = self.request_raw(Method::GET, &tag_url, None).await?;
            if s2.is_success() {
                return Ok(v2);
            }
        }
        Err(SyncError::from_status(st, &val))
    }

    async fn upload_large(
        &self,
        remote_path: &str,
        sha256: &str,
        bytes: &[u8],
    ) -> Result<Value, SyncError> {
        let release = self.ensure_release().await?;
        let release_id = release
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| SyncError::local("GitHub no devolvio el ID del release de datos."))?;
        let file_name = Path::new(remote_path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archivo".into());
        let asset_name = format!(
            "{}-{}",
            &sha256[..12.min(sha256.len())],
            safe_file_name(&file_name, "archivo")
        );
        let assets_url = self.repo_api(&format!("/releases/{release_id}/assets?per_page=100"));
        let (assets, _) = self.request_ok(Method::GET, &assets_url, None).await?;
        let find_asset = |assets: &Value| -> Option<Value> {
            assets.as_array().and_then(|arr| {
                arr.iter()
                    .find(|a| a.get("name").and_then(|v| v.as_str()) == Some(asset_name.as_str()))
                    .cloned()
            })
        };
        if let Some(asset) = find_asset(&assets) {
            if asset.get("size").and_then(|v| v.as_u64()) == Some(bytes.len() as u64) {
                return Ok(
                    json!({"assetName": asset_name, "assetId": asset.get("id"), "url": asset.get("browser_download_url"), "reused": true}),
                );
            }
            // Tamano inesperado con nombre content-addressed: eliminar y resubir.
            if let Some(asset_id) = asset.get("id").and_then(|v| v.as_i64()) {
                let _ = self
                    .request_ok(
                        Method::DELETE,
                        &self.repo_api(&format!("/releases/assets/{asset_id}")),
                        None,
                    )
                    .await;
            }
        }
        let upload_url = format!(
            "https://uploads.github.com/repos/{}/{}/releases/{}/assets?name={}",
            self.owner,
            self.repo,
            release_id,
            urlencoding::encode(&asset_name)
        );
        let resp = self
            .http
            .post(&upload_url)
            .bearer_auth(&self.token)
            .header(header::USER_AGENT, "Par2RVC/1.0")
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes.to_vec())
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| json!({"message": text.chars().take(300).collect::<String>()}));
        if status.is_success() {
            let size = value.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if size != bytes.len() as u64 {
                return Err(SyncError::retry(format!(
                    "El recurso subido a GitHub Releases tiene tamano {size} y se esperaban {} bytes.",
                    bytes.len()
                )));
            }
            return Ok(json!({
                "assetName": asset_name,
                "assetId": value.get("id"),
                "url": value.get("browser_download_url"),
                "reused": false
            }));
        }
        if status.as_u16() == 422
            && value
                .get("message")
                .and_then(|v| v.as_str())
                .map(|m| m.contains("already_exists"))
                .unwrap_or(false)
        {
            let (assets2, _) = self.request_ok(Method::GET, &assets_url, None).await?;
            if let Some(asset) = find_asset(&assets2) {
                if asset.get("size").and_then(|v| v.as_u64()) == Some(bytes.len() as u64) {
                    return Ok(
                        json!({"assetName": asset_name, "assetId": asset.get("id"), "url": asset.get("browser_download_url"), "reused": true}),
                    );
                }
            }
        }
        Err(SyncError::from_status(status, &value))
    }

    async fn update_manifest(&self, remote_path: &str, entry: Value) -> Result<(), SyncError> {
        let manifest_path = "par2rvc/manifest.json";
        let mut last_err: Option<SyncError> = None;
        for attempt in 0..4 {
            let current = self.get_file_text_and_sha(manifest_path).await?;
            let (mut manifest, sha) = match current {
                Some((text, sha)) => (
                    serde_json::from_str::<Value>(&text)
                        .unwrap_or_else(|_| json!({"version": 1, "files": {}})),
                    Some(sha),
                ),
                None => (json!({"version": 1, "files": {}}), None),
            };
            if !manifest
                .get("files")
                .map(|f| f.is_object())
                .unwrap_or(false)
            {
                manifest["files"] = json!({});
            }
            manifest["version"] = json!(1);
            manifest["updatedAt"] = json!(now_iso());
            manifest["files"][remote_path] = entry.clone();
            let bytes = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| SyncError::local(e.to_string()))?;
            let (status, value) = self
                .put_contents(
                    manifest_path,
                    &bytes,
                    "chore(sync): actualizar manifiesto de datos",
                    sha.as_deref(),
                )
                .await?;
            if status.is_success() {
                let remote_sha = value
                    .pointer("/content/sha")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if remote_sha == git_blob_sha1(&bytes) {
                    return Ok(());
                }
                last_err = Some(SyncError::retry(
                    "El manifiesto remoto no coincide con el local; reintentando.",
                ));
                continue;
            }
            let err = SyncError::from_status(status, &value);
            if (status.as_u16() == 409 || status.as_u16() == 422) && attempt < 3 {
                last_err = Some(err);
                continue;
            }
            return Err(err);
        }
        Err(last_err
            .unwrap_or_else(|| SyncError::retry("No se pudo actualizar el manifiesto remoto.")))
    }

    pub async fn process_job(&self, job: &SyncJob) -> Result<String, SyncError> {
        if job.action != "upload" {
            return Err(SyncError::local(format!(
                "Accion de sincronizacion no soportada: {}",
                job.action
            )));
        }
        let path = Path::new(&job.local_path);
        let meta = fs::metadata(path).map_err(|_| {
            SyncError::local(format!("El archivo local ya no existe: {}", job.local_path))
        })?;
        if meta.len() != job.size_bytes as u64 {
            return Err(SyncError::local(format!(
                "El archivo {} cambio de tamano desde que se encolo ({} != {}). Vuelve a encolarlo.",
                job.local_path, meta.len(), job.size_bytes
            )));
        }
        let bytes = fs::read(path)
            .map_err(|e| SyncError::local(format!("No se pudo leer {}: {e}", job.local_path)))?;
        let local_sha = sha256_bytes(&bytes);
        if local_sha != job.sha256 {
            return Err(SyncError::local(format!(
                "Comprobacion de integridad fallida para {}: el SHA-256 cambio desde que se encolo. Vuelve a encolarlo.",
                job.local_path
            )));
        }
        if bytes.len() as u64 > self.threshold_bytes {
            let up = self
                .upload_large(&job.remote_path, &local_sha, &bytes)
                .await?;
            let entry = json!({
                "storage": "release",
                "assetName": up.get("assetName"),
                "assetId": up.get("assetId"),
                "url": up.get("url"),
                "sha256": local_sha,
                "size": bytes.len(),
                "releaseTag": self.release_tag,
                "updatedAt": now_iso()
            });
            self.update_manifest(&job.remote_path, entry).await?;
            Ok(format!(
                "{} subido a GitHub Releases ({:.2} MB, asset {})",
                job.remote_path,
                bytes.len() as f64 / 1_048_576.0,
                up.get("assetName").and_then(|v| v.as_str()).unwrap_or("?")
            ))
        } else {
            let blob = self.upload_small(&job.remote_path, &bytes).await?;
            let entry = json!({
                "storage": "repo",
                "path": job.remote_path,
                "remoteBlobSha": blob,
                "sha256": local_sha,
                "size": bytes.len(),
                "updatedAt": now_iso()
            });
            self.update_manifest(&job.remote_path, entry).await?;
            Ok(format!(
                "{} subido al repositorio ({} bytes, rama {})",
                job.remote_path,
                bytes.len(),
                self.branch
            ))
        }
    }

    pub async fn test_connection(&self) -> Value {
        let (st_user, user, _) = match self
            .request_raw(Method::GET, "https://api.github.com/user", None)
            .await
        {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "message": e.message}),
        };
        if !st_user.is_success() {
            return json!({"ok": false, "message": SyncError::from_status(st_user, &user).message});
        }
        let login = user
            .get("login")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let (st_repo, repo, headers) = match self
            .request_raw(Method::GET, &self.repo_api(""), None)
            .await
        {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "login": login, "message": e.message}),
        };
        if !st_repo.is_success() {
            return json!({
                "ok": false,
                "login": login,
                "message": format!("No se pudo acceder a {}/{}: {}", self.owner, self.repo, SyncError::from_status(st_repo, &repo).message),
            });
        }
        let scopes = headers
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let private = repo
            .get("private")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let default_branch = repo
            .get("default_branch")
            .and_then(|v| v.as_str())
            .unwrap_or("main")
            .to_string();
        let can_push = repo
            .pointer("/permissions/push")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let (st_branch, _, _) = match self
            .request_raw(
                Method::GET,
                &self.repo_api(&format!("/branches/{}", urlencoding::encode(&self.branch))),
                None,
            )
            .await
        {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "login": login, "message": e.message}),
        };
        let branch_exists = st_branch.is_success();
        let ok = can_push && st_branch.is_success() || (can_push && st_branch.as_u16() == 404);
        let message = if !can_push {
            format!("Autenticado como {login}, pero el token no tiene permiso de escritura (push) sobre {}/{}.", self.owner, self.repo)
        } else if branch_exists {
            format!(
                "Conexion correcta como {login}. Rama {} disponible en {}/{}.",
                self.branch, self.owner, self.repo
            )
        } else {
            format!("Conexion correcta como {login}. La rama {} no existe todavia; se creara al sincronizar.", self.branch)
        };
        json!({
            "ok": ok,
            "login": login,
            "repo": format!("{}/{}", self.owner, self.repo),
            "private": private,
            "defaultBranch": default_branch,
            "branch": self.branch,
            "branchExists": branch_exists,
            "canPush": can_push,
            "scopes": scopes,
            "message": message,
            "checkedAt": now_iso(),
        })
    }
}

// ---------------------------------------------------------------------------
// Cola persistente
// ---------------------------------------------------------------------------
pub fn notify_sync(state: &AppState) {
    state.sync.notify.notify_one();
    let runtime = state.sync.runtime.read();
    state.emit(
        "sync://status",
        json!({"processing": runtime.processing, "message": runtime.message, "lastError": runtime.last_error, "updatedAt": runtime.updated_at}),
    );
}

pub fn queue_counts(state: &AppState) -> Value {
    let db = state.db();
    let conn = db.lock();
    let mut counts = serde_json::Map::new();
    for status in ["pending", "running", "done", "failed"] {
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sync_queue WHERE status = ?1",
                rusqlite::params![status],
                |r| r.get(0),
            )
            .unwrap_or(0);
        counts.insert(status.into(), json!(n));
    }
    Value::Object(counts)
}

pub fn enqueue_file(
    state: &AppState,
    category: &str,
    entity_type: &str,
    entity_id: &str,
    local_path: &str,
    remote_path: &str,
) -> AppResult<Option<i64>> {
    let cfg = state.settings().sync;
    if !cfg.enabled || !cfg.include.iter().any(|c| c == category) {
        return Ok(None);
    }
    let path = Path::new(local_path);
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "No se pudo encolar {local_path}: el archivo no existe."
        )));
    }
    let sha = sha256_file(path)?;
    let size = fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
    let now = now_iso();
    let db = state.db();
    let conn = db.lock();
    let existing: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, sha256, status FROM sync_queue WHERE remote_path = ?1 AND status IN ('pending','running','failed') ORDER BY id DESC LIMIT 1",
            rusqlite::params![remote_path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    if let Some((id, old_sha, status)) = existing {
        if old_sha == sha && status == "pending" {
            return Ok(Some(id));
        }
        conn.execute(
            "UPDATE sync_queue SET local_path=?1, sha256=?2, size_bytes=?3, status='pending', attempts=0, last_error=NULL, next_attempt_at=NULL, updated_at=?4 WHERE id=?5",
            rusqlite::params![local_path, sha, size, now, id],
        )?;
        return Ok(Some(id));
    }
    let done: Option<i64> = conn
        .query_row(
            "SELECT id FROM sync_queue WHERE remote_path = ?1 AND sha256 = ?2 AND status = 'done' ORDER BY id DESC LIMIT 1",
            rusqlite::params![remote_path, sha],
            |r| r.get(0),
        )
        .ok();
    if done.is_some() {
        return Ok(None); // ya sincronizado con el mismo contenido
    }
    conn.execute(
        "INSERT INTO sync_queue(entity_type, entity_id, category, action, local_path, remote_path, sha256, size_bytes, status, attempts, created_at, updated_at)
         VALUES (?1,?2,?3,'upload',?4,?5,?6,?7,'pending',0,?8,?8)",
        rusqlite::params![entity_type, entity_id, category, local_path, remote_path, sha, size, now],
    )?;
    Ok(Some(conn.last_insert_rowid()))
}

fn global_remote_path(prefix: &str, id: &str, file_name: &str) -> String {
    format!(
        "par2rvc/{prefix}/{id}/{}",
        safe_file_name(file_name, "archivo")
    )
}

// ---------------------------------------------------------------------------
// Exportaciones y encolado por entidad
// ---------------------------------------------------------------------------
pub fn write_project_export(
    state: &AppState,
    job: &crate::models::TrainingJob,
    model_id: Option<&str>,
    result: Option<&Value>,
) -> AppResult<PathBuf> {
    let storage = state.storage();
    let dir = storage.sync_dir().join("projects");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", job.id));
    let export = json!({
        "kind": "par2rvc.project.training",
        "schemaVersion": 1,
        "app": "Par2 RVC",
        "appVersion": env!("CARGO_PKG_VERSION"),
        "exportedAt": now_iso(),
        "job": {
            "id": job.id,
            "name": job.name,
            "expName": job.exp_name,
            "characterId": job.character_id,
            "datasetId": job.dataset_id,
            "status": job.status,
            "totalEpochs": job.total_epochs,
            "params": job.params,
            "createdAt": job.created_at,
            "finishedAt": job.finished_at,
        },
        "modelId": model_id.or(job.model_id.as_deref()),
        "result": result.cloned().unwrap_or(Value::Null),
    });
    atomic_write_json(&path, &export)?;
    Ok(path)
}

pub fn enqueue_for_model_and_project(
    state: &AppState,
    model_id: &str,
    job_id: &str,
) -> AppResult<usize> {
    let mut queued = 0usize;
    // Leer de SQLite con el candado tomado y soltarlo ANTES de encolar
    // (enqueue_file vuelve a bloquear la base de datos: no debe haber lock reentrante).
    let (model, job) = {
        let db = state.db();
        let conn = db.lock();
        let model = get_model(&conn, model_id)?;
        let job = if job_id.trim().is_empty() {
            None
        } else {
            get_training_job(&conn, job_id)?
        };
        (model, job)
    };
    if let Some(model) = model {
        let file_name = Path::new(&model.file_path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("{model_id}.pth"));
        if enqueue_file(
            state,
            "models",
            "model",
            model_id,
            &model.file_path,
            &global_remote_path("models", model_id, &file_name),
        )?
        .is_some()
        {
            queued += 1;
        }
        if let Some(index) = model
            .index_path
            .as_ref()
            .filter(|p| !p.is_empty() && Path::new(p).is_file())
        {
            let idx_name = Path::new(index)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("{model_id}.index"));
            if enqueue_file(
                state,
                "models",
                "model_index",
                model_id,
                index,
                &global_remote_path("models", model_id, &idx_name),
            )?
            .is_some()
            {
                queued += 1;
            }
        }
    }
    if let Some(job) = job {
        let path = write_project_export(state, &job, Some(model_id), None)?;
        let local = clean_path(&path);
        if enqueue_file(
            state,
            "projects",
            "training_project",
            job_id,
            &local,
            &format!("par2rvc/projects/{job_id}.json"),
        )?
        .is_some()
        {
            queued += 1;
        }
    }
    if queued > 0 {
        notify_sync(state);
    }
    Ok(queued)
}

pub fn enqueue_for_recording(state: &AppState, recording_id: &str) -> AppResult<usize> {
    let rec = {
        let db = state.db();
        let conn = db.lock();
        get_recording(&conn, recording_id)?
    };
    let Some(rec) = rec else {
        return Ok(0);
    };
    if !Path::new(&rec.file_path).is_file() {
        return Ok(0);
    }
    let file_name = Path::new(&rec.file_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio.wav".into());
    let queued = enqueue_file(
        state,
        "audios",
        "recording",
        recording_id,
        &rec.file_path,
        &global_remote_path("audios", recording_id, &file_name),
    )?;
    if queued.is_some() {
        notify_sync(state);
        return Ok(1);
    }
    Ok(0)
}

pub fn write_text_export(state: &AppState, item: &TtsItem) -> AppResult<PathBuf> {
    let storage = state.storage();
    let dir = storage.sync_dir().join("texts");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", item.id));
    let export = json!({
        "kind": "par2rvc.text",
        "schemaVersion": 1,
        "app": "Par2 RVC",
        "appVersion": env!("CARGO_PKG_VERSION"),
        "exportedAt": now_iso(),
        "id": item.id,
        "text": item.text,
        "language": item.language,
        "engine": item.engine,
        "voice": item.voice,
        "rate": item.rate,
        "pitch": item.pitch,
        "characterId": item.character_id,
        "characterName": item.character_name,
        "modelId": item.model_id,
        "status": item.status,
        "duration": item.duration,
        "hasRawAudio": item.raw_audio_path.as_ref().map(|p| Path::new(p).is_file()).unwrap_or(false),
        "hasOutputAudio": item.output_path.as_ref().map(|p| Path::new(p).is_file()).unwrap_or(false),
        "aiGenerated": true,
        "createdAt": item.created_at,
        "updatedAt": item.updated_at,
    });
    atomic_write_json(&path, &export)?;
    Ok(path)
}

pub fn enqueue_for_text(state: &AppState, tts_id: &str) -> AppResult<usize> {
    let item = {
        let db = state.db();
        let conn = db.lock();
        get_tts_item(&conn, tts_id)?
    };
    let Some(item) = item else { return Ok(0) };
    if !["completed", "edited"].contains(&item.status.as_str()) {
        return Ok(0);
    }
    let path = write_text_export(state, &item)?;
    let queued = enqueue_file(
        state,
        "texts",
        "tts_text",
        tts_id,
        &clean_path(&path),
        &format!("par2rvc/texts/{tts_id}.json"),
    )?;
    if queued.is_some() {
        notify_sync(state);
        Ok(1)
    } else {
        Ok(0)
    }
}

pub fn write_config_export(state: &AppState) -> AppResult<PathBuf> {
    let storage = state.storage();
    let dir = storage.sync_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join("config-export.json");
    let s = state.settings();
    // Se excluyen credenciales, tokens, rutas absolutas y nombres de dispositivos.
    let export = json!({
        "kind": "par2rvc.config",
        "schemaVersion": 1,
        "app": "Par2 RVC",
        "appVersion": env!("CARGO_PKG_VERSION"),
        "exportedAt": now_iso(),
        "exportableConfig": {
            "language": s.language,
            "theme": s.theme,
            "engineMode": s.engine_mode,
            "ttsDefaults": {
                "engine": s.tts.engine,
                "voice": s.tts.voice,
                "language": s.tts.language,
                "rate": s.tts.rate,
            },
            "trainingDefaults": {
                "epochs": s.training.epochs,
                "batchSize": s.training.batch_size,
                "sampleRate": s.training.sample_rate,
                "saveEvery": s.training.save_every,
                "keepLatest": s.training.keep_latest,
                "device": s.training.device,
                "segmentSeconds": s.training.segment_seconds,
                "numWorkers": s.training.num_workers,
            },
            "realtimeDefaults": {
                "pitch": s.realtime.pitch,
                "indexRate": s.realtime.index_rate,
                "protect": s.realtime.protect,
                "rmsMixRate": s.realtime.rms_mix_rate,
                "volume": s.realtime.volume,
                "blockMs": s.realtime.block_ms,
                "crossfadeMs": s.realtime.crossfade_ms,
                "extraMs": s.realtime.extra_ms,
            },
            "syncPreferences": {
                "include": s.sync.include,
                "largeFileThresholdMb": s.sync.large_file_threshold_mb,
                "releaseTag": s.sync.release_tag,
            },
        },
        "excluded": ["tokens", "credenciales", "rutas locales", "dispositivos de audio", "datos personales"],
    });
    atomic_write_json(&path, &export)?;
    Ok(path)
}

pub fn enqueue_config(state: &AppState) -> AppResult<usize> {
    let path = write_config_export(state)?;
    let queued = enqueue_file(
        state,
        "config",
        "config_export",
        "config",
        &clean_path(&path),
        "par2rvc/config/export.json",
    )?;
    if queued.is_some() {
        notify_sync(state);
        Ok(1)
    } else {
        Ok(0)
    }
}

pub fn enqueue_all(state: &AppState) -> AppResult<Value> {
    let cfg = state.settings().sync;
    if !cfg.enabled {
        return Err(AppError::Message(
            "La sincronizacion esta desactivada. Activala y guarda la configuracion antes de encolar datos.".into(),
        ));
    }
    validate_sync_config(&cfg).map_err(AppError::Message)?;
    let mut queued = 0usize;
    let (models, recordings, tts_items, jobs) = {
        let db = state.db();
        let conn = db.lock();
        (
            list_models(&conn)?,
            list_recordings(&conn)?,
            list_tts_items(&conn, 5000)?,
            list_training_jobs(&conn, 5000)?,
        )
    };
    for model in &models {
        let file_name = Path::new(&model.file_path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("{}.pth", model.id));
        if cfg.include.iter().any(|c| c == "models") {
            if enqueue_file(
                state,
                "models",
                "model",
                &model.id,
                &model.file_path,
                &global_remote_path("models", &model.id, &file_name),
            )?
            .is_some()
            {
                queued += 1;
            }
            if let Some(index) = model
                .index_path
                .as_ref()
                .filter(|p| !p.is_empty() && Path::new(p).is_file())
            {
                let idx_name = Path::new(index)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| format!("{}.index", model.id));
                if enqueue_file(
                    state,
                    "models",
                    "model_index",
                    &model.id,
                    index,
                    &global_remote_path("models", &model.id, &idx_name),
                )?
                .is_some()
                {
                    queued += 1;
                }
            }
        }
    }
    if cfg.include.iter().any(|c| c == "audios") {
        for rec in &recordings {
            if !Path::new(&rec.file_path).is_file() {
                continue;
            }
            let file_name = Path::new(&rec.file_path)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "audio.wav".into());
            if enqueue_file(
                state,
                "audios",
                "recording",
                &rec.id,
                &rec.file_path,
                &global_remote_path("audios", &rec.id, &file_name),
            )?
            .is_some()
            {
                queued += 1;
            }
        }
    }
    if cfg.include.iter().any(|c| c == "texts") {
        for item in &tts_items {
            if ["completed", "edited"].contains(&item.status.as_str()) {
                let path = write_text_export(state, item)?;
                if enqueue_file(
                    state,
                    "texts",
                    "tts_text",
                    &item.id,
                    &clean_path(&path),
                    &format!("par2rvc/texts/{}.json", item.id),
                )?
                .is_some()
                {
                    queued += 1;
                }
            }
        }
    }
    if cfg.include.iter().any(|c| c == "projects") {
        for job in &jobs {
            let path = write_project_export(state, job, job.model_id.as_deref(), None)?;
            if enqueue_file(
                state,
                "projects",
                "training_project",
                &job.id,
                &clean_path(&path),
                &format!("par2rvc/projects/{}.json", job.id),
            )?
            .is_some()
            {
                queued += 1;
            }
        }
    }
    if cfg.include.iter().any(|c| c == "config") {
        queued += enqueue_config(state)?;
    }
    notify_sync(state);
    Ok(json!({"queued": queued, "counts": queue_counts(state)}))
}

fn due_job(conn: &rusqlite::Connection) -> AppResult<Option<SyncJob>> {
    let now = now_iso();
    let sql = format!(
        "SELECT {SYNC_COLS} FROM sync_queue WHERE status = 'pending' AND (next_attempt_at IS NULL OR next_attempt_at <= ?1) ORDER BY id ASC LIMIT 1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(rusqlite::params![now], sync_job_from_row)?;
    Ok(rows.next().and_then(|r| r.ok()))
}

fn set_runtime_error(state: &AppState, message: &str) {
    state.sync.set_error(message);
    state.emit(
        "sync://status",
        json!({"processing": false, "message": message, "lastError": message, "updatedAt": now_iso()}),
    );
}

async fn client_for(state: &AppState) -> Result<GitHubClient, SyncError> {
    let cfg = state.settings().sync;
    let Some((token, _source)) = resolve_token() else {
        return Err(SyncError::local(
            "No hay credenciales de GitHub. Guarda un token en Configuracion > GitHub o inicia sesion con GitHub CLI / Git Credential Manager.",
        ));
    };
    GitHubClient::from_config(&cfg, token)
}

pub async fn process_pending(state: &Arc<AppState>, manual: bool) -> AppResult<Value> {
    let cfg = state.settings().sync;
    if !cfg.enabled {
        return Err(AppError::Message(
            "La sincronizacion con GitHub esta desactivada. Activala en la pestana GitHub.".into(),
        ));
    }
    if !manual && !cfg.auto_sync {
        return Ok(json!({"processed": 0, "busy": false, "skipped": true}));
    }
    let _guard = match state.sync.process_lock.try_lock() {
        Ok(g) => g,
        Err(_) => {
            return Ok(
                json!({"processed": 0, "busy": true, "message": "Ya hay una sincronizacion en curso."}),
            )
        }
    };
    state
        .sync
        .set_status(true, "Comprobando credenciales y conexion con GitHub...");
    notify_sync(state);
    let client = match client_for(state).await {
        Ok(c) => c,
        Err(e) => {
            state.sync.set_status(false, &e.message);
            set_runtime_error(state, &e.message);
            return Err(AppError::Message(e.message));
        }
    };
    if let Err(e) = client.ensure_branch().await {
        state.sync.set_status(false, &e.message);
        set_runtime_error(state, &e.message);
        return Err(AppError::Message(e.message));
    }

    let mut processed = 0usize;
    let mut failed = 0usize;
    loop {
        let next = {
            let db = state.db();
            let conn = db.lock();
            due_job(&conn)?
        };
        let Some(job) = next else { break };
        {
            let db = state.db();
            let conn = db.lock();
            let now = now_iso();
            conn.execute(
                "UPDATE sync_queue SET status='running', attempts = attempts + 1, updated_at=?1 WHERE id=?2",
                rusqlite::params![now, job.id],
            )?;
        }
        let attempt_no = job.attempts + 1;
        state.sync.set_status(
            true,
            format!(
                "Sincronizando {} ({}/{})...",
                job.remote_path, attempt_no, MAX_ATTEMPTS
            ),
        );
        notify_sync(state);
        let started = Instant::now();
        let outcome = client.process_job(&job).await;
        let duration_ms = started.elapsed().as_millis() as i64;
        let now = now_iso();
        match outcome {
            Ok(detail) => {
                processed += 1;
                {
                    let db = state.db();
                    let conn = db.lock();
                    conn.execute(
                        "UPDATE sync_queue SET status='done', last_error=NULL, next_attempt_at=NULL, updated_at=?1 WHERE id=?2",
                        rusqlite::params![now, job.id],
                    )?;
                    conn.execute(
                        "INSERT INTO sync_history(queue_id, action, status, detail, created_at, duration_ms) VALUES (?1,'upload','success',?2,?3,?4)",
                        rusqlite::params![job.id, detail, now, duration_ms],
                    )?;
                }
                {
                    let mut rt = state.sync.runtime.write();
                    rt.last_success_at = Some(now.clone());
                    rt.last_error = None;
                }
                state.log_activity("sync", "Archivo sincronizado", &detail, "success");
            }
            Err(err) => {
                failed += 1;
                let retry = err.retryable && attempt_no < MAX_ATTEMPTS;
                let next_at = if retry {
                    Some(
                        (Utc::now() + Duration::seconds(backoff_seconds(attempt_no)))
                            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    )
                } else {
                    None
                };
                let status = if retry { "pending" } else { "failed" };
                let detail = if retry {
                    format!(
                        "{} (reintento {} en {} s)",
                        err.message,
                        attempt_no + 1,
                        backoff_seconds(attempt_no)
                    )
                } else {
                    err.message.clone()
                };
                {
                    let db = state.db();
                    let conn = db.lock();
                    conn.execute(
                        "UPDATE sync_queue SET status=?1, last_error=?2, next_attempt_at=?3, updated_at=?4 WHERE id=?5",
                        rusqlite::params![status, detail, next_at, now, job.id],
                    )?;
                    conn.execute(
                        "INSERT INTO sync_history(queue_id, action, status, detail, created_at, duration_ms) VALUES (?1,'upload','failed',?2,?3,?4)",
                        rusqlite::params![job.id, detail, now, duration_ms],
                    )?;
                }
                state.sync.set_error(&detail);
                state.log_activity(
                    "sync",
                    "Error de sincronizacion",
                    &format!("{}: {}", job.remote_path, detail),
                    "error",
                );
                if err.retryable {
                    // Error de red/servidor/sha: detener la cola y reintentar despues.
                    break;
                }
            }
        }
    }
    let counts = queue_counts(state);
    let message = if processed == 0 && failed == 0 {
        "No hay archivos pendientes por sincronizar.".to_string()
    } else {
        format!("Sincronizacion secuencial finalizada: {processed} correctos, {failed} con error.")
    };
    state.sync.set_status(false, &message);
    state.emit(
        "sync://status",
        json!({"processing": false, "message": message, "lastError": state.sync.runtime.read().last_error, "updatedAt": now_iso()}),
    );
    Ok(
        json!({"processed": processed, "failed": failed, "busy": false, "counts": counts, "message": message}),
    )
}

pub async fn auto_sync_worker(state: Arc<AppState>) {
    loop {
        let cfg = state.settings().sync;
        if cfg.enabled && cfg.auto_sync {
            let pending_due = {
                let db = state.db();
                let conn = db.lock();
                due_job(&conn).ok().flatten()
            };
            if pending_due.is_some() {
                if let Err(e) = process_pending(&state, false).await {
                    let rt = state.sync.runtime.read();
                    if rt.last_error.as_deref() != Some(e.to_string().as_str()) {
                        drop(rt);
                        let msg = e.to_string();
                        state
                            .sync
                            .set_status(false, "Sincronizacion automatica en espera");
                        state.sync.set_error(&msg);
                        state.log_activity(
                            "sync",
                            "Sincronizacion automatica detenida",
                            &msg,
                            "warning",
                        );
                    }
                }
            }
        }
        let notified = state.sync.notify.notified();
        let _ = tokio::time::timeout(StdDuration::from_secs(5), notified).await;
    }
}

// ---------------------------------------------------------------------------
// Comandos de estado / configuracion
// ---------------------------------------------------------------------------
pub fn sync_state_payload(state: &AppState) -> AppResult<Value> {
    // queue_counts tambien bloquea SQLite: se calcula fuera del bloque con el candado tomado.
    let (jobs, history, last_failed) = {
        let db = state.db();
        let conn = db.lock();
        let jobs = list_sync_jobs(&conn, 150)?;
        let history: Vec<SyncHistory> = list_sync_history(&conn, 150)?;
        let last_failed: Option<String> = conn
            .query_row(
                "SELECT detail FROM sync_history WHERE status='failed' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok();
        (jobs, history, last_failed)
    };
    let counts = queue_counts(state);
    let (has_token, token_source) = token_status();
    let runtime = state.sync.runtime.read();
    let activity = {
        let db = state.db();
        let conn = db.lock();
        list_activity(&conn, 30, Some("sync"), None)?
    };
    Ok(json!({
        "config": state.settings().sync,
        "hasToken": has_token,
        "tokenSource": token_source,
        "counts": counts,
        "jobs": jobs,
        "history": history,
        "activity": activity,
        "runtime": {
            "processing": runtime.processing,
            "message": runtime.message,
            "lastError": runtime.last_error.clone().or(last_failed),
            "lastSuccessAt": runtime.last_success_at,
            "connection": runtime.connection.clone(),
            "updatedAt": runtime.updated_at,
        }
    }))
}

pub async fn test_connection(state: &AppState) -> Value {
    let result = match client_for(state).await {
        Ok(client) => client.test_connection().await,
        Err(e) => json!({"ok": false, "message": e.message}),
    };
    {
        let mut rt = state.sync.runtime.write();
        rt.connection = Some(result.clone());
        rt.updated_at = Some(now_iso());
        if result.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            rt.last_error = None;
        }
    }
    state.emit(
        "sync://status",
        json!({"connection": result, "updatedAt": now_iso()}),
    );
    result
}

pub fn enqueue_models_of_character_for_test() -> usize {
    let _ = header::ACCEPT;
    0
}

// ---------------------------------------------------------------------------
// Pruebas unitarias
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_blob_sha_matches_git() {
        assert_eq!(
            git_blob_sha1(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        assert_eq!(
            git_blob_sha1(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
    }

    #[test]
    fn backoff_is_progressive_and_capped() {
        assert_eq!(backoff_seconds(1), 5);
        assert_eq!(backoff_seconds(2), 10);
        assert_eq!(backoff_seconds(3), 20);
        assert_eq!(backoff_seconds(6), 160);
        assert_eq!(backoff_seconds(20), 3600);
        assert!(backoff_seconds(4) > backoff_seconds(3));
    }

    #[test]
    fn sync_config_validation_rejects_bad_values() {
        let mut cfg = SyncConfig::default();
        assert!(validate_sync_config(&cfg).is_ok());
        cfg.owner = "mal owner".into();
        assert!(validate_sync_config(&cfg).is_err());
        let mut cfg = SyncConfig::default();
        cfg.include = vec!["models".into(), "otra".into()];
        assert!(validate_sync_config(&cfg).is_err());
        let mut cfg = SyncConfig::default();
        cfg.large_file_threshold_mb = 0;
        assert!(validate_sync_config(&cfg).is_err());
    }

    #[test]
    fn error_classification_marks_retryable_statuses() {
        let e = SyncError::from_status(
            StatusCode::from_u16(503).unwrap(),
            &json!({"message": "unavailable"}),
        );
        assert!(e.retryable);
        let e = SyncError::from_status(
            StatusCode::from_u16(401).unwrap(),
            &json!({"message": "Bad credentials"}),
        );
        assert!(!e.retryable);
        let e = SyncError::from_status(
            StatusCode::from_u16(403).unwrap(),
            &json!({"message": "API rate limit exceeded"}),
        );
        assert!(e.retryable);
        let e = SyncError::from_status(
            StatusCode::from_u16(422).unwrap(),
            &json!({"message": "Validation failed"}),
        );
        assert!(!e.retryable);
    }

    #[test]
    fn remote_paths_are_sanitized_and_encoded() {
        assert_eq!(
            safe_file_name("mi:modelo?.pth", "archivo"),
            "mi_modelo_.pth"
        );
        assert_eq!(
            encode_path("par2rvc/models/a b/c.pth"),
            "par2rvc/models/a%20b/c.pth"
        );
        assert_eq!(
            global_remote_path("models", "abc", "voz 1.pth"),
            "par2rvc/models/abc/voz 1.pth"
        );
    }
}
