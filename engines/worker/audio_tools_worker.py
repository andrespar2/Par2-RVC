"""Worker de herramientas de audio de Par2 RVC (separación de pistas y reducción de ruido).

Motores open source integrados (sin algoritmos propios):
- Separación: **Demucs 4.1.0** (MIT, Facebook Research / Meta), modelos `htdemucs`
  (4 fuentes) y `htdemucs_6s` (6 fuentes: añade guitarra y piano). Los pesos se cargan
  desde `engines/audio_models/demucs` (incluidos en el paquete portable).
- Reducción de ruido: **RNNoise** (BSD-3, Xiph/Mozilla) mediante el filtro `arnndn`
  del ffmpeg incluido en el runtime, con el modelo `bd.rnnn` (rnnoise-models) y mezcla
  seco/húmedo ajustable como intensidad.

Arquitectura: Rust lanza este worker con un JSON de configuración y lee eventos
estructurados de stdout:
  PAR2_AUDIO_EVENT {"type":"progress"|"result"|"error", ...}
Los logs de librerías van a stderr. El progreso es real: en separación se calcula con
los bloques que Demucs confirma como terminados (`state == "end"` de su callback); en
reducción de ruido se calcula con el tiempo de audio realmente procesado que ffmpeg
informa por `-progress` (`out_time_us` / duración).

Uso:
  python audio_tools_worker.py <config.json>
"""
from __future__ import annotations

import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

import numpy as np
import soundfile as sf

WORKER_VERSION = "1.0.0"
RNNOISE_DELAY_SAMPLES = 479  # Retardo de lookahead del filtro arnndn a 48 kHz (medido)
DEMUCS_SR = 44100
DEMUCS_CHANNELS = 2
DEMUCS_MODEL_FILES = {
    "htdemucs": {
        "weights": "955717e8-8726e21a.th",
        "yaml": "htdemucs.yaml",
        "sources": ["drums", "bass", "other", "vocals"],
    },
    "htdemucs_6s": {
        "weights": "5c90dfd2-34c22ccb.th",
        "yaml": "htdemucs_6s.yaml",
        "sources": ["drums", "bass", "other", "vocals", "guitar", "piano"],
    },
}
STEM_LABELS = {
    "vocals": "Voz",
    "instrumental": "Instrumental",
    "drums": "Batería",
    "bass": "Bajo",
    "other": "Otros",
    "guitar": "Guitarra",
    "piano": "Piano",
}
QUALITY_SHIFTS = {"fast": 0, "standard": 1, "high": 2}
FORMAT_EXT = {"wav": "wav", "flac": "flac", "mp3": "mp3"}
SUPPORTED_FORMATS = tuple(FORMAT_EXT.keys())


def emit(event: dict):
    """Escribe un evento estructurado que Rust interpreta (solo stdout del protocolo)."""
    payload = json.dumps(event, ensure_ascii=False)
    sys.__stdout__.write(f"PAR2_AUDIO_EVENT {payload}\n")
    sys.__stdout__.flush()


def emit_progress(stage: str, percent: float, message: str, **extra):
    event = {
        "type": "progress",
        "stage": stage,
        "percent": round(max(0.0, min(100.0, float(percent))), 2),
        "message": message,
    }
    event.update(extra)
    emit(event)


def clamp_intensity(value) -> int:
    try:
        parsed = float(value)
    except Exception:
        parsed = 100.0
    if not math.isfinite(parsed):
        parsed = 100.0
    return int(round(max(0.0, min(100.0, parsed))))


def unique_output_path(path: Path) -> Path:
    """Evita sobrescribir resultados existentes añadiendo un sufijo numérico."""
    if not path.exists():
        return path
    stem = path.stem
    suffix = path.suffix
    index = 2
    while True:
        candidate = path.with_name(f"{stem}_{index}{suffix}")
        if not candidate.exists():
            return candidate
        index += 1


def cli_intensity_weights(intensity: int) -> tuple[str, str]:
    """Devuelve pesos secos/húmedos (suman 1) para `amix` a partir de intensidad 0..100."""
    value = clamp_intensity(intensity)
    wet = value / 100.0
    dry = 1.0 - wet
    return f"{dry:.3f}", f"{wet:.3f}"


def denoise_filter_graph(
    channels: int,
    orig_sr: int,
    frames: int,
    model_name: str,
    intensity: int,
) -> str:
    """Construye el grafo de filtros de FFmpeg para RNNoise y devuelve la etiqueta `[out]`.

    - Remuestrea a 48 kHz (frecuencia de RNNoise), procesa cada canal mono con `arnndn`.
    - Mezcla seco (retardado 479 muestras para alinear con el lookahead de arnndn) y húmedo
      según la intensidad.
    - Recorta al número exacto de muestras original (conserva duración) y remuestrea a la
      frecuencia original.
    """
    if channels not in (1, 2):
        raise ValueError(f"Canales no soportados para reducción de ruido: {channels}")
    if orig_sr <= 0 or frames <= 0:
        raise ValueError("Audio de entrada sin muestras válidas.")
    model = model_name.replace("\\", "/").replace(":", "\\:").replace("'", "\\'")
    dry_w, wet_w = cli_intensity_weights(intensity)
    n48 = max(1, int(round(frames * 48000.0 / float(orig_sr))))
    end48 = RNNOISE_DELAY_SAMPLES + n48
    if channels == 1:
        return (
            f"[0:a]aresample=48000,asplit=2[d][w];"
            f"[d]adelay={RNNOISE_DELAY_SAMPLES}S[dd];"
            f"[w]arnndn=m={model}[wet];"
            f"[dd][wet]amix=inputs=2:duration=longest:weights='{dry_w} {wet_w}',"
            f"apad=pad_len=1024,atrim=start_sample={RNNOISE_DELAY_SAMPLES}:end_sample={end48},"
            f"aresample={int(orig_sr)},apad=pad_len=64,atrim=end_sample={int(frames)}[out]"
        )
    return (
        "[0:a]aresample=48000,channelsplit=channel_layout=stereo[l][r];"
        "[l]asplit=2[ld][lw];[r]asplit=2[rd][rw];"
        f"[ld]adelay={RNNOISE_DELAY_SAMPLES}S[ldd];[rd]adelay={RNNOISE_DELAY_SAMPLES}S[rdd];"
        f"[lw]arnndn=m={model}[lwet];[rw]arnndn=m={model}[rwet];"
        f"[ldd][lwet]amix=inputs=2:duration=longest:weights='{dry_w} {wet_w}'[lm];"
        f"[rdd][rwet]amix=inputs=2:duration=longest:weights='{dry_w} {wet_w}'[rm];"
        "[lm][rm]join=inputs=2:channel_layout=stereo,"
        f"apad=pad_len=1024,atrim=start_sample={RNNOISE_DELAY_SAMPLES}:end_sample={end48},"
        f"aresample={int(orig_sr)},apad=pad_len=64,atrim=end_sample={int(frames)}[out]"
    )


def codec_args(fmt: str) -> list[str]:
    fmt = fmt.lower()
    if fmt == "wav":
        return ["-c:a", "pcm_s16le"]
    if fmt == "flac":
        return ["-c:a", "flac", "-compression_level", "5"]
    if fmt == "mp3":
        return ["-c:a", "libmp3lame", "-q:a", "2"]
    raise ValueError(f"Formato de salida no soportado: {fmt}")


def run_ffmpeg(ffmpeg: str, args: list[str], log_path: Path) -> str:
    """Ejecuta ffmpeg capturando stderr en archivo; devuelve la cola de error si falla."""
    with open(log_path, "w", encoding="utf-8", errors="replace") as log_file:
        proc = subprocess.run(
            [ffmpeg, "-hide_banner", "-nostdin", "-y", "-v", "error", *args],
            stdout=subprocess.DEVNULL,
            stderr=log_file,
            stdin=subprocess.DEVNULL,
        )
    if proc.returncode != 0:
        return _tail(log_path)
    return ""


def _tail(path: Path, limit: int = 1200) -> str:
    try:
        text = path.read_text(encoding="utf-8", errors="replace").strip()
    except Exception:
        return ""
    return text[-limit:]


def run_ffmpeg_with_progress(
    ffmpeg: str,
    args: list[str],
    log_path: Path,
    duration_s: float,
    stage: str,
    message: str,
    cwd: Path | None = None,
):
    """Ejecuta ffmpeg con `-progress pipe:1` y emite progreso real por tiempo procesado."""
    cmd = [
        ffmpeg,
        "-hide_banner",
        "-nostdin",
        "-y",
        "-v",
        "error",
        "-progress",
        "pipe:1",
        "-nostats",
        *args,
    ]
    last_percent = -1.0
    with open(log_path, "w", encoding="utf-8", errors="replace") as log_file:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=log_file,
            stdin=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
            cwd=str(cwd) if cwd is not None else None,
        )
        assert proc.stdout is not None
        try:
            for line in proc.stdout:
                line = line.strip()
                if "=" not in line:
                    continue
                key, value = line.split("=", 1)
                if key in ("out_time_us", "out_time_ms"):
                    try:
                        processed_us = float(value)
                    except ValueError:
                        continue
                    if processed_us < 0:
                        continue
                    ratio = min(1.0, processed_us / 1_000_000.0 / max(duration_s, 1e-6))
                    percent = ratio * 100.0
                    if percent - last_percent >= 0.25 or percent >= 100.0:
                        last_percent = percent
                        emit_progress(
                            stage,
                            percent,
                            f"{message} ({int(round(ratio * 100))} %)",
                            processed_seconds=round(ratio * duration_s, 2),
                            total_seconds=round(duration_s, 2),
                        )
        finally:
            proc.stdout.close()
        code = proc.wait()
    if code != 0:
        detail = _tail(log_path)
        raise RuntimeError(f"ffmpeg fallo ({code}): {detail or 'error desconocido'}")
    if last_percent < 100.0:
        emit_progress(
            stage,
            100.0,
            message,
            processed_seconds=round(duration_s, 2),
            total_seconds=round(duration_s, 2),
        )


def probe_audio_stream(ffprobe: str, input_path: Path) -> dict:
    cmd = [
        ffprobe,
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=sample_rate,channels,codec_name",
        "-of",
        "json",
        str(input_path),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0:
        raise RuntimeError(f"No se pudo leer el audio de entrada: {proc.stderr.strip() or 'ffprobe fallo'}")
    try:
        data = json.loads(proc.stdout or "{}")
    except Exception as exc:
        raise RuntimeError(f"Respuesta invalida de ffprobe: {exc}") from exc
    streams = data.get("streams") or []
    if not streams:
        raise RuntimeError("El archivo no contiene ninguna pista de audio.")
    stream = streams[0]
    return {
        "sample_rate": int(stream.get("sample_rate") or 0),
        "channels": int(stream.get("channels") or 0),
        "codec": str(stream.get("codec_name") or ""),
    }


def denoise_config(config: dict) -> dict:
    input_path = Path(config["input"])
    if not input_path.is_file():
        raise FileNotFoundError(f"No existe el archivo de entrada: {input_path}")
    ffmpeg = str(config["ffmpeg"])
    ffprobe = str(config["ffprobe"])
    temp_dir = Path(config["temp_dir"])
    output_dir = Path(config["output_dir"])
    output_dir.mkdir(parents=True, exist_ok=True)
    fmt = str(config.get("format", "wav")).lower()
    if fmt not in SUPPORTED_FORMATS:
        raise ValueError(f"Formato no soportado: {fmt} (usa wav, flac o mp3)")
    model_path = Path(config["model_path"])
    if not model_path.is_file():
        raise FileNotFoundError(
            f"No se encontro el modelo RNNoise: {model_path}. Ejecuta scripts/download_audio_models.ps1."
        )
    intensity = clamp_intensity(config.get("intensity", 100))
    base_name = str(config.get("base_name") or input_path.stem)
    return {
        "input": input_path,
        "ffmpeg": ffmpeg,
        "ffprobe": ffprobe,
        "temp_dir": temp_dir,
        "output_dir": output_dir,
        "format": fmt,
        "model_path": model_path,
        "intensity": intensity,
        "base_name": base_name,
    }


def run_denoise(config: dict):
    t0 = time.perf_counter()
    c = denoise_config(config)
    input_path: Path = c["input"]
    ffmpeg: str = c["ffmpeg"]
    ffprobe: str = c["ffprobe"]
    temp_dir: Path = c["temp_dir"]
    output_dir: Path = c["output_dir"]
    fmt: str = c["format"]
    model_path: Path = c["model_path"]
    intensity: int = c["intensity"]
    temp_dir.mkdir(parents=True, exist_ok=True)

    emit_progress("preparing", 0.0, "Analizando el archivo de entrada...")
    probe = probe_audio_stream(ffprobe, input_path)
    src_channels = probe["channels"] or 1
    out_channels = src_channels if src_channels in (1, 2) else 2

    decoded = temp_dir / "denoise-input.wav"
    err = run_ffmpeg(
        ffmpeg,
        [
            "-i",
            str(input_path),
            "-vn",
            "-map",
            "0:a:0",
            "-ac",
            str(out_channels),
            "-c:a",
            "pcm_f32le",
            str(decoded),
        ],
        temp_dir / "decode.log",
    )
    if err:
        raise RuntimeError(f"No se pudo decodificar el audio de entrada: {err}")
    info = sf.info(str(decoded))
    frames = int(info.frames)
    sr = int(info.samplerate)
    channels = int(info.channels)
    if frames <= 0 or sr <= 0:
        raise RuntimeError("El archivo de entrada no contiene audio util.")
    duration = frames / float(sr)
    emit_progress(
        "preparing",
        100.0,
        "Audio preparado para el procesamiento",
        processed_seconds=round(duration, 2),
        total_seconds=round(duration, 2),
    )

    final_path = unique_output_path(output_dir / f"{c['base_name']}_sin_ruido.{FORMAT_EXT[fmt]}")
    codec = codec_args(fmt)
    if intensity <= 0:
        # Intensidad 0: se conserva el audio original sin pasar por RNNoise.
        err = run_ffmpeg(
            ffmpeg,
            ["-i", str(decoded), "-map", "0:a:0", *codec, str(final_path)],
            temp_dir / "encode.log",
        )
        if err:
            raise RuntimeError(f"No se pudo exportar el audio: {err}")
    else:
        graph = denoise_filter_graph(channels, sr, frames, model_path.name, intensity)
        run_ffmpeg_with_progress(
            ffmpeg,
            [
                "-i",
                str(decoded),
                "-filter_complex",
                graph,
                "-map",
                "[out]",
                *codec,
                str(final_path),
            ],
            temp_dir / "denoise.log",
            duration,
            "denoising",
            "Reduciendo ruido con RNNoise",
            cwd=model_path.parent,
        )
    if not final_path.is_file() or final_path.stat().st_size <= 0:
        raise RuntimeError("El archivo de salida no se genero correctamente.")
    elapsed = round(time.perf_counter() - t0, 2)
    emit_progress(
        "completed",
        100.0,
        "Reducción de ruido completada",
        processed_seconds=round(duration, 2),
        total_seconds=round(duration, 2),
    )
    result = {
        "type": "result",
        "tool": "denoise",
        "engine": "RNNoise (arnndn, FFmpeg)",
        "engineVersion": "RNNoise bd.rnnn 2018-08-30",
        "method": "rnnoise",
        "model": model_path.name,
        "input": str(input_path),
        "outputPath": str(final_path.resolve()),
        "outputDir": str(output_dir.resolve()),
        "format": fmt,
        "intensity": intensity,
        "duration": round(duration, 6),
        "sampleRate": sr,
        "channels": channels,
        "elapsedSeconds": elapsed,
        "size": final_path.stat().st_size,
    }
    return result


def separation_spec(model_name: str, mode: str) -> list[tuple[str, str]]:
    """Devuelve las pistas (clave, etiqueta) que se guardan para el modelo y modo elegidos."""
    if model_name not in DEMUCS_MODEL_FILES:
        raise ValueError(f"Modelo de separación no disponible: {model_name}")
    sources = DEMUCS_MODEL_FILES[model_name]["sources"]
    if mode == "two_stems":
        return [("vocals", STEM_LABELS["vocals"]), ("instrumental", STEM_LABELS["instrumental"])]
    if mode == "four_stems":
        return [
            ("vocals", STEM_LABELS["vocals"]),
            ("drums", STEM_LABELS["drums"]),
            ("bass", STEM_LABELS["bass"]),
            ("other", STEM_LABELS["other"]),
        ]
    if mode == "six_stems":
        if "guitar" not in sources or "piano" not in sources:
            raise ValueError(
                f"El modelo {model_name} no soporta 6 pistas. Usa htdemucs_6s o el modo de 2/4 pistas."
            )
        return [
            ("vocals", STEM_LABELS["vocals"]),
            ("drums", STEM_LABELS["drums"]),
            ("bass", STEM_LABELS["bass"]),
            ("other", STEM_LABELS["other"]),
            ("guitar", STEM_LABELS["guitar"]),
            ("piano", STEM_LABELS["piano"]),
        ]
    raise ValueError(f"Modo de separación no soportado: {mode}")


def build_stem_tensors(stems: dict, sources: list[str], mode: str) -> dict[str, np.ndarray]:
    """Combina las fuentes de Demucs en las pistas solicitadas (voz/instrumental/4/6)."""
    def arr(name: str) -> np.ndarray:
        if name not in stems:
            raise RuntimeError(f"Demucs no devolvió la fuente esperada: {name}")
        return stems[name].detach().cpu().float().numpy()

    if mode == "two_stems":
        vocals = arr("vocals")
        others = [arr(s) for s in sources if s != "vocals"]
        instrumental = others[0].copy()
        for item in others[1:]:
            instrumental += item
        return {"vocals": vocals, "instrumental": instrumental}
    if mode == "four_stems":
        out = {
            "vocals": arr("vocals"),
            "drums": arr("drums"),
            "bass": arr("bass"),
            "other": arr("other"),
        }
        # En el modelo de 6 fuentes, guitarra y piano forman parte de «Otros» en el modo de 4.
        for extra in ("guitar", "piano"):
            if extra in sources:
                out["other"] = out["other"] + arr(extra)
        return out
    if mode == "six_stems":
        return {name: arr(name) for name in ("vocals", "drums", "bass", "other", "guitar", "piano")}
    raise ValueError(f"Modo de separación no soportado: {mode}")


def separation_config(config: dict) -> dict:
    input_path = Path(config["input"])
    if not input_path.is_file():
        raise FileNotFoundError(f"No existe el archivo de entrada: {input_path}")
    ffmpeg = str(config["ffmpeg"])
    ffprobe = str(config["ffprobe"])
    temp_dir = Path(config["temp_dir"])
    output_dir = Path(config["output_dir"])
    output_dir.mkdir(parents=True, exist_ok=True)
    models_dir = Path(config["models_dir"])
    model = str(config.get("model", "htdemucs"))
    if model not in DEMUCS_MODEL_FILES:
        raise ValueError(f"Modelo de separación no disponible: {model}")
    mode = str(config.get("mode", "four_stems"))
    separation_spec(model, mode)
    quality = str(config.get("quality", "standard")).lower()
    if quality not in QUALITY_SHIFTS:
        raise ValueError(f"Calidad no soportada: {quality} (fast, standard o high)")
    fmt = str(config.get("format", "wav")).lower()
    if fmt not in SUPPORTED_FORMATS:
        raise ValueError(f"Formato no soportado: {fmt} (usa wav, flac o mp3)")
    spec = DEMUCS_MODEL_FILES[model]
    weights = models_dir / spec["weights"]
    yaml_file = models_dir / spec["yaml"]
    if not weights.is_file() or not yaml_file.is_file():
        raise FileNotFoundError(
            f"Faltan los pesos de Demucs para {model} en {models_dir}. "
            "Ejecuta scripts/download_audio_models.ps1 o usa el paquete portable completo."
        )
    base_name = str(config.get("base_name") or input_path.stem)
    return {
        "input": input_path,
        "ffmpeg": ffmpeg,
        "ffprobe": ffprobe,
        "temp_dir": temp_dir,
        "output_dir": output_dir,
        "models_dir": models_dir,
        "model": model,
        "mode": mode,
        "quality": quality,
        "format": fmt,
        "base_name": base_name,
    }


def run_separation(config: dict):
    t0 = time.perf_counter()
    c = separation_config(config)
    input_path: Path = c["input"]
    ffmpeg: str = c["ffmpeg"]
    temp_dir: Path = c["temp_dir"]
    output_dir: Path = c["output_dir"]
    models_dir: Path = c["models_dir"]
    model_name: str = c["model"]
    mode: str = c["mode"]
    quality: str = c["quality"]
    fmt: str = c["format"]
    temp_dir.mkdir(parents=True, exist_ok=True)

    emit_progress("preparing", 0.0, "Preparando audio de entrada...")
    decoded = temp_dir / "separation-input.wav"
    err = run_ffmpeg(
        ffmpeg,
        [
            "-i",
            str(input_path),
            "-vn",
            "-map",
            "0:a:0",
            "-ac",
            str(DEMUCS_CHANNELS),
            "-ar",
            str(DEMUCS_SR),
            "-c:a",
            "pcm_f32le",
            str(decoded),
        ],
        temp_dir / "decode.log",
    )
    if err:
        raise RuntimeError(f"No se pudo decodificar el audio de entrada: {err}")
    wav, sr = sf.read(str(decoded), always_2d=True, dtype="float32")
    if wav.shape[0] <= 0:
        raise RuntimeError("El archivo de entrada no contiene audio util.")
    duration = float(wav.shape[0]) / float(sr)
    emit_progress(
        "preparing",
        100.0,
        "Audio preparado (44,1 kHz estéreo)",
        processed_seconds=round(duration, 2),
        total_seconds=round(duration, 2),
    )

    try:
        import torch
        from demucs.api import Separator
    except Exception as exc:
        raise RuntimeError(
            f"Demucs no esta disponible en el runtime privado ({type(exc).__name__}: {exc}). "
            "Ejecuta scripts/setup_engine.ps1 o usa el paquete portable completo."
        ) from exc
    try:
        torch.set_num_threads(max(1, min(4, os.cpu_count() or 1)))
    except Exception:
        pass

    shifts = QUALITY_SHIFTS[quality]
    overlap = 0.25
    progress_state = {"completed": 0, "total": None, "last_pct": -1.0}

    def callback(info: dict):
        if info.get("state") != "end":
            return
        progress_state["completed"] += 1
        if progress_state["total"] is None:
            # Mismo calculo de bloques que demucs.apply.apply_model.
            audio_length = int(info.get("audio_length") or wav.shape[0])
            models = max(1, int(info.get("models") or 1))
            seg = getattr(separator, "segment", None) or 7.8
            try:
                segment_length = int(sr * float(seg))
                stride = max(1, int((1.0 - overlap) * segment_length))
                segments = max(1, int(math.ceil(audio_length / float(stride))))
                progress_state["total"] = max(1, models * max(1, shifts) * segments)
            except Exception:
                progress_state["total"] = max(1, progress_state["completed"])
        total = max(1, int(progress_state["total"]))
        completed = min(total, int(progress_state["completed"]))
        pct = completed / float(total) * 100.0
        if pct - progress_state["last_pct"] < 0.1 and completed < total:
            return
        progress_state["last_pct"] = pct
        emit_progress(
            "separating",
            pct,
            f"Separando pistas con Demucs ({completed}/{total} bloques)",
            processed_seconds=round(duration * completed / total, 2),
            total_seconds=round(duration, 2),
            block=completed,
            total_blocks=total,
        )

    emit_progress("loading", 0.0, f"Cargando modelo Demucs {model_name}...")
    separator = Separator(
        model=model_name,
        repo=models_dir,
        device="cpu",
        shifts=shifts,
        overlap=overlap,
        progress=False,
        callback=callback,
    )
    # `segment` real del modelo para calcular el total de bloques con exactitud.
    try:
        bag = separator.model
        first = getattr(bag, "models", [None])[0]
        if first is None and hasattr(bag, "segment"):
            first = bag
        seg_value = getattr(first, "segment", None)
        if seg_value:
            separator.segment = float(seg_value)  # type: ignore[attr-defined]
    except Exception:
        pass
    emit_progress(
        "separating",
        0.0,
        f"Separando pistas con Demucs {model_name}...",
        total_seconds=round(duration, 2),
        processed_seconds=0.0,
    )
    tensor = torch.from_numpy(np.ascontiguousarray(wav.T))
    _, stems = separator.separate_tensor(tensor, sr=sr)
    del tensor
    sources = list(DEMUCS_MODEL_FILES[model_name]["sources"])
    selected = build_stem_tensors(stems, sources, mode)
    del stems

    emit_progress("saving", 100.0, "Guardando pistas separadas...", total_seconds=round(duration, 2), processed_seconds=round(duration, 2))
    spec = separation_spec(model_name, mode)
    codec = codec_args(fmt)
    files = []
    for stem_key, label in spec:
        if stem_key not in selected:
            raise RuntimeError(f"No se genero la pista solicitada: {stem_key}")
        audio = np.ascontiguousarray(selected[stem_key])
        if audio.ndim != 2 or audio.shape[0] != DEMUCS_CHANNELS:
            raise RuntimeError(f"Forma inesperada de la pista {stem_key}: {audio.shape}")
        temp_stem = temp_dir / f"stem-{stem_key}.wav"
        sf.write(str(temp_stem), audio.T, sr, subtype="FLOAT")
        final_path = unique_output_path(output_dir / f"{c['base_name']}_{stem_key}.{FORMAT_EXT[fmt]}")
        err = run_ffmpeg(
            ffmpeg,
            ["-i", str(temp_stem), "-map", "0:a:0", *codec, str(final_path)],
            temp_dir / f"encode-{stem_key}.log",
        )
        if err:
            raise RuntimeError(f"No se pudo exportar la pista {stem_key}: {err}")
        files.append(
            {
                "stem": stem_key,
                "label": label,
                "path": str(final_path.resolve()),
                "size": final_path.stat().st_size,
                "duration": round(duration, 6),
            }
        )
        temp_stem.unlink(missing_ok=True)
    del selected
    elapsed = round(time.perf_counter() - t0, 2)
    emit_progress(
        "completed",
        100.0,
        "Separación completada",
        processed_seconds=round(duration, 2),
        total_seconds=round(duration, 2),
    )
    return {
        "type": "result",
        "tool": "separate",
        "engine": "Demucs",
        "engineVersion": "4.1.0",
        "model": model_name,
        "mode": mode,
        "quality": quality,
        "format": fmt,
        "input": str(input_path),
        "outputDir": str(output_dir.resolve()),
        "sampleRate": int(sr),
        "duration": round(duration, 6),
        "elapsedSeconds": elapsed,
        "files": files,
    }


def run_config_file(config_path: Path) -> dict:
    config = json.loads(config_path.read_text(encoding="utf-8"))
    tool = str(config.get("tool") or "").lower()
    if tool == "separate":
        return run_separation(config)
    if tool == "denoise":
        return run_denoise(config)
    raise ValueError(f"Herramienta de audio desconocida: {tool or '(vacia)'}")


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("Uso: audio_tools_worker.py <config.json>", file=sys.stderr)
        return 2
    config_path = Path(argv[1])
    try:
        if not config_path.is_file():
            raise FileNotFoundError(f"No existe la configuracion del trabajo: {config_path}")
        result = run_config_file(config_path)
        emit(result)
        return 0
    except Exception as exc:
        traceback.print_exc()
        emit(
            {
                "type": "error",
                "message": f"{type(exc).__name__}: {exc}",
            }
        )
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
