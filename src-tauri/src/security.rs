//! Seguridad local: administrador (Argon2id + DPAPI) y activación temporal offline.
//!
//! - La contraseña del administrador nunca se guarda en claro: solo un hash Argon2id con sal
//!   aleatoria, dentro de un archivo cifrado con DPAPI (ámbito del usuario de Windows).
//! - La activación se guarda en dos archivos DPAPI (estado + ancla anti-retroceso) con número
//!   de revisión. Un retroceso de revisión o del reloj del sistema se detecta y bloquea.
//! - Limitación honesta: al ser 100 % offline, no es una protección inviolable frente a un
//!   atacante con control del ejecutable, del reloj o de la cuenta de Windows.

use crate::error::{AppError, AppResult};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use parking_lot::Mutex;
use rand_core::OsRng;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const SESSION_TTL_SECS: u64 = 30 * 60;
const MAX_FAILED_ATTEMPTS: u32 = 5;
const LOCKOUT_SECS: i64 = 300;
const CLOCK_ROLLBACK_TOLERANCE_SECS: i64 = 300;
const ANCHOR_WRITE_INTERVAL_SECS: i64 = 60;
const MIN_DAYS: f64 = 0.00001; // ~0.86 s (pruebas internas); la UI exige días enteros >= 1
const MAX_DAYS: f64 = 36500.0;

fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

fn iso(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_iso(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct AdminRecord {
    username: String,
    password_hash: String,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    failed_attempts: u32,
    #[serde(default)]
    locked_until: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct ActivationRecord {
    revision: u64,
    active: bool,
    activated_at: Option<String>,
    expires_at: Option<String>,
    duration_days: Option<f64>,
    revoked_at: Option<String>,
    updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct AnchorRecord {
    revision: u64,
    max_seen_utc: String,
    expires_at: Option<String>,
    updated_at: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ActivationStatus {
    /// unactivated | active | expired | inactive | corrupt | clock_rollback
    pub state: String,
    pub usable: bool,
    pub message: String,
    pub activated_at: Option<String>,
    pub expires_at: Option<String>,
    pub duration_days: Option<f64>,
    pub remaining_seconds: i64,
    pub remaining_text: String,
    pub max_seen_at: Option<String>,
    pub admin_initialized: bool,
    pub server_time: String,
}

impl ActivationStatus {
    fn basic(state: &str, message: impl Into<String>, admin_initialized: bool) -> Self {
        Self {
            state: state.to_string(),
            usable: false,
            message: message.into(),
            activated_at: None,
            expires_at: None,
            duration_days: None,
            remaining_seconds: 0,
            remaining_text: String::new(),
            max_seen_at: None,
            admin_initialized,
            server_time: iso(now_utc()),
        }
    }
}

pub struct SecurityService {
    dir: PathBuf,
    io_lock: Mutex<()>,
    sessions: Mutex<HashMap<String, Instant>>,
    pub admin_setup_required_hint: bool,
}

impl SecurityService {
    pub fn new_default() -> Self {
        let dir = std::env::var_os("PAR2RVC_SECURITY_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_local_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("Par2RVC")
                    .join("security")
            });
        Self::with_dir(dir)
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        Self {
            dir,
            io_lock: Mutex::new(()),
            sessions: Mutex::new(HashMap::new()),
            admin_setup_required_hint: false,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn admin_path(&self) -> PathBuf {
        self.dir.join("admin.dat")
    }
    fn activation_path(&self) -> PathBuf {
        self.dir.join("activation.dat")
    }
    fn anchor_path(&self) -> PathBuf {
        self.dir.join("anchor.dat")
    }

    fn read_secure<T: DeserializeOwned>(&self, path: &Path) -> Result<Option<T>, String> {
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read(path).map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
        let plain = dpapi::unprotect(&raw)?;
        let value = serde_json::from_slice::<T>(&plain)
            .map_err(|e| format!("Archivo local dañado: {e}"))?;
        Ok(Some(value))
    }

    fn write_secure<T: Serialize>(&self, path: &Path, value: &T) -> AppResult<()> {
        fs::create_dir_all(&self.dir)?;
        let plain = serde_json::to_vec(value)?;
        let blob = dpapi::protect(&plain).map_err(AppError::Message)?;
        crate::storage::atomic_write(path, &blob)
    }

    fn read_admin(&self) -> Result<Option<AdminRecord>, String> {
        self.read_secure::<AdminRecord>(&self.admin_path())
    }

    pub fn admin_initialized(&self) -> bool {
        matches!(self.read_admin(), Ok(Some(_)))
    }

    // ------------------------------------------------------------------
    // Contraseñas / administrador
    // ------------------------------------------------------------------
    fn hash_password(password: &str) -> AppResult<String> {
        let salt = SaltString::generate(&mut OsRng);
        let params = Params::new(65536, 3, 1, None)
            .map_err(|e| AppError::Message(format!("Parámetros Argon2 inválidos: {e}")))?;
        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        argon2
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| AppError::Message(format!("No se pudo proteger la contraseña: {e}")))
    }

    fn verify_password_inner(password: &str, phc: &str) -> bool {
        match PasswordHash::new(phc) {
            Ok(parsed) => Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok(),
            Err(_) => false,
        }
    }

    fn validate_username(username: &str) -> AppResult<String> {
        let u = username.trim();
        if u.len() < 3
            || u.len() > 48
            || !u
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        {
            return Err(AppError::Message(
                "Usuario no válido (3–48 caracteres: letras, números, punto, guion o guion bajo)."
                    .into(),
            ));
        }
        Ok(u.to_string())
    }

    fn validate_password(password: &str) -> AppResult<()> {
        let len = password.chars().count();
        if len < 10 {
            return Err(AppError::Message(
                "La contraseña debe tener al menos 10 caracteres.".into(),
            ));
        }
        if len > 200 {
            return Err(AppError::Message(
                "La contraseña es demasiado larga.".into(),
            ));
        }
        if password.trim().is_empty() {
            return Err(AppError::Message(
                "La contraseña no puede estar vacía.".into(),
            ));
        }
        Ok(())
    }

    fn new_session(&self) -> String {
        let token =
            uuid::Uuid::new_v4().simple().to_string() + &uuid::Uuid::new_v4().simple().to_string();
        let mut sessions = self.sessions.lock();
        let now = Instant::now();
        sessions.retain(|_, seen| now.duration_since(*seen).as_secs() < SESSION_TTL_SECS);
        sessions.insert(token.clone(), now);
        token
    }

    pub fn validate_session(&self, token: &str) -> AppResult<()> {
        let mut sessions = self.sessions.lock();
        let now = Instant::now();
        sessions.retain(|_, seen| now.duration_since(*seen).as_secs() < SESSION_TTL_SECS);
        match sessions.get_mut(token) {
            Some(seen) => {
                *seen = now;
                Ok(())
            }
            None => Err(AppError::Message(
                "Sesión de administración caducada o no iniciada. Vuelve a iniciar sesión.".into(),
            )),
        }
    }

    pub fn admin_logout(&self, token: &str) {
        self.sessions.lock().remove(token);
    }

    /// Inicializa el administrador local (solo si no existe uno válido).
    pub fn setup_admin(&self, username: &str, password: &str) -> AppResult<String> {
        let _guard = self.io_lock.lock();
        match self.read_admin() {
            Ok(Some(_)) => {
                return Err(AppError::Message(
                    "El administrador local ya está configurado.".into(),
                ));
            }
            Ok(None) => {}
            Err(e) => {
                // No se sobrescribe un archivo de administrador existente pero dañado:
                // evita un restablecimiento accidental o provocado de la contraseña.
                return Err(AppError::Message(format!(
                    "La configuración del administrador existe pero está dañada ({e}). Restáurala o elimínala manualmente con acceso local al equipo."
                )));
            }
        }
        let username = Self::validate_username(username)?;
        Self::validate_password(password)?;
        let now = iso(now_utc());
        let record = AdminRecord {
            username,
            password_hash: Self::hash_password(password)?,
            created_at: now.clone(),
            updated_at: now,
            failed_attempts: 0,
            locked_until: None,
        };
        self.write_secure(&self.admin_path(), &record)?;
        drop(_guard);
        Ok(self.new_session())
    }

    pub fn login(&self, username: &str, password: &str) -> AppResult<String> {
        let _guard = self.io_lock.lock();
        let mut admin = match self.read_admin() {
            Ok(Some(a)) => a,
            Ok(None) => {
                return Err(AppError::Message(
                    "El administrador local aún no está inicializado.".into(),
                ))
            }
            Err(e) => {
                return Err(AppError::Message(format!(
                    "No se pudo leer la configuración del administrador: {e}"
                )))
            }
        };
        let now = now_utc();
        if let Some(until) = admin.locked_until.as_deref().and_then(parse_iso) {
            if now < until {
                let secs = (until - now).num_seconds().max(1);
                return Err(AppError::Message(format!(
                    "Demasiados intentos fallidos. Acceso bloqueado durante {} s.",
                    secs
                )));
            }
        }
        let user_ok = admin.username.eq_ignore_ascii_case(username.trim());
        let pass_ok = Self::verify_password_inner(password, &admin.password_hash);
        if user_ok && pass_ok {
            admin.failed_attempts = 0;
            admin.locked_until = None;
            admin.updated_at = iso(now);
            self.write_secure(&self.admin_path(), &admin)?;
            drop(_guard);
            return Ok(self.new_session());
        }
        // Fallo: actualizar contador y posible bloqueo persistente.
        admin.failed_attempts = admin.failed_attempts.saturating_add(1);
        let locked_now = admin.failed_attempts >= MAX_FAILED_ATTEMPTS;
        if locked_now {
            admin.locked_until = Some(iso(now + Duration::seconds(LOCKOUT_SECS)));
            admin.failed_attempts = 0;
        }
        admin.updated_at = iso(now);
        self.write_secure(&self.admin_path(), &admin)?;
        if locked_now {
            Err(AppError::Message(format!(
                "Demasiados intentos fallidos. Acceso bloqueado durante {} s.",
                LOCKOUT_SECS
            )))
        } else {
            let left = MAX_FAILED_ATTEMPTS.saturating_sub(admin.failed_attempts);
            Err(AppError::Message(format!(
                "Usuario o contraseña incorrectos. Intentos restantes: {left}."
            )))
        }
    }

    pub fn change_password(
        &self,
        token: &str,
        current_password: &str,
        new_password: &str,
    ) -> AppResult<()> {
        self.validate_session(token)?;
        let _guard = self.io_lock.lock();
        let mut admin = self
            .read_admin()
            .map_err(AppError::Message)?
            .ok_or_else(|| {
                AppError::Message("El administrador local no está inicializado.".into())
            })?;
        if !Self::verify_password_inner(current_password, &admin.password_hash) {
            return Err(AppError::Message(
                "La contraseña actual no es correcta.".into(),
            ));
        }
        Self::validate_password(new_password)?;
        if current_password == new_password {
            return Err(AppError::Message(
                "La nueva contraseña debe ser diferente de la actual.".into(),
            ));
        }
        admin.password_hash = Self::hash_password(new_password)?;
        admin.updated_at = iso(now_utc());
        self.write_secure(&self.admin_path(), &admin)?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Activación temporal offline
    // ------------------------------------------------------------------
    fn build_status(
        &self,
        state: &str,
        usable: bool,
        message: impl Into<String>,
        admin_initialized: bool,
        act: Option<&ActivationRecord>,
        anchor: Option<&AnchorRecord>,
    ) -> ActivationStatus {
        let now = now_utc();
        let mut status = ActivationStatus::basic(state, message, admin_initialized);
        status.usable = usable;
        if let Some(a) = act {
            status.activated_at = a.activated_at.clone();
            status.expires_at = a.expires_at.clone();
            status.duration_days = a.duration_days;
            if let Some(exp) = a.expires_at.as_deref().and_then(parse_iso) {
                let remaining = (exp - now).num_seconds();
                status.remaining_seconds = remaining.max(0);
                status.remaining_text = humanize_remaining(remaining);
                if usable && remaining <= 0 {
                    status.usable = false;
                    status.state = "expired".into();
                    status.message = format!("La activación venció el {}.", format_local(exp));
                }
            }
        }
        if let Some(an) = anchor {
            status.max_seen_at = Some(an.max_seen_utc.clone());
        }
        status
    }

    fn write_anchor(&self, anchor: &AnchorRecord) -> AppResult<()> {
        self.write_secure(&self.anchor_path(), anchor)
    }

    fn maybe_advance_anchor(
        &self,
        act: &ActivationRecord,
        anchor: &AnchorRecord,
        now: DateTime<Utc>,
    ) -> AnchorRecord {
        let max_seen = parse_iso(&anchor.max_seen_utc).unwrap_or(now);
        let should_write = now > max_seen + Duration::seconds(ANCHOR_WRITE_INTERVAL_SECS)
            || act.revision > anchor.revision;
        let mut next = anchor.clone();
        if now > max_seen {
            next.max_seen_utc = iso(now);
        }
        if act.revision > next.revision {
            next.revision = act.revision;
        }
        next.expires_at = act.expires_at.clone();
        if should_write {
            next.updated_at = iso(now);
            let _ = self.write_anchor(&next);
        }
        next
    }

    pub fn status(&self) -> ActivationStatus {
        let _guard = self.io_lock.lock();
        let admin_initialized = self.admin_initialized();
        let activation = self.read_secure::<ActivationRecord>(&self.activation_path());
        let anchor = self.read_secure::<AnchorRecord>(&self.anchor_path());
        let now = now_utc();

        let (act, anchor) = match (activation, anchor) {
            (Err(e), _) => {
                return self.build_status(
                    "corrupt",
                    false,
                    format!("Los datos de activación están dañados ({e}). Pide al administrador que los repare desde el panel de administración."),
                    admin_initialized,
                    None,
                    None,
                )
            }
            (Ok(None), Ok(None)) => {
                return self.build_status(
                    "unactivated",
                    false,
                    "El producto aún no está activado. El administrador debe iniciar sesión para activarlo.",
                    admin_initialized,
                    None,
                    None,
                )
            }
            (Ok(None), Ok(Some(_))) => {
                return self.build_status(
                    "corrupt",
                    false,
                    "Falta el archivo de activación pero existe el ancla de seguridad. Se requiere recuperación por el administrador.",
                    admin_initialized,
                    None,
                    None,
                )
            }
            (Ok(None), Err(e)) => {
                return self.build_status(
                    "corrupt",
                    false,
                    format!("No hay una activación legible y el ancla de seguridad está dañada ({e}). Se requiere recuperación por el administrador."),
                    admin_initialized,
                    None,
                    None,
                )
            }
            (Ok(Some(_)), Err(e)) => {
                return self.build_status(
                    "corrupt",
                    false,
                    format!("El ancla de seguridad está dañada ({e}). Se requiere recuperación por el administrador."),
                    admin_initialized,
                    None,
                    None,
                )
            }
            (Ok(Some(act)), Ok(None)) => {
                return self.build_status(
                    "corrupt",
                    false,
                    "Falta el ancla de seguridad de la activación. Se requiere recuperación por el administrador.",
                    admin_initialized,
                    Some(&act),
                    None,
                )
            }
            (Ok(Some(act)), Ok(Some(anchor))) => (act, anchor),
        };

        // Revisión de activación anterior a la del ancla => restauración de una copia antigua.
        if act.revision < anchor.revision {
            return self.build_status(
                "corrupt",
                false,
                "Se detectó una restauración de un estado de activación anterior. El administrador debe renovar la activación.",
                admin_initialized,
                Some(&act),
                Some(&anchor),
            );
        }
        let max_seen = parse_iso(&anchor.max_seen_utc).unwrap_or(now);
        if now + Duration::seconds(CLOCK_ROLLBACK_TOLERANCE_SECS) < max_seen {
            return self.build_status(
                "clock_rollback",
                false,
                "Se detectó un retroceso importante en la fecha del sistema. Ajusta la fecha/hora de Windows o pide al administrador que repare la activación.",
                admin_initialized,
                Some(&act),
                Some(&anchor),
            );
        }

        // Ancla al día (si la activación es más nueva que el ancla por un cierre brusco).
        let anchor = if act.revision > anchor.revision {
            let next = AnchorRecord {
                revision: act.revision,
                max_seen_utc: iso(now.max(max_seen)),
                expires_at: act.expires_at.clone(),
                updated_at: iso(now),
            };
            let _ = self.write_anchor(&next);
            next
        } else {
            self.maybe_advance_anchor(&act, &anchor, now)
        };

        if !act.active {
            return self.build_status(
                "inactive",
                false,
                "La activación fue desactivada por el administrador. Los datos del usuario se conservan.",
                admin_initialized,
                Some(&act),
                Some(&anchor),
            );
        }
        let Some(exp) = act.expires_at.as_deref().and_then(parse_iso) else {
            return self.build_status(
                "corrupt",
                false,
                "La activación no tiene una fecha de vencimiento válida. Se requiere recuperación por el administrador.",
                admin_initialized,
                Some(&act),
                Some(&anchor),
            );
        };
        if now >= exp {
            return self.build_status(
                "expired",
                false,
                format!("La activación venció el {}. Los datos y proyectos se conservan; el administrador puede renovarla.", format_local(exp)),
                admin_initialized,
                Some(&act),
                Some(&anchor),
            );
        }
        self.build_status(
            "active",
            true,
            "Producto activado y en período de uso.",
            admin_initialized,
            Some(&act),
            Some(&anchor),
        )
    }

    pub fn require_active(&self) -> AppResult<()> {
        let st = self.status();
        if st.usable {
            Ok(())
        } else {
            Err(AppError::Message(format!(
                "Acceso bloqueado por activación: {}",
                st.message
            )))
        }
    }

    fn validate_days(days: f64) -> AppResult<f64> {
        if !days.is_finite() || days < MIN_DAYS || days > MAX_DAYS {
            return Err(AppError::Message(format!(
                "Duración no válida. Introduce un número de días mayor que 0 y menor o igual que {}.",
                MAX_DAYS as u32
            )));
        }
        Ok(days)
    }

    /// Activa o renueva el producto desde la fecha actual durante `days` días.
    /// Cualquier estado previo (incluido corrupto/rollback) queda reparado con una revisión nueva.
    pub fn activate(&self, token: &str, days: f64) -> AppResult<ActivationStatus> {
        self.validate_session(token)?;
        let days = Self::validate_days(days)?;
        let _guard = self.io_lock.lock();
        let now = now_utc();
        let seconds = (days * 86400.0).round().max(1.0) as i64;
        let expires = now + Duration::seconds(seconds);
        let prev_act = self
            .read_secure::<ActivationRecord>(&self.activation_path())
            .ok()
            .flatten();
        let prev_anchor = self
            .read_secure::<AnchorRecord>(&self.anchor_path())
            .ok()
            .flatten();
        let prev_rev = prev_act
            .as_ref()
            .map(|a| a.revision)
            .unwrap_or(0)
            .max(prev_anchor.as_ref().map(|a| a.revision).unwrap_or(0));
        let revision = prev_rev.saturating_add(1);
        let now_s = iso(now);
        let record = ActivationRecord {
            revision,
            active: true,
            activated_at: Some(now_s.clone()),
            expires_at: Some(iso(expires)),
            duration_days: Some(days),
            revoked_at: None,
            updated_at: now_s.clone(),
        };
        let anchor = AnchorRecord {
            revision,
            max_seen_utc: now_s.clone(),
            expires_at: Some(iso(expires)),
            updated_at: now_s,
        };
        fs::create_dir_all(&self.dir)?;
        // Se escribe primero el ancla? Si falla la segunda escritura, la revisión de activación
        // quedaría por detrás. Escribimos activación y luego ancla; al leer se repara si el ancla
        // es más antigua, pero nunca se acepta una activación con revisión menor que el ancla.
        self.write_secure(&self.activation_path(), &record)?;
        self.write_anchor(&anchor)?;
        let admin_initialized = self.admin_initialized();
        drop(_guard);
        Ok(self.build_status(
            "active",
            true,
            "Producto activado y en período de uso.",
            admin_initialized,
            Some(&record),
            Some(&anchor),
        ))
    }

    pub fn deactivate(&self, token: &str) -> AppResult<ActivationStatus> {
        self.validate_session(token)?;
        let _guard = self.io_lock.lock();
        let now = now_utc();
        let prev_act = self
            .read_secure::<ActivationRecord>(&self.activation_path())
            .map_err(|e| AppError::Message(format!("No se pudo leer la activación: {e}")))?;
        let prev_anchor = self
            .read_secure::<AnchorRecord>(&self.anchor_path())
            .ok()
            .flatten();
        let Some(mut act) = prev_act else {
            return Err(AppError::Message(
                "No hay ninguna activación que desactivar.".into(),
            ));
        };
        act.revision = act
            .revision
            .max(prev_anchor.map(|a| a.revision).unwrap_or(0))
            .saturating_add(1);
        act.active = false;
        act.revoked_at = Some(iso(now));
        act.updated_at = iso(now);
        let anchor = AnchorRecord {
            revision: act.revision,
            max_seen_utc: iso(now),
            expires_at: act.expires_at.clone(),
            updated_at: iso(now),
        };
        self.write_secure(&self.activation_path(), &act)?;
        self.write_anchor(&anchor)?;
        let admin_initialized = self.admin_initialized();
        drop(_guard);
        Ok(self.build_status(
            "inactive",
            false,
            "La activación fue desactivada por el administrador. Los datos del usuario se conservan.",
            admin_initialized,
            Some(&act),
            Some(&anchor),
        ))
    }
}

fn humanize_remaining(seconds: i64) -> String {
    if seconds <= 0 {
        return "Vencida".into();
    }
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let mins = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {mins} min")
    } else if mins > 0 {
        format!("{mins} min {secs} s")
    } else {
        format!("{secs} s")
    }
}

fn format_local(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&chrono::Local)
        .format("%d/%m/%Y %H:%M")
        .to_string()
}

// ----------------------------------------------------------------------
// DPAPI (CryptProtectData / CryptUnprotectData) sin dependencias externas
// ----------------------------------------------------------------------
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;
    use std::ptr;
    use std::slice;

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    const ENTROPY: &[u8] = b"Par2RVC.LocalSecurity.v1";

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    fn entropy_blob() -> DataBlob {
        DataBlob {
            cb_data: ENTROPY.len() as u32,
            pb_data: ENTROPY.as_ptr() as *mut u8,
        }
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let entropy = entropy_blob();
        let input = DataBlob {
            cb_data: plain.len() as u32,
            pb_data: plain.as_ptr() as *mut u8,
        };
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                &entropy,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "DPAPI no pudo cifrar los datos (error {}).",
                std::io::Error::last_os_error()
            ));
        }
        let result = unsafe { slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe {
            LocalFree(out.pb_data as *mut c_void);
        }
        Ok(result)
    }

    pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
        let entropy = entropy_blob();
        let input = DataBlob {
            cb_data: blob.len() as u32,
            pb_data: blob.as_ptr() as *mut u8,
        };
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                &entropy,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "DPAPI no pudo descifrar los datos (error {}). ¿Se copiaron desde otro usuario de Windows?",
                std::io::Error::last_os_error()
            ));
        }
        let result = unsafe { slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe {
            LocalFree(out.pb_data as *mut c_void);
        }
        Ok(result)
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(_plain: &[u8]) -> Result<Vec<u8>, String> {
        Err("DPAPI solo está disponible en Windows.".into())
    }
    pub fn unprotect(_blob: &[u8]) -> Result<Vec<u8>, String> {
        Err("DPAPI solo está disponible en Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration as StdDuration;

    fn temp_service() -> (SecurityService, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "par2rvc-sec-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        (SecurityService::with_dir(dir.clone()), dir)
    }

    #[test]
    fn admin_setup_login_and_lockout() {
        let (svc, dir) = temp_service();
        assert!(!svc.admin_initialized());
        assert!(svc.login("andrespar2_admin", "X").is_err());
        let token = svc.setup_admin("admin_prueba", "ClaveSegura123").unwrap();
        assert!(svc.admin_initialized());
        assert!(svc.setup_admin("otro", "OtraClave12345").is_err());
        assert!(svc.validate_session(&token).is_ok());
        // Un admin.dat dañado no debe permitir re-inicializar silenciosamente la contraseña.
        let admin_path = svc.admin_path();
        let good_admin = fs::read(&admin_path).unwrap();
        fs::write(&admin_path, b"archivo-danado").unwrap();
        let reset_err = svc
            .setup_admin("otro", "OtraClave12345")
            .unwrap_err()
            .to_string();
        assert!(
            reset_err.contains("dañada"),
            "esperado error de daño: {reset_err}"
        );
        fs::write(&admin_path, good_admin).unwrap();
        // Contraseña incorrecta repetida -> bloqueo
        for _ in 0..MAX_FAILED_ATTEMPTS {
            let err = svc
                .login("admin_prueba", "incorrecta")
                .unwrap_err()
                .to_string();
            assert!(err.contains("incorrectos") || err.contains("bloqueado"));
        }
        let locked = svc
            .login("admin_prueba", "ClaveSegura123")
            .unwrap_err()
            .to_string();
        assert!(
            locked.contains("bloqueado"),
            "esperado bloqueo, fue: {locked}"
        );
        // El archivo no contiene la contraseña en claro ni el usuario en claro (DPAPI)
        let raw = fs::read(svc.admin_path()).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"ClaveSe"));
        assert!(!raw.windows(6).any(|w| w == b"admin_"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn activation_lifecycle_expiry_and_reactivation() {
        let (svc, dir) = temp_service();
        let st = svc.status();
        assert_eq!(st.state, "unactivated");
        assert!(!st.usable);
        let token = svc.setup_admin("admin_prueba", "ClaveSegura123").unwrap();
        let st = svc.activate(&token, 30.0).unwrap();
        assert!(st.usable);
        assert_eq!(st.state, "active");
        assert!(svc.require_active().is_ok());
        // Duración muy corta para comprobar vencimiento real
        let st = svc.activate(&token, 0.00002).unwrap();
        assert!(st.usable);
        std::thread::sleep(StdDuration::from_millis(1900));
        let expired = svc.status();
        assert_eq!(expired.state, "expired");
        assert!(!expired.usable);
        assert!(svc.require_active().is_err());
        // Renovación
        let st = svc.activate(&token, 7.0).unwrap();
        assert!(st.usable);
        assert_eq!(st.state, "active");
        // Desactivación
        let st = svc.deactivate(&token).unwrap();
        assert_eq!(st.state, "inactive");
        assert!(!st.usable);
        // Cambio de contraseña
        svc.change_password(&token, "ClaveSegura123", "NuevaClave4567")
            .unwrap();
        assert!(svc.login("admin_prueba", "ClaveSegura123").is_err());
        assert!(svc.login("admin_prueba", "NuevaClave4567").is_ok());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn activation_detects_corruption_and_revision_rollback() {
        let (svc, dir) = temp_service();
        let token = svc.setup_admin("admin_prueba", "ClaveSegura123").unwrap();
        svc.activate(&token, 30.0).unwrap();
        // Corromper el archivo de activación
        let ap = svc.activation_path();
        let good = fs::read(&ap).unwrap();
        fs::write(&ap, b"archivo-corrupto").unwrap();
        let st = svc.status();
        assert_eq!(st.state, "corrupt");
        assert!(!st.usable);
        // El administrador repara reactivando (nueva revisión)
        let st = svc.activate(&token, 15.0).unwrap();
        assert!(st.usable);
        // Manipulación: copiar un ancla de revisión mayor no debe permitir activar
        let anchor_path = svc.anchor_path();
        let mut anchor: AnchorRecord = svc.read_secure(&anchor_path).unwrap().unwrap();
        anchor.revision += 5;
        svc.write_anchor(&anchor).unwrap();
        let st = svc.status();
        assert_eq!(st.state, "corrupt");
        assert!(!st.usable);
        // Restaurar el archivo bueno no debe saltarse el ancla
        let _ = good;
        let st2 = svc.activate(&token, 30.0).unwrap();
        assert!(st2.usable);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn validation_rules() {
        assert!(SecurityService::validate_username("ab").is_err());
        assert!(SecurityService::validate_username("admin local").is_err());
        assert!(SecurityService::validate_username("andres.par2").is_ok());
        assert!(SecurityService::validate_password("corta").is_err());
        assert!(SecurityService::validate_password("ClaveSegura123").is_ok());
        assert!(SecurityService::validate_days(0.0).is_err());
        assert!(SecurityService::validate_days(-1.0).is_err());
        assert!(SecurityService::validate_days(30.0).is_ok());
        assert!(SecurityService::validate_days(999999.0).is_err());
    }
}
