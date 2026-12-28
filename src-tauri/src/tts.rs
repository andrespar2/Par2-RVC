use crate::audio::{encode_output, probe_audio};
use crate::convert::{load_and_verify_model, run_rvc_cli, ConversionParams};
use crate::error::{AppError, AppResult};
use crate::models::TtsItem;
use crate::process;
use crate::rows::get_tts_item;
use crate::state::AppState;
use crate::storage::{atomic_write, clean_path, now_iso, safe_file_name, slugify};
use once_cell::sync::OnceCell;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

/// Cache de voces SAPI: consultar PowerShell en cada carga de la pagina TTS era lento y
/// generaba procesos repetidos innecesarios. Se guarda tambien el estado/razon para mostrar
/// diagnosticos claros en la interfaz y se invalida con el boton «Actualizar voces».
static SAPI_VOICES_CACHE: OnceCell<Mutex<Option<TtsCatalog>>> = OnceCell::new();

/// Estado interno de un motor TTS: voces detectadas, estado y motivo legible.
#[derive(Clone, Debug)]
struct TtsCatalog {
    voices: Vec<TtsVoice>,
    status: &'static str,
    reason: String,
}

impl TtsCatalog {
    fn available(&self) -> bool {
        self.status == "ready" && !self.voices.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TtsVoice {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub language: String,
    pub culture: String,
    pub gender: String,
    pub description: String,
    pub available: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TtsDraftInput {
    pub id: Option<String>,
    pub text: String,
    pub language: Option<String>,
    pub engine: Option<String>,
    pub voice: Option<String>,
    pub rate: Option<f32>,
    pub pitch: Option<f32>,
    pub character_id: Option<String>,
    pub model_id: Option<String>,
    pub params: Option<Value>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TtsGenerateInput {
    pub id: Option<String>,
    pub text: String,
    pub language: String,
    pub engine: String,
    pub voice: String,
    pub rate: f32,
    pub pitch: f32,
    pub character_id: Option<String>,
    pub model_id: Option<String>,
    #[serde(default)]
    pub rvc_pitch: i32,
    #[serde(default = "default_index_rate")]
    pub rvc_index_rate: f32,
    #[serde(default = "default_protect")]
    pub rvc_protect: f32,
    #[serde(default = "default_format")]
    pub format: String,
}

fn default_index_rate() -> f32 {
    0.5
}
fn default_protect() -> f32 {
    0.33
}
fn default_format() -> String {
    "wav".into()
}

/// Consulta las voces SAPI con PowerShell (unico uso imprescindible de PowerShell en TTS).
/// Devuelve siempre un catalogo con estado y motivo legibles; nunca mezcla errores con
/// «sin voces» (un fallo de PowerShell no debe ocultarse como lista vacia).
fn fetch_sapi_voices(engine: &crate::engine::EnginePaths) -> TtsCatalog {
    let script = engine.worker_dir.join("list_sapi_voices.ps1");
    if !script.is_file() {
        return TtsCatalog {
            voices: Vec::new(),
            status: "incomplete",
            reason: format!(
                "Falta el script de voces SAPI del motor: {}",
                clean_path(&script)
            ),
        };
    }
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&script);
    engine.apply_env(&mut cmd);
    let out = match process::manager().run_command(
        "powershell-sapi-voices",
        "Listar voces de Windows SAPI",
        &mut cmd,
        None,
        Duration::from_secs(30),
    ) {
        Ok(out) => out,
        Err(e) => {
            return TtsCatalog {
                voices: Vec::new(),
                status: "error",
                reason: format!("No se pudo ejecutar Windows SAPI: {e}"),
            }
        }
    };
    if out.timed_out {
        return TtsCatalog {
            voices: Vec::new(),
            status: "error",
            reason: "Windows SAPI agoto el tiempo maximo (30 s) al listar las voces.".into(),
        };
    }
    if !out.success {
        let detail = String::from_utf8_lossy(&out.stderr)
            .lines()
            .chain(String::from_utf8_lossy(&out.stdout).lines())
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("error desconocido")
            .trim()
            .to_string();
        return TtsCatalog {
            voices: Vec::new(),
            status: "error",
            reason: format!("Windows SAPI fallo al listar las voces: {detail}"),
        };
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TtsCatalog {
            voices: Vec::new(),
            status: "no_voices",
            reason: "Windows no tiene voces SAPI instaladas o habilitadas. Instala una voz en Configuracion de Windows -> Hora e idioma -> Voz.".into(),
        };
    }
    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            return TtsCatalog {
                voices: Vec::new(),
                status: "error",
                reason: format!("Respuesta invalida de Windows SAPI: {e}"),
            }
        }
    };
    let items: Vec<Value> = match parsed {
        Value::Array(a) => a,
        Value::Object(_) => vec![parsed],
        _ => Vec::new(),
    };
    let voices: Vec<TtsVoice> = items
        .into_iter()
        .filter_map(|v| {
            let name = v.get("name")?.as_str()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let culture = v
                .get("culture")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let language = v
                .get("language")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let gender = v
                .get("gender")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            Some(TtsVoice {
                id: name.clone(),
                name: if culture.is_empty() {
                    name
                } else {
                    format!("{name} ({culture})")
                },
                engine: "sapi".into(),
                language: if language.is_empty() {
                    culture.chars().take(2).collect()
                } else {
                    language
                },
                culture: culture.clone(),
                gender,
                description: "Windows SAPI · voz local del sistema".into(),
                available: true,
            })
        })
        .collect();
    if voices.is_empty() {
        TtsCatalog {
            voices,
            status: "no_voices",
            reason: "Windows no devolvio ninguna voz SAPI habilitada.".into(),
        }
    } else {
        TtsCatalog {
            voices,
            status: "ready",
            reason: String::new(),
        }
    }
}

fn sapi_catalog(engine: &crate::engine::EnginePaths, refresh: bool) -> TtsCatalog {
    let cell = SAPI_VOICES_CACHE.get_or_init(|| Mutex::new(None));
    if refresh {
        *cell.lock() = None;
    }
    if let Some(cached) = cell.lock().clone() {
        return cached;
    }
    let catalog = fetch_sapi_voices(engine);
    *cell.lock() = Some(catalog.clone());
    catalog
}

fn piper_catalog(engine: &crate::engine::EnginePaths) -> TtsCatalog {
    if engine.piper_exe().is_none() {
        return TtsCatalog {
            voices: Vec::new(),
            status: "not_installed",
            reason: "Piper no esta instalado en el runtime del motor. Ejecuta scripts\\setup_engine.ps1 o usa el paquete portable completo.".into(),
        };
    }
    let mut out = Vec::new();
    let dir = engine.piper_voices_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return TtsCatalog {
            voices: Vec::new(),
            status: "incomplete",
            reason: format!("No existe la carpeta de voces Piper: {}", clean_path(&dir)),
        };
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("onnx") {
            continue;
        }
        if !path.with_extension("onnx.json").is_file() {
            continue;
        }
        let id = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut parts = id.split('-');
        let locale = parts.next().unwrap_or("es_ES").to_string();
        let speaker = parts.next().unwrap_or("voz").replace('_', " ");
        let quality = parts.next().unwrap_or("medium").replace('_', " ");
        let language = locale.chars().take(2).collect::<String>();
        let pretty = format!(
            "{} · {} ({})",
            speaker
                .split_whitespace()
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
            locale,
            quality
        );
        out.push(TtsVoice {
            id,
            name: pretty,
            engine: "piper".into(),
            language,
            culture: locale,
            gender: String::new(),
            description: "Piper · voz neuronal local (ONNX)".into(),
            available: true,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    if out.is_empty() {
        TtsCatalog {
            voices: out,
            status: "no_voices",
            reason: format!(
                "Piper esta instalado pero no hay voces ONNX validas (.onnx + .onnx.json) en {}.",
                clean_path(&dir)
            ),
        }
    } else {
        TtsCatalog {
            voices: out,
            status: "ready",
            reason: String::new(),
        }
    }
}

fn engine_status_label(status: &str) -> &'static str {
    match status {
        "ready" => "Listo",
        "not_installed" => "No instalado",
        "no_voices" => "Sin voces/modelos",
        "incomplete" => "Dependencias incompletas",
        "error" => "Error de inicializacion",
        _ => "No disponible",
    }
}

fn engine_json(id: &str, name: &str, catalog: &TtsCatalog, description: String) -> Value {
    json!({
        "id": id,
        "name": name,
        "available": catalog.available(),
        "voices": catalog.voices.len(),
        "status": catalog.status,
        "statusLabel": engine_status_label(catalog.status),
        "reason": catalog.reason,
        "description": description,
    })
}

/// Devuelve el catalogo completo de motores y voces con su estado real.
/// `refresh` invalida la cache de voces SAPI (boton «Actualizar voces»).
pub fn catalog(state: &AppState, refresh: bool) -> Value {
    let sapi = sapi_catalog(&state.engine, refresh);
    let piper = piper_catalog(&state.engine);
    let mut voices = sapi.voices.clone();
    voices.extend(piper.voices.clone());
    let piper_description = if piper.available() {
        "Sintesis neuronal ONNX local, sin conexion.".to_string()
    } else if !piper.reason.is_empty() {
        piper.reason.clone()
    } else {
        "Sintesis neuronal ONNX local, sin conexion.".into()
    };
    let sapi_description = if sapi.available() {
        "Voces locales instaladas en Windows. No requiere descargas. La entonacion (pitch) no es ajustable; usa la velocidad y el pitch RVC.".to_string()
    } else if !sapi.reason.is_empty() {
        sapi.reason.clone()
    } else {
        "Voces locales instaladas en Windows.".into()
    };
    let engines = vec![
        engine_json("sapi", "Windows SAPI", &sapi, sapi_description),
        engine_json("piper", "Piper (neuronal local)", &piper, piper_description),
    ];
    json!({
        "voices": voices,
        "engines": engines,
        "sapiStatus": sapi.status,
        "piperStatus": piper.status,
        "refreshed": refresh,
    })
}

/// Compatibilidad: lista plana de voces detectadas.
pub fn list_voices(state: &AppState) -> Vec<TtsVoice> {
    let sapi = sapi_catalog(&state.engine, false);
    let mut voices = sapi.voices;
    voices.extend(piper_catalog(&state.engine).voices);
    voices
}

/// Valida que el motor y la voz seleccionados existan realmente y esten disponibles.
/// No cambia silenciosamente a otro motor/voz: devuelve un error claro si la seleccion es
/// invalida. Un `voice` vacio en SAPI usa la voz predeterminada del sistema si existe alguna.
fn validate_engine_and_voice(
    engine: &crate::engine::EnginePaths,
    engine_name: &str,
    voice: &str,
) -> AppResult<(String, String)> {
    let engine_name = engine_name.trim().to_lowercase();
    let voice = voice.trim().to_string();
    match engine_name.as_str() {
        "sapi" => {
            let catalog = sapi_catalog(engine, false);
            if !catalog.available() {
                return Err(AppError::Message(format!(
                    "El motor TTS Windows SAPI no esta disponible ({}): {}",
                    engine_status_label(catalog.status).to_lowercase(),
                    if catalog.reason.is_empty() {
                        "no se detectaron voces utilizables."
                    } else {
                        catalog.reason.as_str()
                    }
                )));
            }
            if voice.is_empty() {
                return Ok((engine_name, catalog.voices[0].id.clone()));
            }
            if !catalog.voices.iter().any(|v| v.id == voice) {
                let available: Vec<&str> = catalog
                    .voices
                    .iter()
                    .take(4)
                    .map(|v| v.id.as_str())
                    .collect();
                return Err(AppError::Message(format!(
                    "La voz SAPI seleccionada «{voice}» no esta instalada en este equipo. Voces disponibles: {}. Actualiza las voces en la pagina Texto a voz.",
                    available.join(", ")
                )));
            }
            Ok((engine_name, voice))
        }
        "piper" => {
            let catalog = piper_catalog(engine);
            if !catalog.available() {
                return Err(AppError::Message(format!(
                    "El motor TTS Piper no esta disponible ({}): {}",
                    engine_status_label(catalog.status).to_lowercase(),
                    catalog.reason
                )));
            }
            if voice.is_empty() {
                return Err(AppError::Message(
                    "Selecciona una voz Piper antes de generar el audio.".into(),
                ));
            }
            if !catalog.voices.iter().any(|v| v.id == voice) {
                return Err(AppError::Message(format!(
                    "La voz Piper seleccionada «{voice}» no existe en el runtime del motor. Pulsa «Actualizar voces» o elige otra voz disponible."
                )));
            }
            Ok((engine_name, voice))
        }
        other => Err(AppError::Message(format!(
            "El motor TTS seleccionado «{other}» no esta disponible. Motores compatibles: Windows SAPI y Piper."
        ))),
    }
}

pub fn autosave_draft(state: &AppState, draft: TtsDraftInput) -> AppResult<TtsItem> {
    if draft.text.chars().count() > 10000 {
        return Err(AppError::Message(
            "El texto no puede superar 10.000 caracteres.".into(),
        ));
    }
    let db = state.db();
    let conn = db.lock();
    let now = now_iso();
    if let Some(id) = draft.id.as_ref().filter(|s| !s.is_empty()) {
        if let Some(existing) = get_tts_item(&conn, id)? {
            if existing.status == "generating" {
                return Ok(existing);
            }
            let engine = draft.engine.unwrap_or(existing.engine);
            let voice = draft.voice.unwrap_or(existing.voice);
            let language = draft.language.unwrap_or(existing.language);
            let rate = draft.rate.unwrap_or(existing.rate);
            let pitch = draft.pitch.unwrap_or(existing.pitch);
            let character_id = draft.character_id.or(existing.character_id);
            let model_id = draft.model_id.or(existing.model_id);
            let params = draft.params.unwrap_or(existing.params);
            let status = if existing.status == "completed" || existing.status == "edited" {
                "edited"
            } else {
                existing.status.as_str()
            };
            conn.execute(
                "UPDATE tts_items SET text=?1, language=?2, engine=?3, voice=?4, rate=?5, pitch=?6, character_id=?7, model_id=?8, params_json=?9, status=?10, updated_at=?11 WHERE id=?12",
                rusqlite::params![draft.text, language, engine, voice, rate, pitch, character_id, model_id, serde_json::to_string(&params)?, status, now, id],
            )?;
            return get_tts_item(&conn, id)?
                .ok_or_else(|| AppError::Message("No se pudo recuperar el borrador.".into()));
        }
        // Referencia persistida huerfana (p. ej. cambio de almacenamiento o borrador
        // eliminado): se recupera creando un borrador nuevo en lugar de bloquear la pagina.
    }
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO tts_items(id, text, language, engine, voice, rate, pitch, character_id, model_id, params_json, status, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'draft',?11,?11)",
        rusqlite::params![
            id, draft.text, draft.language.unwrap_or_else(|| "es".into()), draft.engine.unwrap_or_else(|| "sapi".into()),
            draft.voice.unwrap_or_default(), draft.rate.unwrap_or(1.0), draft.pitch.unwrap_or(0.0),
            draft.character_id, draft.model_id, serde_json::to_string(&draft.params.unwrap_or(json!({})))?, now
        ],
    )?;
    get_tts_item(&conn, &id)?
        .ok_or_else(|| AppError::Message("No se pudo crear el borrador.".into()))
}

fn run_sapi(
    engine: &crate::engine::EnginePaths,
    text: &str,
    voice: &str,
    rate: f32,
    text_file: &Path,
    out_wav: &Path,
) -> AppResult<()> {
    atomic_write(text_file, text.as_bytes())?;
    let script = engine.worker_dir.join("sapi_tts.ps1");
    if !script.is_file() {
        return Err(AppError::Message(
            "No se encontro engines/worker/sapi_tts.ps1. El motor TTS de Windows no esta completo."
                .into(),
        ));
    }
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&script)
    .arg("-TextFile")
    .arg(text_file)
    .arg("-Voice")
    .arg(voice)
    .arg("-Rate")
    .arg(format!("{rate:.3}"))
    .arg("-Output")
    .arg(out_wav);
    engine.apply_env(&mut cmd);
    let out = process::manager()
        .run_command(
            "powershell-sapi-tts",
            "Sintesis de voz Windows SAPI",
            &mut cmd,
            None,
            Duration::from_secs(120),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar Windows SAPI: {e}")))?;
    if out.timed_out {
        return Err(AppError::Message(
            "El motor TTS de Windows (SAPI) supero el tiempo maximo de espera (120 s) y se detuvo."
                .into(),
        ));
    }
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let detail: Vec<&str> = stderr
            .lines()
            .chain(stdout.lines())
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(4)
            .collect();
        return Err(AppError::Message(format!(
            "El motor TTS de Windows (SAPI) fallo: {}",
            if detail.is_empty() {
                "error desconocido".to_string()
            } else {
                detail.into_iter().rev().collect::<Vec<_>>().join(" | ")
            }
        )));
    }
    if !out_wav.is_file() || fs::metadata(out_wav).map(|m| m.len()).unwrap_or(0) < 1000 {
        return Err(AppError::Message(
            "SAPI termino sin generar el audio. Comprueba la voz seleccionada.".into(),
        ));
    }
    Ok(())
}

fn run_piper(
    engine: &crate::engine::EnginePaths,
    text: &str,
    voice: &str,
    rate: f32,
    out_wav: &Path,
) -> AppResult<()> {
    // Se invoca el modulo `piper` con el Python del runtime (no el lanzador .exe de Scripts,
    // que puede contener una ruta absoluta y romper la portabilidad del paquete).
    if engine.piper_exe().is_none() {
        return Err(AppError::Message("El motor TTS Piper no esta instalado. Usa Windows SAPI o instala el paquete completo del motor.".into()));
    }
    if voice.trim().is_empty() {
        return Err(AppError::Message("Selecciona una voz Piper.".into()));
    }
    let model = engine.piper_voices_dir().join(format!("{voice}.onnx"));
    if !model.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el modelo de voz Piper seleccionado: {voice}.onnx"
        )));
    }
    let length_scale = (1.0 / rate.clamp(0.4, 2.5)).clamp(0.4, 2.5);
    let mut cmd = Command::new(&engine.python);
    cmd.arg("-s").arg("-m").arg("piper");
    // CLI de piper-tts 1.9+ (paquete Python): -m modelo -f salida --length-scale ...
    cmd.arg("-m")
        .arg(&model)
        .arg("-f")
        .arg(out_wav)
        .arg("--length-scale")
        .arg(format!("{length_scale:.3}"))
        .arg("--sentence-silence")
        .arg("0.15");
    engine.apply_env(&mut cmd);
    // Piper lee UTF-8 por stdin; una frase por linea. run_command lo envia y cierra stdin.
    let payload = format!("{}\n", text.trim());
    let out = process::manager()
        .run_command(
            "python-piper-tts",
            "Sintesis de voz Piper",
            &mut cmd,
            Some(payload.as_bytes()),
            Duration::from_secs(180),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar Piper: {e}")))?;
    if out.timed_out {
        return Err(AppError::Message(
            "Piper supero el tiempo maximo de espera (180 s) y se detuvo.".into(),
        ));
    }
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AppError::Message(format!(
            "Piper fallo (codigo {}): {}",
            out.status_code.unwrap_or(-1),
            stderr
                .lines()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        )));
    }
    if !out_wav.is_file() || fs::metadata(out_wav).map(|m| m.len()).unwrap_or(0) < 1000 {
        return Err(AppError::Message(
            "Piper termino sin generar el audio.".into(),
        ));
    }
    Ok(())
}

pub fn generate_blocking(state: &Arc<AppState>, mut input: TtsGenerateInput) -> AppResult<TtsItem> {
    let text = input.text.trim().to_string();
    if text.is_empty() {
        return Err(AppError::Message(
            "Escribe un texto antes de generar el audio.".into(),
        ));
    }
    if text.chars().count() > 10000 {
        return Err(AppError::Message(
            "El texto no puede superar 10.000 caracteres.".into(),
        ));
    }
    // Validar motor y voz contra el catalogo real (sin cambiar silenciosamente de motor).
    let (engine_name, resolved_voice) =
        validate_engine_and_voice(&state.engine, &input.engine, &input.voice)?;
    input.engine = engine_name.clone();
    input.voice = resolved_voice;
    if !(0.5..=2.0).contains(&input.rate) {
        return Err(AppError::Message(
            "La velocidad TTS debe estar entre 0.5 y 2.0.".into(),
        ));
    }
    let format = input.format.to_lowercase();
    if !["wav", "mp3", "flac"].contains(&format.as_str()) {
        return Err(AppError::Message(
            "Formato de salida TTS no soportado. Usa WAV, MP3 o FLAC.".into(),
        ));
    }
    if input.rvc_pitch < -24 || input.rvc_pitch > 24 {
        return Err(AppError::Message(
            "El pitch RVC debe estar entre -24 y +24 semitonos.".into(),
        ));
    }
    if !(0.0..=1.0).contains(&input.rvc_index_rate) || !(0.0..=0.5).contains(&input.rvc_protect) {
        return Err(AppError::Message(
            "Parametros RVC del TTS fuera de rango.".into(),
        ));
    }
    // Validar el modelo ANTES de generar el TTS para no dejar trabajos a medias.
    let model = match input.model_id.as_ref().filter(|s| !s.trim().is_empty()) {
        Some(mid) => Some(load_and_verify_model(state, mid)?),
        None => None,
    };
    if let Some(m) = &model {
        if input.rvc_index_rate > 0.0
            && m.index_path
                .as_ref()
                .map(|p| !p.is_empty() && Path::new(p).is_file())
                .unwrap_or(false)
                == false
        {
            return Err(AppError::Message(format!(
                "El modelo «{}» no tiene indice FAISS; baja el indice RVC a 0 o elige otro modelo.",
                m.name
            )));
        }
    }

    let db = state.db();
    let item_id = match input.id.as_ref().filter(|s| !s.is_empty()) {
        Some(id) => {
            let conn = db.lock();
            if get_tts_item(&conn, id)?.is_some() {
                id.clone()
            } else {
                // Id huerfano: recuperar creando un elemento nuevo en vez de fallar.
                let new_id = uuid::Uuid::new_v4().to_string();
                let now = now_iso();
                conn.execute(
                    "INSERT INTO tts_items(id, text, language, engine, voice, rate, pitch, character_id, model_id, params_json, status, created_at, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'{}','draft',?10,?10)",
                    rusqlite::params![new_id, text, input.language, input.engine, input.voice, input.rate, input.pitch, input.character_id, input.model_id, now],
                )?;
                new_id
            }
        }
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            let now = now_iso();
            let conn = db.lock();
            conn.execute(
                "INSERT INTO tts_items(id, text, language, engine, voice, rate, pitch, character_id, model_id, params_json, status, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'{}','draft',?10,?10)",
                rusqlite::params![id, text, input.language, input.engine, input.voice, input.rate, input.pitch, input.character_id, input.model_id, now],
            )?;
            id
        }
    };
    let storage = state.storage();
    let item_dir = storage.tts_dir().join(&item_id);
    fs::create_dir_all(&item_dir)?;
    let raw_wav = item_dir.join("base.wav");
    let temp_conv_wav = item_dir.join("convertido.tmp.wav");
    let char_slug = model
        .as_ref()
        .map(|m| slugify(&m.name, "voz"))
        .unwrap_or_else(|| "tts".into());
    let final_path = item_dir.join(format!(
        "voz_{}.{}",
        safe_file_name(&char_slug, "voz"),
        format
    ));
    let params_json = serde_json::to_string(&json!({
        "rvcPitch": input.rvc_pitch,
        "rvcIndexRate": input.rvc_index_rate,
        "rvcProtect": input.rvc_protect,
        "format": format,
        "rate": input.rate,
        "pitch": input.pitch,
        "modelName": model.as_ref().map(|m| m.name.clone()),
    }))?;
    let now = now_iso();
    {
        let conn = db.lock();
        conn.execute(
            "UPDATE tts_items SET text=?1, language=?2, engine=?3, voice=?4, rate=?5, pitch=?6, character_id=?7, model_id=?8, params_json=?9, status='generating', error=NULL, raw_audio_path=NULL, output_path=NULL, duration=0, updated_at=?10 WHERE id=?11",
            rusqlite::params![text, input.language, input.engine, input.voice, input.rate, input.pitch, input.character_id, input.model_id, params_json, now, item_id],
        )?;
    }
    let result: AppResult<TtsItem> = (|| {
        let _ = fs::remove_file(&raw_wav);
        let _ = fs::remove_file(&temp_conv_wav);
        match engine_name.as_str() {
            "sapi" => run_sapi(
                &state.engine,
                &text,
                &input.voice,
                input.rate,
                &item_dir.join("texto.txt"),
                &raw_wav,
            )?,
            "piper" => run_piper(&state.engine, &text, &input.voice, input.rate, &raw_wav)?,
            _ => unreachable!(),
        }
        let raw_info = probe_audio(&state.engine, &raw_wav)?;
        let (source_for_final, expected_duration) = match &model {
            Some(m) => {
                let conv = ConversionParams {
                    pitch: input.rvc_pitch,
                    index_rate: input.rvc_index_rate,
                    protect: input.rvc_protect,
                    rms_mix_rate: 1.0,
                };
                run_rvc_cli(state, m, &raw_wav, &temp_conv_wav, &conv)?;
                (temp_conv_wav.clone(), 0.0)
            }
            None => (raw_wav.clone(), raw_info.duration),
        };
        encode_output(&state.engine, &source_for_final, &final_path, &format)?;
        let _ = fs::remove_file(&temp_conv_wav);
        let out_info = probe_audio(&state.engine, &final_path)?;
        let duration = if out_info.duration > 0.0 {
            out_info.duration
        } else {
            expected_duration
        };
        let rec_id = uuid::Uuid::new_v4().to_string();
        let size = fs::metadata(&final_path)
            .map(|m| m.len() as i64)
            .unwrap_or(0);
        let title: String = text.chars().take(64).collect::<String>()
            + if text.chars().count() > 64 { "…" } else { "" };
        let now2 = now_iso();
        {
            let conn = db.lock();
            conn.execute(
                "UPDATE tts_items SET status='completed', raw_audio_path=?1, output_path=?2, duration=?3, error=NULL, updated_at=?4 WHERE id=?5",
                rusqlite::params![clean_path(&raw_wav), clean_path(&final_path), duration, now2, item_id],
            )?;
            conn.execute(
                "INSERT INTO recordings(id, title, file_path, duration, sample_rate, source, structure, character_id, model_id, ai_generated, size_bytes, tags, created_at)
                 VALUES (?1,?2,?3,?4,?5,'tts',?6,?7,?8,1,?9,?10,?11)",
                rusqlite::params![
                    rec_id, title, clean_path(&final_path), duration, out_info.sample_rate as i64, format!("tts:{engine_name}"),
                    model.as_ref().and_then(|m| m.character_id.clone()).or_else(|| input.character_id.clone()),
                    model.as_ref().map(|m| m.id.clone()),
                    size, serde_json::to_string(&vec!["tts", engine_name.as_str(), "ia", format.as_str()])?, now2
                ],
            )?;
        }
        state.log_activity(
            "tts",
            "Audio TTS generado",
            &format!(
                "{} · {} · {} voz «{}» · {:.1} s · {}",
                title,
                if model.is_some() {
                    "convertido con RVC"
                } else {
                    "solo TTS"
                },
                engine_name,
                input.voice,
                duration,
                format.to_uppercase()
            ),
            "success",
        );
        let _ = &rec_id;
        let conn = db.lock();
        get_tts_item(&conn, &item_id)?
            .ok_or_else(|| AppError::Message("No se pudo recuperar el elemento TTS.".into()))
    })();
    if let Err(e) = &result {
        let message = e.to_string();
        let conn = db.lock();
        let raw_exists = raw_wav.is_file();
        let _ = conn.execute(
            "UPDATE tts_items SET status='error', error=?1, raw_audio_path=CASE WHEN ?2=1 THEN ?3 ELSE raw_audio_path END, output_path=NULL, updated_at=?4 WHERE id=?5",
            rusqlite::params![message, if raw_exists { 1 } else { 0 }, clean_path(&raw_wav), now_iso(), item_id],
        );
        drop(conn);
        state.log_activity(
            "tts",
            "Error generando audio TTS",
            &format!("{message}"),
            "error",
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_status_labels_are_clear() {
        assert_eq!(engine_status_label("ready"), "Listo");
        assert_eq!(engine_status_label("not_installed"), "No instalado");
        assert_eq!(engine_status_label("no_voices"), "Sin voces/modelos");
        assert_eq!(
            engine_status_label("incomplete"),
            "Dependencias incompletas"
        );
        assert_eq!(engine_status_label("error"), "Error de inicializacion");
    }

    #[test]
    fn validation_rejects_unknown_engine_and_missing_voices() {
        let root = std::env::temp_dir().join(format!(
            "par2rvc-tts-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::create_dir_all(root.join("worker"));
        let _ = fs::create_dir_all(root.join("runtime").join("piper").join("voices"));
        let engine = crate::engine::EnginePaths {
            engine_dir: root.clone(),
            rvc_dir: root.join("rvc"),
            python: root.join("runtime").join("python").join("python.exe"),
            worker_dir: root.join("worker"),
            bin_dir: root.join("runtime").join("bin"),
            ffmpeg: None,
            ffprobe: None,
            piper_dir: root.join("runtime").join("piper"),
        };
        let err = validate_engine_and_voice(&engine, "otro", "voz")
            .unwrap_err()
            .to_string();
        assert!(err.contains("no esta disponible"), "{err}");
        let err_sapi = validate_engine_and_voice(&engine, "sapi", "voz")
            .unwrap_err()
            .to_string();
        assert!(
            err_sapi.contains("SAPI") && err_sapi.contains("no esta disponible"),
            "{err_sapi}"
        );
        let err_piper = validate_engine_and_voice(&engine, "piper", "voz")
            .unwrap_err()
            .to_string();
        assert!(
            err_piper.contains("Piper") && err_piper.contains("no esta disponible"),
            "{err_piper}"
        );
        // Limpiar la cache estatica usada por la prueba con el motor temporal.
        if let Some(cell) = SAPI_VOICES_CACHE.get() {
            *cell.lock() = None;
        }
        let _ = fs::remove_dir_all(root);
    }
}
