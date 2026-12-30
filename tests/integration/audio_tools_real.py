"""Pruebas reales de los motores de separación (Demucs) y reducción de ruido (RNNoise).

Ejecuta `engines/worker/audio_tools_worker.py` con audio real:
- Separación htdemucs 2 pistas con entrada MP3 estéreo y salida WAV.
- Separación htdemucs_6s 6 pistas con entrada WAV mono 16 kHz y salida FLAC.
- Separación htdemucs 4 pistas con entrada WAV estéreo y salida MP3.
- Reducción de ruido estéreo 48 kHz (WAV): duración exacta, progreso real y mejora de SNR
  medible frente a la señal limpia de referencia.
- Reducción de ruido con entrada MP3, intensidad parcial y salida WAV.
- Reducción de ruido con intensidad 0 y salida FLAC (conserva el original).

Uso:
  python tests/integration/audio_tools_real.py --input <wav_con_voz> [--out results.json]
"""
from __future__ import annotations

import argparse
import json
import math
import os
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path

import numpy as np
import soundfile as sf

ROOT = Path(__file__).resolve().parents[2]
PYTHON = ROOT / "engines" / "runtime" / "python" / "python.exe"
WORKER = ROOT / "engines" / "worker" / "audio_tools_worker.py"
FFMPEG = ROOT / "engines" / "runtime" / "bin" / "ffmpeg.exe"
FFPROBE = ROOT / "engines" / "runtime" / "bin" / "ffprobe.exe"
MODELS = ROOT / "engines" / "audio_models"
DEMUCS_DIR = MODELS / "demucs"
RNNOISE = MODELS / "rnnoise" / "bd.rnnn"


def run_worker(config: dict, temp_dir: Path):
    cfg = temp_dir / f"cfg-{config['tool']}-{time.time_ns()}.json"
    cfg.write_text(json.dumps(config, ensure_ascii=False), encoding="utf-8")
    t0 = time.time()
    proc = subprocess.run(
        [str(PYTHON), "-s", "-u", str(WORKER), str(cfg)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=1800,
    )
    elapsed = round(time.time() - t0, 2)
    events = []
    for line in proc.stdout.splitlines():
        line = line.strip()
        if line.startswith("PAR2_AUDIO_EVENT "):
            events.append(json.loads(line[len("PAR2_AUDIO_EVENT "):]))
    return proc, events, elapsed


def assert_progress(events, expect_stage: str):
    prog = [e for e in events if e.get("type") == "progress"]
    assert prog, "No se emitieron eventos de progreso"
    percents = [float(e["percent"]) for e in prog]
    assert all(0.0 <= p <= 100.0 for p in percents), f"Porcentajes fuera de rango: {percents}"
    # El progreso no debe retroceder (salvo cambio de etapa preparatoria).
    main = [float(e["percent"]) for e in prog if e.get("stage") == expect_stage]
    assert main, f"No hay progreso de la etapa {expect_stage}: {[e.get('stage') for e in prog]}"
    assert main == sorted(main), f"Progreso no monotono en {expect_stage}: {main[:10]}"
    assert max(main) >= 99.0, f"El progreso no llego al final en {expect_stage}: {main[-3:]}"
    return {"events": len(prog), "stages": sorted({e.get("stage") for e in prog}), "max": max(percents)}


def check_audio_file(path: Path, *, min_duration: float = 0.5):
    assert path.is_file() and path.stat().st_size > 500, f"Archivo invalido: {path}"
    data, sr = sf.read(str(path), always_2d=True, dtype="float32")
    assert data.shape[0] > 0 and sr > 0, f"Audio vacio: {path}"
    assert np.isfinite(data).all(), f"Audio no finito: {path}"
    peak = float(np.max(np.abs(data)))
    rms = float(np.sqrt(np.mean(data ** 2)))
    assert peak > 1e-4 and rms > 1e-5, f"Audio en silencio: {path} peak={peak} rms={rms}"
    duration = data.shape[0] / float(sr)
    assert duration >= min_duration, f"Duracion inesperada {duration}s en {path}"
    return {"sampleRate": int(sr), "channels": int(data.shape[1]), "frames": int(data.shape[0]), "duration": round(duration, 4), "rms": round(rms, 5), "peak": round(peak, 4)}


def snr_db(clean: np.ndarray, test: np.ndarray) -> float:
    n = min(len(clean), len(test))
    clean = clean[:n].astype(np.float64)
    test = test[:n].astype(np.float64)
    noise = test - clean
    p_sig = float(np.mean(clean ** 2)) + 1e-12
    p_noise = float(np.mean(noise ** 2)) + 1e-12
    return 10.0 * math.log10(p_sig / p_noise)


def resample_ffmpeg(src: Path, dst: Path, sr: int, channels: int):
    subprocess.run(
        [str(FFMPEG), "-y", "-v", "error", "-i", str(src), "-vn", "-ac", str(channels), "-ar", str(sr), "-c:a", "pcm_f32le", str(dst)],
        check=True,
    )


def make_pink_noise(n: int, seed: int) -> np.ndarray:
    rng = np.random.default_rng(seed)
    white = rng.standard_normal(n)
    # Filtro aproximado de ruido rosa (mismos coeficientes usados en pruebas)
    b = [0.049922035, -0.095993537, 0.050612699, -0.004408786]
    a = [1.0, -2.494956002, 2.017265875, -0.522189400]
    from scipy.signal import lfilter

    noise = lfilter(b, a, white)
    return (noise / (np.sqrt(np.mean(noise ** 2)) + 1e-12)).astype(np.float32)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", required=True)
    ap.add_argument("--out", default="test-output/audio-tools-results.json")
    args = ap.parse_args()
    voice_path = Path(args.input)
    if not voice_path.is_file():
        raise SystemExit(f"No existe el audio de entrada: {voice_path}")
    report = {"ok": False, "tests": {}}
    with tempfile.TemporaryDirectory(prefix="par2-audio-tools-") as td:
        tmp = Path(td)
        # Material de prueba
        stereo44 = tmp / "voice-stereo-44k.wav"
        subprocess.run(
            [str(FFMPEG), "-y", "-v", "error", "-i", str(voice_path), "-t", "4", "-vn", "-ac", "2", "-ar", "44100", "-c:a", "pcm_s16le", str(stereo44)],
            check=True,
        )
        stereo_mp3 = tmp / "voice-stereo-44k-4s.mp3"
        subprocess.run(
            [str(FFMPEG), "-y", "-v", "error", "-i", str(stereo44), "-c:a", "libmp3lame", "-q:a", "2", str(stereo_mp3)],
            check=True,
        )
        mono16 = tmp / "voice-mono-16k-2s.wav"
        subprocess.run(
            [str(FFMPEG), "-y", "-v", "error", "-i", str(voice_path), "-t", "2", "-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", str(mono16)],
            check=True,
        )

        # 1) Separación 2 pistas: MP3 estéreo -> WAV
        out1 = tmp / "sep-two"
        proc, events, elapsed = run_worker(
            {
                "tool": "separate",
                "input": str(stereo_mp3),
                "output_dir": str(out1),
                "temp_dir": str(tmp / "job1"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "models_dir": str(DEMUCS_DIR),
                "model": "htdemucs",
                "mode": "two_stems",
                "quality": "fast",
                "format": "wav",
                "base_name": "prueba",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Separacion 2 pistas fallo: {proc.stderr[-800:]}"
        res1 = [e for e in events if e.get("type") == "result"][-1]
        prog1 = assert_progress(events, "separating")
        assert {f["stem"] for f in res1["files"]} == {"vocals", "instrumental"}, res1
        files1 = []
        for f in res1["files"]:
            meta = check_audio_file(Path(f["path"]), min_duration=3.0)
            files1.append({"stem": f["stem"], "label": f["label"], **meta})
        report["tests"]["separation_two_stems_mp3_to_wav"] = {
            "elapsed_s": elapsed, "worker_elapsed_s": res1["elapsedSeconds"], "events": len(events),
            "progress": prog1, "files": files1, "sampleRate": res1["sampleRate"],
        }
        print(f"[sep two] ok {elapsed}s", flush=True)

        # 2) Separación 6 pistas: WAV mono 16k -> FLAC
        out2 = tmp / "sep-six"
        proc, events, elapsed = run_worker(
            {
                "tool": "separate",
                "input": str(mono16),
                "output_dir": str(out2),
                "temp_dir": str(tmp / "job2"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "models_dir": str(DEMUCS_DIR),
                "model": "htdemucs_6s",
                "mode": "six_stems",
                "quality": "fast",
                "format": "flac",
                "base_name": "seis",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Separacion 6 pistas fallo: {proc.stderr[-800:]}"
        res2 = [e for e in events if e.get("type") == "result"][-1]
        prog2 = assert_progress(events, "separating")
        stems2 = {f["stem"] for f in res2["files"]}
        assert stems2 == {"vocals", "drums", "bass", "other", "guitar", "piano"}, stems2
        files2 = []
        for f in res2["files"]:
            meta = check_audio_file(Path(f["path"]), min_duration=1.5)
            assert meta["channels"] == 2 and meta["sampleRate"] == 44100, meta
            files2.append({"stem": f["stem"], "label": f["label"], **meta})
        report["tests"]["separation_six_stems_mono_to_flac"] = {
            "elapsed_s": elapsed, "worker_elapsed_s": res2["elapsedSeconds"], "events": len(events),
            "progress": prog2, "files": files2,
        }
        print(f"[sep six] ok {elapsed}s", flush=True)

        # 3) Separación 4 pistas: WAV estéreo -> MP3
        out3 = tmp / "sep-four"
        proc, events, elapsed = run_worker(
            {
                "tool": "separate",
                "input": str(stereo44),
                "output_dir": str(out3),
                "temp_dir": str(tmp / "job3"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "models_dir": str(DEMUCS_DIR),
                "model": "htdemucs",
                "mode": "four_stems",
                "quality": "fast",
                "format": "mp3",
                "base_name": "cuatro",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Separacion 4 pistas fallo: {proc.stderr[-800:]}"
        res3 = [e for e in events if e.get("type") == "result"][-1]
        prog3 = assert_progress(events, "separating")
        assert {f["stem"] for f in res3["files"]} == {"vocals", "drums", "bass", "other"}, res3
        files3 = []
        for f in res3["files"]:
            assert f["path"].lower().endswith(".mp3")
            meta = check_audio_file(Path(f["path"]), min_duration=3.0)
            files3.append({"stem": f["stem"], "label": f["label"], **meta})
        report["tests"]["separation_four_stems_wav_to_mp3"] = {
            "elapsed_s": elapsed, "worker_elapsed_s": res3["elapsedSeconds"], "events": len(events),
            "progress": prog3, "files": files3,
        }
        print(f"[sep four] ok {elapsed}s", flush=True)

        # 4) Reducción de ruido estéreo 48 kHz con referencia limpia y métrica SNR
        sr = 48000
        clean_wav = tmp / "clean-48k-stereo.wav"
        resample_ffmpeg(voice_path, clean_wav, sr, 2)
        clean, _ = sf.read(str(clean_wav), always_2d=True, dtype="float32")
        noise = make_pink_noise(clean.shape[0], 1234)
        noisy = np.stack([clean[:, 0] + 0.06 * noise, clean[:, 1] + 0.06 * noise], axis=1)
        noisy = np.clip(noisy, -1.0, 1.0).astype(np.float32)
        noisy_in = tmp / "voice-noisy-48k-stereo.wav"
        sf.write(str(noisy_in), noisy, sr, subtype="FLOAT")
        out4 = tmp / "denoise-full"
        proc, events, elapsed = run_worker(
            {
                "tool": "denoise",
                "input": str(noisy_in),
                "output_dir": str(out4),
                "temp_dir": str(tmp / "job4"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "model_path": str(RNNOISE),
                "method": "rnnoise",
                "intensity": 100,
                "format": "wav",
                "base_name": "voz",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Reduccion de ruido fallo: {proc.stderr[-800:]}"
        res4 = [e for e in events if e.get("type") == "result"][-1]
        prog4 = assert_progress(events, "denoising")
        clean_out, out_sr = sf.read(res4["outputPath"], always_2d=True, dtype="float32")
        assert clean_out.shape == clean.shape and out_sr == sr, (clean_out.shape, clean.shape, out_sr)
        assert np.isfinite(clean_out).all()
        snr_before = snr_db(clean, noisy)
        snr_after = snr_db(clean, clean_out)
        assert snr_after > snr_before + 1.0, f"RNNoise no mejoro el SNR: {snr_before} -> {snr_after}"
        report["tests"]["denoise_stereo_48k"] = {
            "elapsed_s": elapsed, "worker_elapsed_s": res4["elapsedSeconds"], "events": len(events),
            "progress": prog4, "snr_before_db": round(snr_before, 2), "snr_after_db": round(snr_after, 2),
            "frames": int(clean_out.shape[0]), "channels": int(clean_out.shape[1]), "sampleRate": out_sr,
            "output": res4["outputPath"], "size": res4["size"],
        }
        print(f"[denoise 100%] ok {elapsed}s SNR {snr_before:.2f}->{snr_after:.2f} dB", flush=True)

        # 5) Reducción de ruido con entrada MP3, intensidad 40 y salida WAV (estéreo 44.1k)
        clean44 = tmp / "clean-44k-stereo.wav"
        resample_ffmpeg(voice_path, clean44, 44100, 2)
        c44, _ = sf.read(str(clean44), always_2d=True, dtype="float32")
        noise44 = make_pink_noise(c44.shape[0], 77)
        n44 = np.stack([c44[:, 0] + 0.05 * noise44, c44[:, 1] + 0.05 * noise44], axis=1)
        noisy44 = tmp / "noisy-44k-stereo.wav"
        sf.write(str(noisy44), np.clip(n44, -1, 1).astype(np.float32), 44100, subtype="FLOAT")
        noisy44_mp3 = tmp / "noisy-44k-stereo.mp3"
        subprocess.run(
            [str(FFMPEG), "-y", "-v", "error", "-i", str(noisy44), "-c:a", "libmp3lame", "-q:a", "2", str(noisy44_mp3)],
            check=True,
        )
        out5 = tmp / "denoise-40"
        proc, events, elapsed = run_worker(
            {
                "tool": "denoise",
                "input": str(noisy44_mp3),
                "output_dir": str(out5),
                "temp_dir": str(tmp / "job5"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "model_path": str(RNNOISE),
                "method": "rnnoise",
                "intensity": 40,
                "format": "wav",
                "base_name": "voz",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Reduccion 40% fallo: {proc.stderr[-800:]}"
        res5 = [e for e in events if e.get("type") == "result"][-1]
        prog5 = assert_progress(events, "denoising")
        mix44, sr5 = sf.read(res5["outputPath"], always_2d=True, dtype="float32")
        assert sr5 == 44100 and mix44.shape == c44.shape, (sr5, mix44.shape, c44.shape)
        assert np.isfinite(mix44).all()
        report["tests"]["denoise_mp3_partial_wav"] = {
            "elapsed_s": elapsed, "worker_elapsed_s": res5["elapsedSeconds"], "events": len(events),
            "progress": prog5, "intensity": res5["intensity"], "frames": int(mix44.shape[0]),
            "channels": int(mix44.shape[1]), "sampleRate": sr5, "output": res5["outputPath"],
        }
        print(f"[denoise 40% mp3] ok {elapsed}s", flush=True)

        # 6) Intensidad 0 y salida FLAC: debe conservar la señal original y la duración
        out6 = tmp / "denoise-zero"
        mono_src = tmp / "voice-mono-44k.wav"
        subprocess.run(
            [str(FFMPEG), "-y", "-v", "error", "-i", str(voice_path), "-t", "2", "-vn", "-ac", "1", "-ar", "44100", "-c:a", "pcm_s16le", str(mono_src)],
            check=True,
        )
        proc, events, elapsed = run_worker(
            {
                "tool": "denoise",
                "input": str(mono_src),
                "output_dir": str(out6),
                "temp_dir": str(tmp / "job6"),
                "ffmpeg": str(FFMPEG),
                "ffprobe": str(FFPROBE),
                "model_path": str(RNNOISE),
                "method": "rnnoise",
                "intensity": 0,
                "format": "flac",
                "base_name": "voz",
            },
            tmp,
        )
        assert proc.returncode == 0, f"Reduccion 0% fallo: {proc.stderr[-800:]}"
        res6 = [e for e in events if e.get("type") == "result"][-1]
        orig6, sr6a = sf.read(str(mono_src), always_2d=True, dtype="float32")
        out6a, sr6b = sf.read(res6["outputPath"], always_2d=True, dtype="float32")
        assert sr6a == sr6b == 44100 and orig6.shape == out6a.shape, (orig6.shape, out6a.shape)
        corr = float(np.corrcoef(orig6[:, 0], out6a[:, 0])[0, 1])
        assert corr > 0.999, f"Intensidad 0 altero la señal: corr={corr}"
        assert res6["outputPath"].lower().endswith(".flac")
        report["tests"]["denoise_zero_intensity_flac_mono"] = {
            "elapsed_s": elapsed, "correlation": round(corr, 5), "frames": int(out6a.shape[0]),
            "channels": int(out6a.shape[1]), "sampleRate": sr6b, "output": res6["outputPath"],
        }
        print(f"[denoise 0% flac mono] ok {elapsed}s corr={corr:.5f}", flush=True)

    report["ok"] = True
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({"ok": True, "tests": list(report["tests"].keys()), "out": str(out_path)}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
