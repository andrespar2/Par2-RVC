use serde::{Serialize, Serializer};

/// Error de aplicacion serializable para los comandos de Tauri.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Message(String),
    #[error("Error de archivo: {0}")]
    Io(#[from] std::io::Error),
    #[error("Error de base de datos: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Error de JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Error de red: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Error de audio WAV: {0}")]
    Audio(#[from] hound::Error),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl From<String> for AppError {
    fn from(value: String) -> Self {
        AppError::Message(value)
    }
}

impl From<&str> for AppError {
    fn from(value: &str) -> Self {
        AppError::Message(value.to_string())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(value: anyhow::Error) -> Self {
        AppError::Message(format!("{value:#}"))
    }
}

pub type AppResult<T> = Result<T, AppError>;

pub fn msg<T>(text: impl Into<String>) -> AppResult<T> {
    Err(AppError::Message(text.into()))
}
