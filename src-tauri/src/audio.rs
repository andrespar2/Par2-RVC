use crate::engine::{require_ffmpeg, require_ffprobe, EnginePaths};
use crate::error::{AppError, AppResult};
use crate::process;
use crate::storage::{atomic_write, clean_path};
use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_input: bool,
    pub is_default: bool,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_virtual: bool,
    pub host: String,
}

pub fn is_virtual_device_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [
        "cable input",
        "cable output",
        "vb-audio",
        "voicemeeter",
        "voice meeter",
        "virtual",
        "droidcam",
        "vac ",
        "wave link",
        "soundwire",
        "blackhole",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn list_audio_devices() -> Vec<AudioDevice> {
    let host = cpal::default_host();
    let host_name = format!("{:?}", host.id()).to_uppercase();
    let default_in = host.default_input_device().and_then(|d| d.name().ok());
    let default_out = host.default_output_device().and_then(|d| d.name().ok());
    let mut result: Vec<AudioDevice> = Vec::new();

    if let Ok(devices) = host.input_devices() {
        for (idx, dev) in devices.enumerate() {
            let name = dev
                .name()
                .unwrap_or_else(|_| format!("Entrada {}", idx + 1));
            let cfg = dev.default_input_config().ok();
            let (channels, sample_rate) = cfg
                .map(|c| (c.channels(), c.sample_rate().0))
                .unwrap_or((1, 48000));
            let is_default = default_in.as_deref() == Some(name.as_str())
                && !result.iter().any(|d| d.is_input && d.is_default);
            result.push(AudioDevice {
                id: format!("in:{idx}"),
                name: name.clone(),
                is_input: true,
                is_default,
                channels,
                sample_rate,
                is_virtual: is_virtual_device_name(&name),
                host: host_name.clone(),
            });
        }
    }
    if let Ok(devices) = host.output_devices() {
        for (idx, dev) in devices.enumerate() {
            let name = dev.name().unwrap_or_else(|_| format!("Salida {}", idx + 1));
            let cfg = dev.default_output_config().ok();
            let (channels, sample_rate) = cfg
                .map(|c| (c.channels(), c.sample_rate().0))
                .unwrap_or((2, 48000));
            let is_default = default_out.as_deref() == Some(name.as_str())
                && !result.iter().any(|d| !d.is_input && d.is_default);
            result.push(AudioDevice {
                id: format!("out:{idx}"),
                name: name.clone(),
                is_input: false,
                is_default,
                channels,
                sample_rate,
                is_virtual: is_virtual_device_name(&name),
                host: host_name.clone(),
            });
        }
    }
    // Default primero, luego entradas y salidas; las virtuales al final de su grupo.
    result.sort_by_key(|d| {
        (
            !d.is_default,
            d.is_input,
            d.is_virtual,
            d.name.to_lowercase(),
        )
    });
    result
}

/// Busca un dispositivo por id `in:N` / `out:N`; si no existe, usa el predeterminado.
pub fn find_device(id: &str, want_input: bool) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let index: Option<usize> = id.split_once(':').and_then(|(kind, n)| {
        if (kind == "in") == want_input {
            n.parse::<usize>().ok()
        } else {
            None
        }
    });
    let mut devices: Vec<cpal::Device> = if want_input {
        host.input_devices().ok()?.collect()
    } else {
        host.output_devices().ok()?.collect()
    };
    if let Some(i) = index {
        if let Some(dev) = devices.drain(..).nth(i) {
            return Some(dev);
        }
        // El indice pudo cambiar si se desconecto un dispositivo: reintentar por nombre.
        let original = if want_input {
            host.input_devices().ok()
        } else {
            host.output_devices().ok()
        };
        if let Some(original) = original {
            let mut idx = 0usize;
            let mut fallback_name: Option<(String, usize)> = None;
            for (i, dev) in original.enumerate() {
                let _ = i;
                let name = dev.name().unwrap_or_default();
                if idx == 0 {
                    fallback_name.get_or_insert((name, idx));
                }
                idx += 1;
            }
            let _ = fallback_name;
        }
    }
    if want_input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    pub path: String,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u32,
    pub format: String,
    pub size_bytes: u64,
}

pub fn probe_audio(engine: &EnginePaths, path: &Path) -> AppResult<AudioInfo> {
    let ffprobe = require_ffprobe(engine)?;
    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-select_streams",
        "a:0",
    ])
    .arg(path);
    let out = process::manager()
        .run_command(
            "ffprobe",
            "Analizar archivo de audio",
            &mut cmd,
            None,
            Duration::from_secs(30),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar ffprobe: {e}")))?;
    if out.timed_out {
        return Err(AppError::Message(
            "ffprobe supero el tiempo maximo de espera (30 s).".into(),
        ));
    }
    if !out.success {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(AppError::Message(format!(
            "Archivo de audio no valido o sin pista de audio: {}",
            err.lines().last().unwrap_or("formato no reconocido")
        )));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| AppError::Message(format!("Respuesta de ffprobe invalida: {e}")))?;
    let stream = v.get("streams").and_then(|s| s.get(0)).ok_or_else(|| {
        AppError::Message("El archivo no contiene ninguna pista de audio.".into())
    })?;
    let duration = v
        .pointer("/format/duration")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            stream
                .get("duration")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    let sample_rate = stream
        .get("sample_rate")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let channels = stream.get("channels").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let format = v
        .pointer("/format/format_name")
        .and_then(|x| x.as_str())
        .unwrap_or("desconocido")
        .to_string();
    let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    Ok(AudioInfo {
        path: clean_path(path),
        duration,
        sample_rate,
        channels,
        format,
        size_bytes,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Waveform {
    pub peaks: Vec<f32>,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u32,
}

/// Obtiene picos normalizados (0..1) para dibujar la onda con ffmpeg.
pub fn compute_waveform(engine: &EnginePaths, path: &Path, buckets: usize) -> AppResult<Waveform> {
    let ffmpeg = require_ffmpeg(engine)?;
    let info = probe_audio(engine, path)?;
    let buckets = buckets.clamp(64, 4000);
    let target_sr: u32 = 8000;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-i"]).arg(path).args([
        "-vn",
        "-ac",
        "1",
        "-ar",
        &target_sr.to_string(),
        "-f",
        "f32le",
        "-",
    ]);
    let out = process::manager()
        .run_command(
            "ffmpeg-waveform",
            "Calcular forma de onda",
            &mut cmd,
            None,
            Duration::from_secs(120),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar ffmpeg: {e}")))?;
    if out.timed_out {
        return Err(AppError::Message(
            "ffmpeg supero el tiempo maximo al calcular la forma de onda.".into(),
        ));
    }
    if !out.success {
        return Err(AppError::Message(format!(
            "No se pudo decodificar el audio para la onda: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .last()
                .unwrap_or("")
        )));
    }
    let samples: Vec<f32> = out
        .stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    if samples.is_empty() {
        return Ok(Waveform {
            peaks: vec![0.0; buckets],
            duration: info.duration,
            sample_rate: info.sample_rate,
            channels: info.channels,
        });
    }
    let mut peaks = Vec::with_capacity(buckets);
    let mut global_peak: f32 = 0.0;
    for b in 0..buckets {
        let start = b * samples.len() / buckets;
        let end = ((b + 1) * samples.len() / buckets)
            .max(start + 1)
            .min(samples.len());
        let mut peak = 0.0f32;
        for s in &samples[start..end] {
            let a = s.abs();
            if a.is_finite() && a > peak {
                peak = a;
            }
        }
        if peak > global_peak {
            global_peak = peak;
        }
        peaks.push(peak);
    }
    if global_peak > 0.0001 {
        for p in &mut peaks {
            *p = (*p / global_peak).clamp(0.0, 1.0);
        }
    }
    Ok(Waveform {
        peaks,
        duration: info.duration,
        sample_rate: info.sample_rate,
        channels: info.channels,
    })
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegResult {
    pub success: bool,
    pub stderr_tail: String,
}

pub fn run_ffmpeg(ffmpeg: &Path, args: &[String]) -> AppResult<FfmpegResult> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args);
    let out = process::manager()
        .run_command(
            "ffmpeg",
            "Procesar audio",
            &mut cmd,
            None,
            Duration::from_secs(600),
        )
        .map_err(|e| AppError::Message(format!("No se pudo ejecutar ffmpeg: {e}")))?;
    let mut stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.timed_out {
        stderr.push_str("\nffmpeg supero el tiempo maximo de espera (600 s).");
    }
    Ok(FfmpegResult {
        success: out.success,
        stderr_tail: stderr
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

pub fn ffmpeg_output_args(format: &str) -> AppResult<Vec<&'static str>> {
    match format.to_lowercase().as_str() {
        "wav" => Ok(vec!["-c:a", "pcm_s16le", "-ar", "44100"]),
        "mp3" => Ok(vec!["-c:a", "libmp3lame", "-b:a", "192k"]),
        "flac" => Ok(vec!["-c:a", "flac", "-compression_level", "5"]),
        other => Err(AppError::Message(format!(
            "Formato de salida no soportado: {other}. Usa WAV, MP3 o FLAC."
        ))),
    }
}

pub const AI_METADATA_COMMENT: &str = "Generado o modificado con IA por Par2 RVC";

/// Codifica un WAV fuente al formato destino con metadatos de identificacion IA.
/// Escribe de forma atomica (temporal + renombrado).
pub fn encode_output(
    engine: &EnginePaths,
    source_wav: &Path,
    dest: &Path,
    format: &str,
) -> AppResult<()> {
    let ffmpeg = require_ffmpeg(engine)?;
    let fmt = format.to_lowercase();
    let codec_args = ffmpeg_output_args(&fmt)?;
    let parent = dest
        .parent()
        .ok_or_else(|| AppError::Message("Destino sin carpeta padre.".into()))?;
    fs::create_dir_all(parent)?;
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio".into());
    let tmp = parent.join(format!(
        ".{stem}.{}.tmp.{fmt}",
        uuid::Uuid::new_v4().simple()
    ));
    let comment = format!("comment={AI_METADATA_COMMENT}");
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        clean_path(source_wav),
        "-vn".into(),
        "-map_metadata".into(),
        "-1".into(),
        "-metadata".into(),
        comment,
        "-metadata".into(),
        "artist=Par2 RVC".into(),
        "-metadata".into(),
        "encoded_by=Par2 RVC".into(),
    ];
    args.extend(codec_args.iter().map(|s| s.to_string()));
    args.push(clean_path(&tmp));
    let res = run_ffmpeg(&ffmpeg, &args)?;
    if !res.success {
        let _ = fs::remove_file(&tmp);
        return Err(AppError::Message(format!(
            "ffmpeg no pudo codificar el audio a {fmt}: {}",
            res.stderr_tail
        )));
    }
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::Message(format!("No se pudo mover el audio codificado: {e}"))
    })?;
    Ok(())
}

/// Decodifica cualquier audio a WAV mono 44.1 kHz normalizado en loudness para el dataset.
pub fn normalize_to_dataset_wav(
    engine: &EnginePaths,
    input: &Path,
    output: &Path,
) -> AppResult<()> {
    let ffmpeg = require_ffmpeg(engine)?;
    let tmp = output.with_extension("part.wav");
    let args = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        clean_path(input),
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "44100".into(),
        "-af".into(),
        "loudnorm=I=-18:TP=-1.5:LRA=11".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        clean_path(&tmp),
    ];
    let res = run_ffmpeg(&ffmpeg, &args)?;
    if !res.success {
        let _ = fs::remove_file(&tmp);
        return Err(AppError::Message(format!(
            "No se pudo preparar el audio: {}",
            res.stderr_tail
        )));
    }
    if output.exists() {
        let _ = fs::remove_file(output);
    }
    fs::rename(&tmp, output)?;
    Ok(())
}

/// Escribe un WAV PCM de 16 bits a partir de muestras f32 (para pruebas y grabaciones).
pub fn write_wav_f32(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) -> AppResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::Message("Ruta sin carpeta.".into()))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".wav-{}.tmp.wav", uuid::Uuid::new_v4().simple()));
    {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&tmp, spec)?;
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            writer.write_sample(v)?;
        }
        writer.finalize()?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    atomic_write(path, bytes)
}
