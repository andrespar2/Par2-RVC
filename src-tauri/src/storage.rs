use crate::error::{AppError, AppResult};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Bootstrap {
    pub storage_root: String,
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Devuelve una ruta legible sin el prefijo extendido de Windows (`\\?\`).
pub fn clean_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

pub fn canonical_or_absolute(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(p) => PathBuf::from(clean_path(&p)),
        Err(_) => {
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(path)
            }
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Par2RVC")
}

pub fn bootstrap_path() -> PathBuf {
    config_dir().join("bootstrap.json")
}

pub fn default_storage_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Par2RVC")
        .join("data")
}

pub fn normalize_storage_root(path: &str) -> AppResult<PathBuf> {
    let trimmed = path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err(AppError::Message(
            "La carpeta de almacenamiento no puede estar vacia.".into(),
        ));
    }
    let p = PathBuf::from(trimmed);
    Ok(canonical_or_absolute(&p))
}

pub fn read_bootstrap() -> Option<String> {
    let path = bootstrap_path();
    let text = fs::read_to_string(&path).ok()?;
    let b: Bootstrap = serde_json::from_str(&text).ok()?;
    if b.storage_root.trim().is_empty() {
        None
    } else {
        Some(b.storage_root)
    }
}

pub fn write_bootstrap(storage_root: &str) -> AppResult<()> {
    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    let b = Bootstrap {
        storage_root: storage_root.to_string(),
    };
    atomic_write(
        &bootstrap_path(),
        serde_json::to_string_pretty(&b)?.as_bytes(),
    )
}

fn replace_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.exists() {
        // En Windows std::fs::rename reemplaza el destino cuando se usa MoveFileEx;
        // si falla por bloqueo, eliminamos y reintentamos una vez.
        match fs::rename(tmp, dest) {
            Ok(_) => return Ok(()),
            Err(_) => {
                let _ = fs::remove_file(dest);
                return fs::rename(tmp, dest);
            }
        }
    }
    fs::rename(tmp, dest)
}

/// Escritura atomica: archivo temporal en el mismo directorio + flush + rename.
pub fn atomic_write(dest: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| AppError::Message("Ruta de destino sin carpeta padre.".into()))?;
    fs::create_dir_all(parent)?;
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "archivo".into());
    let tmp = parent.join(format!(
        ".{file_name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all().ok();
    }
    let result = replace_file(&tmp, dest);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok(())
}

pub fn atomic_write_json<T: Serialize>(dest: &Path, value: &T) -> AppResult<()> {
    atomic_write(dest, serde_json::to_string_pretty(value)?.as_bytes())
}

pub fn copy_atomic(src: &Path, dest: &Path) -> AppResult<u64> {
    let parent = dest
        .parent()
        .ok_or_else(|| AppError::Message("Ruta de destino sin carpeta padre.".into()))?;
    fs::create_dir_all(parent)?;
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "archivo".into());
    let tmp = parent.join(format!(
        ".{file_name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let mut reader = File::open(src)?;
    let mut writer = File::create(&tmp)?;
    let mut buf = vec![0u8; 1024 * 256];
    let mut total: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        total += n as u64;
    }
    writer.sync_all().ok();
    drop(writer);
    if let Err(e) = replace_file(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(total)
}

pub fn sha256_file(path: &Path) -> AppResult<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 256];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Nombre de archivo seguro para Windows (sin caracteres reservados).
pub fn safe_file_name(input: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if "<>:\"/\\|?*".contains(ch) || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let out = out.trim().trim_end_matches('.').trim().to_string();
    let mut out = if out.is_empty() {
        fallback.to_string()
    } else {
        out
    };
    if out.len() > 120 {
        out.truncate(120);
    }
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved.iter().any(|r| r.eq_ignore_ascii_case(&out)) {
        out.push('_');
    }
    out
}

pub fn slugify(input: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.chars() {
        let c = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('_');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}_{i}.{ext}"));
        i += 1;
    }
    candidate
}

#[derive(Clone, Debug)]
pub struct Storage {
    pub root: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_file_name_removes_reserved_characters() {
        assert_eq!(
            safe_file_name("mi:modelo?.pth", "archivo"),
            "mi_modelo_.pth"
        );
        assert_eq!(safe_file_name("   ", "respaldo"), "respaldo");
        assert_eq!(safe_file_name("CON", "x"), "CON_");
        assert_eq!(safe_file_name("voz... ", "x"), "voz");
    }

    #[test]
    fn slugify_handles_spanish_accents() {
        assert_eq!(slugify("Voz de Lucía Núñez", "voz"), "voz_de_lucia_nunez");
        assert_eq!(slugify("!!!", "voz"), "voz");
        assert_eq!(slugify("  Hola   Mundo  ", "x"), "hola_mundo");
    }

    #[test]
    fn atomic_write_and_sha256_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("par2rvc-test-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("datos.bin");
        atomic_write(&file, b"hola par2 rvc").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hola par2 rvc");
        // Sobrescritura atomica
        atomic_write(&file, b"nuevo contenido").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "nuevo contenido");
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_file(&file).unwrap(),
            sha256_bytes(b"nuevo contenido")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_path_strips_windows_extended_prefix() {
        assert_eq!(
            clean_path(Path::new(r"\\?\C:\carpeta\archivo.txt")),
            r"C:\carpeta\archivo.txt"
        );
        assert_eq!(
            clean_path(Path::new(r"C:\carpeta\archivo.txt")),
            r"C:\carpeta\archivo.txt"
        );
    }
}

impl Storage {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn ensure(&self) -> AppResult<()> {
        for dir in [
            self.root.clone(),
            self.models_dir(),
            self.recordings_dir(),
            self.outputs_dir(),
            self.tts_dir(),
            self.datasets_dir(),
            self.training_dir(),
            self.backups_dir(),
            self.logs_dir(),
            self.tmp_dir(),
            self.avatars_dir(),
            self.sync_dir(),
            self.exports_dir(),
        ] {
            fs::create_dir_all(&dir)?;
        }
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("par2rvc.db")
    }
    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }
    pub fn recordings_dir(&self) -> PathBuf {
        self.root.join("recordings")
    }
    pub fn outputs_dir(&self) -> PathBuf {
        self.root.join("outputs")
    }
    pub fn tts_dir(&self) -> PathBuf {
        self.root.join("tts")
    }
    pub fn datasets_dir(&self) -> PathBuf {
        self.root.join("datasets")
    }
    pub fn training_dir(&self) -> PathBuf {
        self.root.join("training")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }
    pub fn avatars_dir(&self) -> PathBuf {
        self.root.join("avatars")
    }
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }
    pub fn sync_dir(&self) -> PathBuf {
        self.root.join("sync")
    }
}
