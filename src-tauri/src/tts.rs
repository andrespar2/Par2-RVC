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
/// generaba procesos repetidos innecesarios.
static SAPI_VOICES_CACHE: OnceCell<Mutex<Option<Vec<TtsVoice>>>> = OnceCell::new();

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
/// Devuelve `None` si el script no existe, falla o agota el tiempo (para no cachear un error).
fn fetch_sapi_voices(engine: &crate::engine::EnginePaths) -> Option<Vec<TtsVoice>> {
    let script = engine.worker_dir.join("list_sapi_voices.ps1");
    if !script.is_file() {
        return None;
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
    let out = process::manager()
        .run_command(
            "powershell-sapi-voices",
            "Listar voces de Windows SAPI",
            &mut cmd,
            None,
            Duration::from_secs(30),
        )
        .ok()?;
    if !out.success {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    let parsed: Value = serde_json::from_str(trimmed).unwrap_or(Value::Null);
    let items: Vec<Value> = match parsed {
        Value::Array(a) => a,
        Value::Object(_) => vec![parsed],
        _ => Vec::new(),
    };
    Some(
        items
            .into_iter()
            .filter_map(|v| {
                let name = v.get("name")?.as_str()?.to_string();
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
                    name: format!("{name} ({culture})"),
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
            .collect(),
    )
}

fn sapi_voices(engine: &crate::engine::EnginePaths) -> Vec<TtsVoice> {
    let cell = SAPI_VOICES_CACHE.get_or_init(|| Mutex::new(None));
    if let Some(cached) = cell.lock().as_ref() {
        return cached.clone();
    }
    match fetch_sapi_voices(engine) {
        Some(voices) => {
            *cell.lock() = Some(voices.clone());
            voices
        }
        None => Vec::new(),
    }
}

fn piper_voices(engine: &crate::engine::EnginePaths) -> Vec<TtsVoice> {
    let mut out = Vec::new();
    if engine.piper_exe().is_none() {
        return out;
    }
    let dir = engine.piper_voices_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return out;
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
    out
}

pub fn list_voices(state: &AppState) -> Vec<TtsVoice> {
    let mut voices = sapi_voices(&state.engine);
    voices.extend(piper_voices(&state.engine));
    voices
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
        let Some(existing) = get_tts_item(&conn, id)? else {
            return Err(AppError::Message(
                "El borrador TTS indicado no existe.".into(),
            ));
        };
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

pub fn generate_blocking(state: &Arc<AppState>, input: TtsGenerateInput) -> AppResult<TtsItem> {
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
    let engine_name = input.engine.to_lowercase();
    if !["sapi", "piper"].contains(&engine_name.as_str()) {
        return Err(AppError::Message(format!(
            "Motor TTS no soportado: {}",
            input.engine
        )));
    }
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
            if get_tts_item(&conn, id)?.is_none() {
                return Err(AppError::Message(
                    "El elemento TTS indicado no existe.".into(),
                ));
            }
            id.clone()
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
