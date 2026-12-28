use crate::error::{AppError, AppResult};
use crate::process;
use crate::storage::clean_path;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct EnginePaths {
    pub engine_dir: PathBuf,
    pub rvc_dir: PathBuf,
    pub python: PathBuf,
    pub worker_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub piper_dir: PathBuf,
}

fn has_engine_layout(dir: &Path) -> bool {
    dir.join("worker").join("probe.py").is_file() || dir.join("rvc").is_dir()
}

impl EnginePaths {
    pub fn discover() -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_dir) = std::env::var("PAR2RVC_ENGINE_DIR") {
            if !env_dir.trim().is_empty() {
                candidates.push(PathBuf::from(env_dir));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut cur = exe.parent().map(|p| p.to_path_buf());
            for _ in 0..6 {
                if let Some(dir) = cur {
                    candidates.push(dir.join("engines"));
                    candidates.push(dir.join("resources").join("engines"));
                    cur = dir.parent().map(|p| p.to_path_buf());
                } else {
                    break;
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("engines"));
        }
        let manifest_engine = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(|p| p.join("engines"))
            .unwrap_or_else(|| PathBuf::from("engines"));
        candidates.push(manifest_engine);

        let engine_dir = candidates
            .iter()
            .find(|p| has_engine_layout(p))
            .cloned()
            .unwrap_or_else(|| {
                candidates
                    .last()
                    .cloned()
                    .unwrap_or_else(|| PathBuf::from("engines"))
            });
        let engine_dir = crate::storage::canonical_or_absolute(&engine_dir);
        let rvc_dir = engine_dir.join("rvc");
        let python = engine_dir.join("runtime").join("python").join("python.exe");
        let worker_dir = engine_dir.join("worker");
        let bin_dir = engine_dir.join("runtime").join("bin");
        let ffmpeg = if bin_dir.join("ffmpeg.exe").is_file() {
            Some(bin_dir.join("ffmpeg.exe"))
        } else {
            which("ffmpeg")
        };
        let ffprobe = if bin_dir.join("ffprobe.exe").is_file() {
            Some(bin_dir.join("ffprobe.exe"))
        } else {
            which("ffprobe")
        };
        Self {
            piper_dir: engine_dir.join("runtime").join("piper"),
            engine_dir,
            rvc_dir,
            python,
            worker_dir,
            bin_dir,
            ffmpeg,
            ffprobe,
        }
    }

    pub fn python_ready(&self) -> bool {
        self.python.is_file()
    }

    pub fn apply_env(&self, cmd: &mut Command) {
        cmd.env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUNBUFFERED", "1")
            .env("HF_HUB_OFFLINE", "1")
            .env("TRANSFORMERS_OFFLINE", "1")
            .env("GRADIO_ANALYTICS_ENABLED", "False")
            .stdin(Stdio::null());
        let mut paths: Vec<PathBuf> = Vec::new();
        if self.bin_dir.is_dir() {
            paths.push(self.bin_dir.clone());
            cmd.env("PAR2RVC_FFMPEG_DIR", clean_path(&self.bin_dir));
        }
        if let Some(ffmpeg) = &self.ffmpeg {
            cmd.env("PAR2RVC_FFMPEG", clean_path(ffmpeg));
        }
        if let Some(ffprobe) = &self.ffprobe {
            cmd.env("PAR2RVC_FFPROBE", clean_path(ffprobe));
        }
        if let Some(piper) = self.piper_exe() {
            if let Some(dir) = piper.parent() {
                paths.push(dir.to_path_buf());
            }
        }
        if let Ok(old_path) = std::env::var("PATH") {
            paths.push(PathBuf::from(old_path));
        }
        let joined = std::env::join_paths(paths.iter()).unwrap_or_default();
        cmd.env("PATH", joined);
    }

    pub fn python_command(&self, script: &str) -> Command {
        let mut cmd = Command::new(&self.python);
        cmd.arg("-s").arg("-u").arg(self.worker_dir.join(script));
        self.apply_env(&mut cmd);
        cmd
    }

    pub fn piper_exe(&self) -> Option<PathBuf> {
        // Piper 1.9+ (paquete piper-tts instalado en el runtime Python).
        let runtime_script = self
            .engine_dir
            .join("runtime")
            .join("python")
            .join("Scripts")
            .join("piper.exe");
        if runtime_script.is_file() {
            return Some(runtime_script);
        }
        // Compatibilidad con instalaciones antiguas basadas en el binario suelto.
        let legacy = self.piper_dir.join("piper").join("piper.exe");
        if legacy.is_file() {
            return Some(legacy);
        }
        None
    }

    pub fn piper_voices_dir(&self) -> PathBuf {
        self.piper_dir.join("voices")
    }
}

pub fn which(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(format!("{binary}.exe"));
        if candidate.is_file() {
            return Some(candidate);
        }
        let raw = dir.join(binary);
        if raw.is_file() {
            return Some(raw);
        }
    }
    None
}

fn parse_prefixed_json(stdout: &str, prefix: &str) -> Option<Value> {
    for line in stdout.lines().rev() {
        if let Some(rest) = line.trim().strip_prefix(prefix) {
            if let Ok(v) = serde_json::from_str::<Value>(rest) {
                return Some(v);
            }
        }
    }
    None
}

/// Ejecuta la sonda de capacidades del motor Python. Bloquea; usar spawn_blocking.
/// Por defecto no inicializa DirectML (experimental): eso puede tardar decenas de segundos en
/// algunas GPU. Solo se sondea cuando `include_directml` es true (botón de actualizar).
pub fn probe_engine(engine: &EnginePaths) -> Value {
    probe_engine_with(engine, false)
}

pub fn probe_engine_with(engine: &EnginePaths, include_directml: bool) -> Value {
    if !engine.python_ready() {
        return serde_json::json!({
            "ok": false,
            "error": format!("No se encontro el runtime Python del motor en {}", clean_path(&engine.python)),
            "inference_device": "cpu",
            "cuda_available": false,
            "directml_available": false,
            "missing_assets": ["runtime/python"],
            "engine_dir": clean_path(&engine.engine_dir),
        });
    }
    if !engine.worker_dir.join("probe.py").is_file() {
        return serde_json::json!({
            "ok": false,
            "error": "No se encontro engines/worker/probe.py",
            "engine_dir": clean_path(&engine.engine_dir),
        });
    }
    let mut cmd = engine.python_command("probe.py");
    cmd.env(
        "PAR2RVC_PROBE_DIRECTML",
        if include_directml { "1" } else { "0" },
    );
    match process::manager().run_command(
        "python-probe",
        "Sonda de capacidades del motor",
        &mut cmd,
        None,
        Duration::from_secs(180),
    ) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.timed_out {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("La sonda del motor supero el tiempo maximo de espera ({} s).", out.duration_ms / 1000),
                    "stderr_tail": stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n"),
                    "engine_dir": clean_path(&engine.engine_dir),
                });
            }
            if let Some(mut v) = parse_prefixed_json(&stdout, "PAR2_JSON ") {
                if let Some(s) = v.get("directml_device_name").and_then(|x| x.as_str()) {
                    let cleaned = s.trim_matches('\0').trim().to_string();
                    v["directml_device_name"] = Value::String(cleaned);
                }
                v["probe_stderr_tail"] =
                    Value::String(stderr.lines().rev().take(8).collect::<Vec<_>>().join("\n"));
                return v;
            }
            serde_json::json!({
                "ok": false,
                "error": format!("La sonda del motor no devolvio JSON valido (codigo {}).", out.status_code.unwrap_or(-1)),
                "stderr_tail": stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n"),
                "stdout_tail": stdout.lines().rev().take(20).collect::<Vec<_>>().join("\n"),
                "engine_dir": clean_path(&engine.engine_dir),
            })
        }
        Err(e) => serde_json::json!({
            "ok": false,
            "error": format!("No se pudo ejecutar el motor Python: {e}"),
            "engine_dir": clean_path(&engine.engine_dir),
        }),
    }
}

/// Inspecciona y valida un modelo RVC (.pth) y un indice opcional.
pub fn inspect_model(engine: &EnginePaths, model: &Path, index: Option<&Path>) -> Value {
    if !engine.python_ready() {
        return serde_json::json!({"ok": false, "valid": false, "error": "Runtime Python del motor no instalado."});
    }
    let mut cmd = engine.python_command("inspect_model.py");
    cmd.arg(model);
    if let Some(idx) = index {
        if !idx.as_os_str().is_empty() {
            cmd.arg(idx);
        }
    }
    match process::manager().run_command(
        "python-inspect",
        "Validacion de modelo RVC",
        &mut cmd,
        None,
        Duration::from_secs(120),
    ) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.timed_out {
                return serde_json::json!({
                    "ok": false,
                    "valid": false,
                    "error": "La validacion del modelo supero el tiempo maximo de espera."
                });
            }
            parse_prefixed_json(&stdout, "PAR2_JSON ").unwrap_or_else(|| {
                serde_json::json!({
                    "ok": false,
                    "valid": false,
                    "error": format!("No se pudo validar el modelo (codigo {}). {}", out.status_code.unwrap_or(-1), stderr.lines().rev().take(4).collect::<Vec<_>>().join(" "))
                })
            })
        }
        Err(e) => {
            serde_json::json!({"ok": false, "valid": false, "error": format!("No se pudo ejecutar la validacion: {e}")})
        }
    }
}

pub fn require_ffmpeg(engine: &EnginePaths) -> AppResult<PathBuf> {
    engine.ffmpeg.clone().ok_or_else(|| {
        AppError::Message(
            "ffmpeg no esta disponible. Reinstala el motor o agrega ffmpeg al PATH.".into(),
        )
    })
}

pub fn require_ffprobe(engine: &EnginePaths) -> AppResult<PathBuf> {
    engine.ffprobe.clone().ok_or_else(|| {
        AppError::Message(
            "ffprobe no esta disponible. Reinstala el motor o agrega ffprobe al PATH.".into(),
        )
    })
}
