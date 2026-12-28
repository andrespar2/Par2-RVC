"""Worker de conversion de voz RVC en tiempo real para Par2 RVC.

Arquitectura: Rust captura el microfono con CPAL, remuestrea a 16 kHz con Rubato
y envia bloques PCM f32 por TCP loopback. Este proceso ejecuta el pipeline
streaming oficial de RVC (HuBERT + AstraF0 + sintetizador + indice FAISS + SOLA
con crossfade por vocoder de fase) y devuelve bloques PCM f32 a la frecuencia del
modelo. Rust los remuestrea a la salida y los reproduce (altavoces o dispositivo
virtual como VB-CABLE).

Protocolo TCP: cabecera [tipo u8][longitud u32 LE] + payload.
  tipo 1 = JSON de control/estado (load, stop, feedback, stats, reconfigured, ...)
  tipo 2 = audio de entrada f32le mono 16 kHz SIN secuencia (compatibilidad)
  tipo 3 = audio convertido f32le mono a tgt_sr SIN secuencia (compatibilidad)
  tipo 4 = audio de entrada: [seq u64 LE][f32le mono 16 kHz]
  tipo 5 = audio convertido: [seq u64 LE][f32le mono a tgt_sr]
Cada bloque con secuencia se procesa y devuelve una sola vez; secuencias repetidas
o antiguas se ignoran y se contabilizan (nunca se reprocesan).

Parte del crossfade y del ajuste automatico de bloque/pitch esta adaptada de
Applio (MIT License, Copyright (c) 2026 AI Hispano,
https://github.com/IAHispano/Applio): `phase_vocoder` con alineacion SOLA,
drenaje de cola en silencio, bloque automatico y umbral de F0 propuesto (155 Hz).
El codigo adaptado es propio y se atribuye en `THIRD_PARTY_NOTICES.md`.
"""
from __future__ import annotations

import json
import math
import os
import socket
import struct
import sys
import time
import traceback
from collections import deque
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parent
ENGINE_DIR = WORKER_DIR.parent
RVC_DIR = ENGINE_DIR / "rvc"
WORKER_VERSION = "1.1.0"

if str(WORKER_DIR) not in sys.path:
    sys.path.insert(0, str(WORKER_DIR))
if str(RVC_DIR) not in sys.path:
    sys.path.insert(0, str(RVC_DIR))
os.chdir(RVC_DIR)

import numpy as np  # noqa: E402
import torch  # noqa: E402
import torch.nn.functional as F  # noqa: E402

import realtime_config as rcfg  # noqa: E402

torch.set_num_threads(max(1, min(4, os.cpu_count() or 1)))

KIND_JSON = 1
KIND_INPUT_LEGACY = 2
KIND_OUTPUT_LEGACY = 3
KIND_INPUT_SEQ = 4
KIND_OUTPUT_SEQ = 5
SEQ_STRUCT = struct.Struct("<Q")
F0_METHODS_AVAILABLE = ["astraf0"]
F0_METHOD_DEFAULT = "astraf0"
BREAKDOWN_KEYS = ("hubert", "index", "pitch", "prep", "model", "resample")


# ---------------------------------------------------------------------------
# Protocolo
# ---------------------------------------------------------------------------
def send_frame(conn: socket.socket, kind: int, payload: bytes):
    conn.sendall(struct.pack("<BI", kind, len(payload)) + payload)


def send_json(conn: socket.socket, obj: dict):
    send_frame(conn, KIND_JSON, json.dumps(obj, ensure_ascii=False).encode("utf-8"))


def recv_exact(conn: socket.socket, n: int) -> bytes | None:
    buf = bytearray()
    while len(buf) < n:
        chunk = conn.recv(n - len(buf))
        if not chunk:
            return None
        buf.extend(chunk)
    return bytes(buf)


def recv_frame(conn: socket.socket):
    header = recv_exact(conn, 5)
    if header is None:
        return None, None
    kind, length = struct.unpack("<BI", header)
    payload = recv_exact(conn, length) if length else b""
    if payload is None:
        return None, None
    return kind, payload


def log(conn: socket.socket | None, message: str, level: str = "info"):
    print(f"[realtime:{level}] {message}", flush=True)
    if conn is not None:
        try:
            send_json(conn, {"type": "log", "level": level, "message": message})
        except Exception:
            pass


def classify_device(desc: str) -> str:
    low = (desc or "cpu").lower()
    if low.startswith("cuda"):
        return "cuda"
    if low.startswith("directml"):
        return "directml"
    return "cpu"


# ---------------------------------------------------------------------------
# Dispositivo de inferencia
# ---------------------------------------------------------------------------
class SimpleConfig:
    def __init__(self, device, is_half: bool):
        self.device = device
        self.is_half = is_half
        self.x_pad = 1
        self.x_query = 6
        self.x_center = 38
        self.x_max = 41


def select_device(mode: str):
    """Selecciona dispositivo de inferencia.

    - auto: CUDA si cumple la regla de RVC; si no, CPU. No usa DirectML (experimental).
    - cpu:  CPU forzada.
    - gpu:  CUDA si es valida; si no, DirectML; si tampoco, error claro.
    """
    mode = (mode or "auto").lower()
    if mode == "cpu":
        return torch.device("cpu"), False, "cpu"
    has_cuda = bool(torch.cuda.is_available())
    if has_cuda:
        # Misma regla que RVC: GPU >= 4 GiB y SM >= 5.3; fp16 salvo Pascal/GTX16.
        try:
            name = torch.cuda.get_device_name(0)
            major, minor = torch.cuda.get_device_capability(0)
            mem_gb = torch.cuda.get_device_properties(0).total_memory / (1024**3) + 0.4
            sm = major + minor / 10.0
            if mem_gb >= 4 and sm >= 5.3:
                half = not (sm == 6.1 or ("16" in name and sm == 7.5))
                return torch.device("cuda:0"), half, f"cuda:0 ({name})"
            if mode == "auto":
                print("[realtime] La GPU CUDA no cumple los requisitos minimos; se usara CPU", flush=True)
                return torch.device("cpu"), False, "cpu"
        except Exception as exc:
            print(f"[realtime] No se pudo inspeccionar CUDA: {exc}", flush=True)
    if mode == "auto":
        return torch.device("cpu"), False, "cpu"
    # mode == "gpu": DirectML como alternativa explicita a falta de CUDA valida.
    try:
        import torch_directml

        dml = torch_directml.device(torch_directml.default_device())
        probe = torch.ones(2, dtype=torch.float32).to(dml)
        _ = (probe + 1).cpu()
        return dml, False, f"directml ({torch_directml.device_name(torch_directml.default_device()).strip(chr(0))})"
    except Exception as exc:
        raise RuntimeError(
            "Se solicito GPU pero no hay CUDA ni DirectML utilizables en el motor. "
            f"Detalle: {type(exc).__name__}: {exc}"
        ) from exc


# ---------------------------------------------------------------------------
# Crossfade con vocoder de fase (adaptado de Applio, MIT, (c) 2026 AI Hispano)
# ---------------------------------------------------------------------------
def phase_vocoder(a: torch.Tensor, b: torch.Tensor, fade_out: torch.Tensor, fade_in: torch.Tensor) -> torch.Tensor:
    """Mezcla dos segmentos alineando sus fases en el dominio de la frecuencia.

    Adaptado de `phase_vocoder` de Applio (backend/realtime/core.py, MIT License,
    Copyright (c) 2026 AI Hispano). Evita la cancelacion de fase del crossfade
    lineal durante la transicion entre bloques consecutivos.
    """
    n = int(a.shape[0])
    if n == 0 or b.shape[0] != n:
        return b
    # Ventana de analisis: media geometrica de las curvas de fundido.
    window = (fade_out * fade_in).sqrt()
    fa = torch.fft.rfft(a * window)
    fb = torch.fft.rfft(b * window)
    absab = fa.abs() + fb.abs()
    # Compensar la energia de las frecuencias negativas (salvo DC y Nyquist).
    if n % 2 == 0:
        absab[1:-1] *= 2
    else:
        absab[1:] *= 2
    phia = fa.angle()
    deltaphase = fb.angle() - phia
    bins = torch.arange(n // 2 + 1, dtype=a.dtype, device=a.device)
    grid = torch.arange(n, dtype=a.dtype, device=a.device)
    wrapped = deltaphase - 2.0 * math.pi * (deltaphase / (2.0 * math.pi) + 0.5).floor()
    phase = (2.0 * math.pi * bins + wrapped) * (grid.unsqueeze(-1) / float(n)) + phia
    vocoder = (absab * phase.cos()).sum(dim=-1) * window / float(n)
    return a * (fade_out**2) + b * (fade_in**2) + vocoder


# ---------------------------------------------------------------------------
# Inferencia streaming RVC (adaptada de infer/rtrvc.py con proteccion de consonantes)
# ---------------------------------------------------------------------------
def streaming_infer(rvc, input_wav, block_frame_16k: int, skip_head: int, return_length: int, protect: float):
    from infer.hubert import extract_hubert_features
    from infer.pitch import HOP, SAMPLE_RATE
    from tools.cuda_graph import run_cuda_graph

    t0 = time.perf_counter()
    with torch.no_grad():
        feats = (input_wav.half() if rvc.config.is_half else input_wav.float()).view(1, -1).to(rvc.device)
        padding_mask = torch.BoolTensor(feats.shape).to(rvc.device).fill_(False)
        feats = extract_hubert_features(rvc.model, feats, rvc.version, padding_mask=padding_mask)
        feats = torch.cat((feats, feats[:, -1:, :]), 1)
        feats0 = feats.clone() if (protect < 0.5 and rvc.if_f0 == 1) else None
    t1 = time.perf_counter()
    try:
        if hasattr(rvc, "index") and rvc.index_rate != 0:
            npy = feats[0][skip_head // 2 :].cpu().numpy().astype("float32")
            score, ix = rvc.index.search(npy, k=8)
            if (ix >= 0).all():
                weight = np.square(1 / score)
                weight /= weight.sum(axis=1, keepdims=True)
                npy = np.sum(rvc.big_npy[ix] * np.expand_dims(weight, axis=2), axis=1)
                if rvc.config.is_half:
                    npy = npy.astype("float16")
                feats[0][skip_head // 2 :] = (
                    torch.from_numpy(npy).unsqueeze(0).to(rvc.device) * rvc.index_rate
                    + (1 - rvc.index_rate) * feats[0][skip_head // 2 :]
                )
    except Exception:
        traceback.print_exc()
    t2 = time.perf_counter()
    p_len = input_wav.shape[0] // HOP
    factor = pow(2, rvc.formant_shift / 12)
    return_length2 = int(np.ceil(return_length * factor))
    pitchf = None
    meta: dict = {"f0_median_hz": None, "f0_voiced_ratio": 0.0}
    if rvc.if_f0 == 1:
        shift = block_frame_16k // HOP
        # Proteccion de consonantes: se necesitan las features originales.
        pitch, pitchf = rvc.get_f0(
            input_wav[-(block_frame_16k + SAMPLE_RATE) :],
            rvc.f0_up_key - rvc.formant_shift,
        )
        rvc.cache_pitch[:-shift] = rvc.cache_pitch[shift:].clone()
        rvc.cache_pitchf[:-shift] = rvc.cache_pitchf[shift:].clone()
        count = min(p_len - int(skip_head), pitch.numel())
        rvc.cache_pitch[-count:] = pitch[-count:]
        rvc.cache_pitchf[-count:] = pitchf[-count:]
        cache_pitch = rvc.cache_pitch[None, -p_len:]
        cache_pitchf = rvc.cache_pitchf[None, -p_len:] * return_length2 / return_length
    else:
        cache_pitch = None
        cache_pitchf = None
    t3 = time.perf_counter()

    feats = F.interpolate(feats.permute(0, 2, 1), scale_factor=2).permute(0, 2, 1)
    feats = feats[:, :p_len, :]
    if feats0 is not None and cache_pitchf is not None:
        feats0 = F.interpolate(feats0.permute(0, 2, 1), scale_factor=2).permute(0, 2, 1)[:, :p_len, :]
        pitchff = cache_pitchf.clone()
        pitchff[cache_pitchf > 0] = 1
        pitchff[cache_pitchf < 1] = protect
        pitchff = pitchff.unsqueeze(-1)
        feats = (feats * pitchff + feats0 * (1 - pitchff)).to(feats0.dtype)
    t4 = time.perf_counter()

    p_len_tensor = torch.LongTensor([p_len]).to(rvc.device)
    sid = torch.LongTensor([0]).to(rvc.device)
    skip_head_value = int(skip_head)
    return_length_value = int(return_length)
    return_length2_value = int(return_length2)
    with torch.no_grad():
        if rvc.if_f0 == 1:
            infered_audio = run_cuda_graph(
                rvc.net_g,
                "par2-rvc-realtime-f0-%s-%s-%s" % (skip_head_value, return_length_value, return_length2_value),
                lambda phone, lengths, coarse, continuous, speaker: rvc.net_g.infer(
                    phone, lengths, coarse, continuous, speaker, skip_head_value, return_length_value, return_length2_value
                )[0],
                feats,
                p_len_tensor,
                cache_pitch,
                cache_pitchf,
                sid,
            )
        else:
            infered_audio = run_cuda_graph(
                rvc.net_g,
                "par2-rvc-realtime-nof0-%s-%s-%s" % (skip_head_value, return_length_value, return_length2_value),
                lambda phone, lengths, speaker: rvc.net_g.infer(
                    phone, lengths, speaker, skip_head_value, return_length_value, return_length2_value
                )[0],
                feats,
                p_len_tensor,
                sid,
            )
    t5 = time.perf_counter()
    infered_audio = infered_audio.squeeze(1).float()
    # El remuestreo por formante y SOLA se hacen en CPU para compatibilidad total (CPU/DML/CUDA).
    audio_cpu = infered_audio.detach().cpu()
    upp_res = int(np.floor(factor * rvc.tgt_sr // 100))
    if upp_res != rvc.tgt_sr // 100:
        key = upp_res
        if key not in rvc.resample_kernel:
            from torchaudio.transforms import Resample

            rvc.resample_kernel[key] = Resample(orig_freq=upp_res, new_freq=rvc.tgt_sr // 100, dtype=torch.float32)
        audio_cpu = rvc.resample_kernel[key](audio_cpu[:, : return_length * upp_res])
    if rvc.if_f0 == 1 and pitchf is not None:
        # F0 de entrada sin desplazamiento para la recomendacion automatica de pitch
        # (el desplazamiento en semitonos es distinto del algoritmo F0).
        try:
            pf = pitchf.detach().float().cpu().numpy()
            valid = pf > 0
            if valid.any():
                applied_shift = float(rvc.f0_up_key - rvc.formant_shift)
                factor_hz = 2.0 ** (applied_shift / 12.0)
                meta["f0_median_hz"] = float(np.median(pf[valid] / factor_hz))
                meta["f0_voiced_ratio"] = float(np.count_nonzero(valid) / max(1, pf.size))
        except Exception:
            pass
    t6 = time.perf_counter()
    return audio_cpu.squeeze(0), (t1 - t0, t2 - t1, t3 - t2, t4 - t3, t5 - t4, t6 - t5), meta


# ---------------------------------------------------------------------------
# Procesador de bloques
# ---------------------------------------------------------------------------
class StreamProcessor:
    def __init__(self, rvc, cfg: dict, device_desc: str, device_kind: str = "cpu"):
        self.rvc = rvc
        self.tgt_sr = int(rvc.tgt_sr)
        self.device_desc = device_desc
        self.device_kind = device_kind
        self.protect = float(cfg.get("protect", 0.33))
        self.use_phase_vocoder = bool(cfg.get("phase_vocoder", True))
        self.vad_enabled = bool(cfg.get("vad_enabled", True))
        try:
            self.silence_threshold_db = float(cfg.get("silence_threshold_db", -55.0))
        except Exception:
            self.silence_threshold_db = -55.0

        self.frames = 0  # bloques inferidos
        self.blocks = 0  # bloques recibidos (incluido silencio omitido)
        self.silence_skipped = 0
        self.infer_samples: deque[float] = deque(maxlen=60)
        self.process_samples: deque[float] = deque(maxlen=60)
        self.ratio_samples: deque[float] = deque(maxlen=60)
        self.breakdown_totals: dict[str, float] = {k: 0.0 for k in BREAKDOWN_KEYS}
        self.breakdown_count = 0
        self.last_infer_ms = 0.0
        self.last_process_ms = 0.0
        self.last_rtf = 0.0
        self.last_breakdown: dict[str, float] = {}
        self.last_f0_median_hz: float | None = None
        self.last_f0_voiced_ratio = 0.0
        self._tail_remaining = 0

        self._alloc(
            cfg.get("block_ms", 250),
            cfg.get("crossfade_ms", 50),
            cfg.get("extra_ms", 2500),
            preserve=None,
        )
        self.prewarm()

    # -- dimensiones / buffers ------------------------------------------------
    def _alloc(self, block_ms, crossfade_ms, extra_ms, preserve=None):
        self.block_ms = float(block_ms)
        self.crossfade_ms = float(crossfade_ms)
        self.extra_ms = float(extra_ms)
        self.zc = max(1, self.tgt_sr // 100)
        self.block_frame = max(1, int(round((self.block_ms / 1000.0) * self.tgt_sr / self.zc))) * self.zc
        self.block_frame_16k = 160 * self.block_frame // self.zc
        self.block_ms_effective = self.block_frame / self.tgt_sr * 1000.0
        self.crossfade_frame = max(1, int(round((self.crossfade_ms / 1000.0) * self.tgt_sr / self.zc))) * self.zc
        # Cola SOLA efectiva acotada a 200 ms para que el slider manual tenga efecto sin
        # encarecer el crossfade; el resto del bloque de crossfade sigue dimensionado.
        self.sola_buffer_frame = min(self.crossfade_frame, 20 * self.zc)
        self.sola_search_frame = self.zc
        self.extra_frame = max(1, int(round((self.extra_ms / 1000.0) * self.tgt_sr / self.zc))) * self.zc
        self.skip_head = self.extra_frame // self.zc
        self.return_length = (self.block_frame + self.sola_buffer_frame + self.sola_search_frame) // self.zc
        total = self.extra_frame + self.crossfade_frame + self.sola_search_frame + self.block_frame

        new_input = torch.zeros(total, dtype=torch.float32)
        new_res = torch.zeros(160 * total // self.zc, dtype=torch.float32)
        new_sola = torch.zeros(self.sola_buffer_frame, dtype=torch.float32)
        if preserve is not None:
            old_input, old_res, old_sola = preserve
            m = min(len(new_input), len(old_input))
            new_input[-m:] = old_input[-m:]
            m = min(len(new_res), len(old_res))
            new_res[-m:] = old_res[-m:]
            m = min(len(new_sola), len(old_sola))
            new_sola[-m:] = old_sola[-m:]
        self.input_wav = new_input
        self.input_wav_res = new_res
        self.sola_buffer = new_sola
        self.sola_den_kernel = torch.ones(1, 1, self.sola_buffer_frame, dtype=torch.float32)
        x = torch.linspace(0.0, 1.0, steps=self.sola_buffer_frame, dtype=torch.float32)
        self.fade_in_window = torch.sin(0.5 * np.pi * x) ** 2
        self.fade_out_window = 1 - self.fade_in_window
        self.latency_hint_ms = (self.block_frame + self.sola_buffer_frame + self.sola_search_frame) / self.tgt_sr * 1000.0

    def realloc(self, block_ms, crossfade_ms, extra_ms, reason: str = "") -> dict:
        """Cambia tamaño de bloque/contexto en caliente preservando el contexto reciente."""
        preserve = (self.input_wav, self.input_wav_res, self.sola_buffer)
        self._alloc(block_ms, crossfade_ms, extra_ms, preserve=preserve)
        if self._tail_remaining:
            self._tail_remaining = min(self._tail_remaining, self.sola_buffer_frame)
        return {
            "block_ms": self.block_ms,
            "extra_ms": self.extra_ms,
            "crossfade_ms": self.crossfade_ms,
            "block_frame": self.block_frame,
            "block_frame_16k": self.block_frame_16k,
            "block_ms_effective": round(self.block_ms_effective, 2),
            "sola_buffer_frame": self.sola_buffer_frame,
            "extra_frame": self.extra_frame,
            "latency_hint_ms": round(self.latency_hint_ms, 1),
            "reason": reason,
        }

    def config_snapshot(self) -> dict:
        return {
            "block_ms": self.block_ms,
            "extra_ms": self.extra_ms,
            "crossfade_ms": self.crossfade_ms,
            "block_frame": self.block_frame,
            "block_frame_16k": self.block_frame_16k,
            "block_ms_effective": round(self.block_ms_effective, 2),
            "sola_buffer_frame": self.sola_buffer_frame,
            "sola_buffer_ms": round(self.sola_buffer_frame / self.tgt_sr * 1000.0, 1),
            "extra_frame": self.extra_frame,
            "latency_hint_ms": round(self.latency_hint_ms, 1),
            "vad_enabled": self.vad_enabled,
            "silence_threshold_db": self.silence_threshold_db,
            "phase_vocoder": self.use_phase_vocoder,
        }

    # -- calentamiento ---------------------------------------------------------
    def prewarm(self):
        try:
            if self.rvc.if_f0 == 1:
                self.rvc.cache_pitch.zero_()
                self.rvc.cache_pitchf.zero_()
            rng = np.random.default_rng(1234)
            noise = (0.001 * rng.standard_normal(self.block_frame_16k)).astype(np.float32)
            # Fuerza inferencia (sin VAD) para inicializar kernels/modelo y medir el primer coste.
            self._process_block(noise, skip_vad=True)
            self.input_wav.zero_()
            self.input_wav_res.zero_()
            self.sola_buffer.zero_()
            self._tail_remaining = 0
            if self.rvc.if_f0 == 1:
                self.rvc.cache_pitch.zero_()
                self.rvc.cache_pitchf.zero_()
            # El calentamiento no debe contaminar las estadisticas de rendimiento.
            self.frames = 0
            self.blocks = 0
            self.silence_skipped = 0
            self.infer_samples.clear()
            self.process_samples.clear()
            self.ratio_samples.clear()
            for k in self.breakdown_totals:
                self.breakdown_totals[k] = 0.0
            self.breakdown_count = 0
            self.last_infer_ms = 0.0
            self.last_process_ms = 0.0
            self.last_rtf = 0.0
            self.last_breakdown = {}
            self.last_f0_median_hz = None
            self.last_f0_voiced_ratio = 0.0
        except Exception as exc:
            print(f"[realtime] Precalentamiento omitido: {type(exc).__name__}: {exc}", flush=True)
            traceback.print_exc()

    # -- procesamiento ---------------------------------------------------------
    def process(self, block_16k: np.ndarray, skip_vad: bool = False):
        return self._process_block(block_16k, skip_vad=skip_vad)

    def _process_block(self, block_16k: np.ndarray, skip_vad: bool = False):
        block_16k = np.ascontiguousarray(block_16k, dtype=np.float32)
        if block_16k.size != self.block_frame_16k:
            fixed = np.zeros(self.block_frame_16k, dtype=np.float32)
            m = min(block_16k.size, fixed.size)
            fixed[:m] = block_16k[:m]
            block_16k = fixed
        self.blocks += 1

        # 1) Desplazar buffers e insertar el bloque de entrada a 16 kHz.
        self.input_wav[:-self.block_frame] = self.input_wav[self.block_frame :].clone()
        self.input_wav_res[:-self.block_frame_16k] = self.input_wav_res[self.block_frame_16k :].clone()
        self.input_wav_res[-self.block_frame_16k :] = torch.from_numpy(block_16k.copy())

        # 2) VAD por energia: en silencio no se infiere; se drena la cola una sola vez.
        rms = float(np.sqrt(np.mean(block_16k.astype(np.float64) ** 2))) if block_16k.size else 0.0
        db = 20.0 * math.log10(max(rms, 1e-9))
        if self.vad_enabled and not skip_vad and db < self.silence_threshold_db:
            self.silence_skipped += 1
            out = np.zeros(self.block_frame, dtype=np.float32)
            remaining = self._tail_remaining
            if remaining > 0:
                count = min(self.block_frame, remaining)
                start = max(0, self.sola_buffer_frame - remaining)
                count = min(count, self.sola_buffer_frame - start)
                if count > 0:
                    tail = self.sola_buffer[start : start + count] * self.fade_out_window[start : start + count]
                    out[:count] = tail.numpy()
                self._tail_remaining = max(0, remaining - count)
            if self._tail_remaining <= 0:
                self._tail_remaining = 0
                self.sola_buffer.zero_()
                if self.rvc.if_f0 == 1:
                    self.rvc.cache_pitch.zero_()
                    self.rvc.cache_pitchf.zero_()
            details = {
                "infer_ms": 0.0,
                "process_ms": 0.0,
                "rtf": 0.0,
                "skipped": True,
                "breakdown_ms": {},
                "f0_median_hz": None,
                "f0_voiced_ratio": 0.0,
                "vad_db": round(db, 1),
            }
            self.last_infer_ms = 0.0
            self.last_process_ms = 0.0
            self.last_rtf = 0.0
            self.last_breakdown = {}
            self.last_f0_median_hz = None
            self.last_f0_voiced_ratio = 0.0
            return out, details

        # Una nueva locucion no debe reproducir la cola que el VAD ya dreno parcialmente.
        if 0 < self._tail_remaining < self.sola_buffer_frame:
            self.sola_buffer.zero_()
        self._tail_remaining = 0

        t_proc = time.perf_counter()
        infer_wav, times, meta = streaming_infer(
            self.rvc, self.input_wav_res, self.block_frame_16k, self.skip_head, self.return_length, self.protect
        )
        infer_ms = sum(times) * 1000.0
        self.last_f0_median_hz = meta.get("f0_median_hz")
        self.last_f0_voiced_ratio = float(meta.get("f0_voiced_ratio") or 0.0)

        # 3) SOLA + crossfade por vocoder de fase (con fallback en dominio temporal).
        needed = self.block_frame + self.sola_buffer_frame
        pad_needed = needed + self.sola_search_frame - infer_wav.shape[0]
        if pad_needed > 0:
            infer_wav = F.pad(infer_wav, (0, pad_needed))
        head = self.sola_buffer_frame + self.sola_search_frame
        conv_input = infer_wav[None, None, :head].float()
        cor_nom = F.conv1d(conv_input, self.sola_buffer[None, None, :])
        cor_den = torch.sqrt(F.conv1d(conv_input**2, self.sola_den_kernel) + 1e-8)
        sola_offset = int(torch.argmax(cor_nom[0, 0] / cor_den[0, 0]).item())
        aligned = infer_wav[sola_offset : sola_offset + needed].clone()
        cross = self.sola_buffer_frame
        if not self.sola_buffer.any():
            # Inicio de locucion: fade-in sin² sin cola previa que mezclar.
            aligned[:cross] *= self.fade_in_window
        else:
            previous = self.sola_buffer
            current = aligned[:cross].clone()
            blended = None
            if self.use_phase_vocoder:
                try:
                    blended = phase_vocoder(previous, current, self.fade_out_window, self.fade_in_window)
                    if not torch.isfinite(blended).all():
                        blended = None
                except Exception:
                    blended = None
            if blended is None:
                blended = previous * self.fade_out_window + current * self.fade_in_window
            aligned[:cross] = blended
        self.sola_buffer[:] = aligned[self.block_frame : self.block_frame + cross]
        self._tail_remaining = cross
        out = aligned[: self.block_frame].clamp(-1.0, 1.0).numpy().astype(np.float32)
        process_ms = (time.perf_counter() - t_proc) * 1000.0

        self.frames += 1
        self.infer_samples.append(infer_ms)
        self.process_samples.append(process_ms)
        self.last_infer_ms = infer_ms
        self.last_process_ms = process_ms
        self.last_rtf = process_ms / self.block_ms_effective if self.block_ms_effective > 0 else 0.0
        self.ratio_samples.append(self.last_rtf)
        breakdown = {k: v * 1000.0 for k, v in zip(BREAKDOWN_KEYS, times)}
        self.last_breakdown = breakdown
        self.breakdown_count += 1
        for k, v in breakdown.items():
            self.breakdown_totals[k] = self.breakdown_totals.get(k, 0.0) + v
        details = {
            "infer_ms": round(infer_ms, 2),
            "process_ms": round(process_ms, 2),
            "rtf": round(self.last_rtf, 3),
            "skipped": False,
            "breakdown_ms": {k: round(v, 2) for k, v in breakdown.items()},
            "f0_median_hz": meta.get("f0_median_hz"),
            "f0_voiced_ratio": self.last_f0_voiced_ratio,
            "vad_db": round(db, 1),
        }
        return out, details

    # -- estadisticas agregadas ------------------------------------------------
    def stats_snapshot(self) -> dict:
        def pct(values: list[float], q: float) -> float:
            if not values:
                return 0.0
            ordered = sorted(values)
            idx = min(len(ordered) - 1, max(0, int(round((len(ordered) - 1) * q))))
            return float(ordered[idx])

        inf = list(self.infer_samples)
        procs = list(self.process_samples)
        ratios = list(self.ratio_samples)
        breakdown_avg = {
            k: round(self.breakdown_totals.get(k, 0.0) / self.breakdown_count, 2)
            for k in BREAKDOWN_KEYS
        } if self.breakdown_count else {}
        return {
            "frames": self.frames,
            "blocks": self.blocks,
            "silence_skipped": self.silence_skipped,
            "infer_ms": round(self.last_infer_ms, 2),
            "avg_infer_ms": round(sum(inf) / len(inf), 2) if inf else 0.0,
            "p50_infer_ms": round(pct(inf, 0.5), 2),
            "p95_infer_ms": round(pct(inf, 0.95), 2),
            "process_ms": round(self.last_process_ms, 2),
            "avg_process_ms": round(sum(procs) / len(procs), 2) if procs else 0.0,
            "realtime_factor": round(self.last_rtf, 3),
            "avg_realtime_factor": round(sum(ratios) / len(ratios), 3) if ratios else 0.0,
            "p50_realtime_factor": round(pct(ratios, 0.5), 3),
            "p95_realtime_factor": round(pct(ratios, 0.95), 3),
            "block_ms_effective": round(self.block_ms_effective, 2),
            "breakdown_avg_ms": breakdown_avg,
            "breakdown_last_ms": {k: round(v, 2) for k, v in self.last_breakdown.items()},
            "config": self.config_snapshot(),
            "f0_last_median_hz": round(self.last_f0_median_hz, 1) if self.last_f0_median_hz else None,
        }


# ---------------------------------------------------------------------------
# Carga de RVC y bucle principal
# ---------------------------------------------------------------------------
def load_rvc(cfg: dict, conn: socket.socket):
    from infer.rtrvc import RVC

    mode = str(cfg.get("device_mode", "auto"))
    device, is_half, desc = select_device(mode)
    log(conn, f"Dispositivo de inferencia: {desc} (mitad={is_half})")
    model_path = Path(cfg["model_path"])
    if not model_path.is_file():
        raise FileNotFoundError(f"Modelo no encontrado: {model_path}")
    index_rate = float(cfg.get("index_rate", 0.5))
    index_path = str(cfg.get("index_path") or "")
    if index_rate > 0:
        if not index_path or not Path(index_path).is_file():
            raise FileNotFoundError(
                "El modelo no tiene indice FAISS asociado y la busqueda de indice esta activa. "
                "Usa un indice valido o baja el indice de busqueda a 0."
            )
    else:
        index_path = ""
    config = SimpleConfig(device, is_half)
    pitch = int(cfg.get("pitch", 0))
    rvc = RVC(
        key=pitch,
        formant=float(cfg.get("formant", 0.0)),
        pth_path=str(model_path),
        index_path=index_path,
        index_rate=index_rate,
        config=config,
        last_rvc=None,
    )
    missing = [a for a in ("net_g", "model", "pitch_extractor", "tgt_sr", "cache_pitch", "cache_pitchf", "infer") if not hasattr(rvc, a)]
    if missing:
        raise RuntimeError(
            "RVC no pudo inicializar el modelo (revisa que el .pth y el .index correspondan al mismo modelo). "
            f"Faltan atributos: {', '.join(missing)}"
        )
    return rvc, desc


def resolve_f0_method(requested) -> str:
    method = str(requested or "auto").strip().lower()
    if method in ("auto", ""):
        return F0_METHOD_DEFAULT
    if method not in F0_METHODS_AVAILABLE:
        raise RuntimeError(
            f"Algoritmo F0 «{method}» no compatible con este motor. "
            f"Algoritmos disponibles: {', '.join(F0_METHODS_AVAILABLE)} (RMVPE/FCPE no estan incluidos en el runtime)."
        )
    return method


def set_pitch(rvc, semitones: int):
    if hasattr(rvc, "change_key"):
        rvc.change_key(int(semitones))
    else:
        rvc.f0_up_key = int(semitones)


def run() -> int:
    import contextlib
    import io

    # Cualquier salida accidental de librerias a stdout no debe romper el handshake.
    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", 0))
    server.listen(1)
    port = server.getsockname()[1]
    print(f"PAR2_TCP_PORT {port}", flush=True)
    server.settimeout(90)
    conn: socket.socket | None = None
    try:
        conn, _ = server.accept()
    except Exception as exc:
        print(f"[realtime] Sin conexion de la aplicacion: {exc}", flush=True)
        server.close()
        return 1
    finally:
        server.close()
    conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    try:
        kind, payload = recv_frame(conn)
        if kind != KIND_JSON:
            send_json(conn, {"type": "error", "message": "Se esperaba el comando load."})
            return 1
        request = json.loads(payload.decode("utf-8"))
        if request.get("cmd") != "load":
            send_json(conn, {"type": "error", "message": "Comando inicial invalido."})
            return 1
        send_json(conn, {"type": "status", "state": "loading", "message": "Cargando modelo RVC..."})
        sink = io.StringIO()
        try:
            with contextlib.redirect_stdout(sink):
                f0_method = resolve_f0_method(request.get("f0_method", "auto"))
                rvc, desc = load_rvc(request, conn)
        except Exception as exc:
            tail = sink.getvalue()[-1200:]
            log(conn, f"Error cargando RVC: {type(exc).__name__}: {exc}", "error")
            if tail.strip():
                print(tail, flush=True)
            send_json(conn, {"type": "error", "message": f"{type(exc).__name__}: {exc}", "detail": tail})
            return 1
        device_kind = classify_device(desc)
        auto_config = bool(request.get("auto_config", False))
        if auto_config:
            initial = rcfg.initial_auto_config(
                device_kind,
                request.get("block_ms", 250),
                request.get("extra_ms", 1000),
                request.get("crossfade_ms", 50),
            )
        else:
            initial = {
                "block_ms": request.get("block_ms", 250),
                "extra_ms": request.get("extra_ms", 2500),
                "crossfade_ms": request.get("crossfade_ms", 50),
                "reason": "Modo manual: los parametros se respetan y no se modifican automaticamente.",
            }
        adaptive = rcfg.AdaptiveConfig(device_kind, auto_config, initial)
        if auto_config:
            log(conn, f"Configuracion automatica inicial: {initial['reason']}")

        proc_cfg = dict(request)
        proc_cfg.update(
            block_ms=adaptive.block_ms,
            extra_ms=adaptive.extra_ms,
            crossfade_ms=adaptive.crossfade_ms,
        )
        manual_pitch = int(request.get("pitch", 0))
        pitch_auto = bool(request.get("pitch_auto", False))
        threshold_hz = float(request.get("pitch_threshold_hz", rcfg.DEFAULT_PITCH_THRESHOLD_HZ) or rcfg.DEFAULT_PITCH_THRESHOLD_HZ)
        pitch_advisor = rcfg.PitchAdvisor(pitch_auto, manual_pitch, threshold_hz=threshold_hz)
        set_pitch(rvc, manual_pitch)

        try:
            proc = StreamProcessor(rvc, proc_cfg, desc, device_kind=device_kind)
        except Exception as exc:
            traceback.print_exc()
            send_json(conn, {"type": "error", "message": f"No se pudo preparar el procesador de tiempo real: {type(exc).__name__}: {exc}"})
            return 1
        sink_text = sink.getvalue()
        if sink_text.strip():
            print(sink_text.strip()[-800:], flush=True)

        base_config = proc.config_snapshot()
        send_json(
            conn,
            {
                "type": "ready",
                "tgt_sr": proc.tgt_sr,
                "block_frame": proc.block_frame,
                "block_frame_16k": proc.block_frame_16k,
                "block_ms_effective": round(proc.block_ms_effective, 2),
                "block_ms": round(proc.block_ms, 2),
                "extra_ms": round(proc.extra_ms, 2),
                "crossfade_ms": round(proc.crossfade_ms, 2),
                "crossfade_frame": proc.crossfade_frame,
                "sola_buffer_frame": proc.sola_buffer_frame,
                "extra_frame": proc.extra_frame,
                "latency_hint_ms": round(proc.latency_hint_ms, 1),
                "device": desc,
                "device_kind": device_kind,
                "auto_config": adaptive.snapshot(),
                "config": base_config,
                "f0_method": f0_method,
                "f0_methods_available": F0_METHODS_AVAILABLE,
                "pitch": pitch_advisor.snapshot(),
                "pitch_used": int(rvc.f0_up_key),
                "vad_enabled": proc.vad_enabled,
                "phase_vocoder": proc.use_phase_vocoder,
                "protocol_versions": [1, 2, 4, 5],
                "worker_version": WORKER_VERSION,
            },
        )
        log(
            conn,
            f"Listo: sr={proc.tgt_sr}, bloque={proc.block_frame} muestras ({proc.block_ms_effective:.1f} ms), "
            f"modo={'automatico' if auto_config else 'manual'}, F0={f0_method}",
        )
        last_stats = 0.0
        last_seq = 0
        legacy_seq = 0
        seq_duplicates = 0
        hardware_notified = adaptive.hardware_insufficient
        unstable_notified = False

        def emit_stats(now_t: float):
            nonlocal last_stats
            if now_t - last_stats < 0.4:
                return
            last_stats = now_t
            snap = proc.stats_snapshot()
            snap.update(
                {
                    "type": "stats",
                    "worker_version": WORKER_VERSION,
                    "device": desc,
                    "device_kind": device_kind,
                    "auto_config": adaptive.snapshot(),
                    "pitch": pitch_advisor.snapshot(),
                    "pitch_used": int(rvc.f0_up_key),
                    "f0_method": f0_method,
                    "f0_methods_available": F0_METHODS_AVAILABLE,
                    "seq_duplicates_ignored": seq_duplicates,
                }
            )
            send_json(conn, snap)

        def apply_adaptation(obs: dict | None, now_t: float):
            nonlocal hardware_notified, unstable_notified
            if not obs:
                return
            changed = bool(obs.get("changed"))
            if changed:
                dims = proc.realloc(obs["block_ms"], obs["crossfade_ms"], obs["extra_ms"], obs.get("reason", ""))
                msg = {
                    "type": "reconfigured",
                    "kind": "config",
                    **obs,
                    **dims,
                    "auto_config": adaptive.snapshot(),
                }
                send_json(conn, msg)
                log(conn, f"Configuracion automatica ajustada: {obs.get('reason', '')}")
            elif obs.get("hardware_insufficient") and not hardware_notified:
                hardware_notified = True
                send_json(
                    conn,
                    {
                        "type": "reconfigured",
                        "kind": "config",
                        **obs,
                        **proc.config_snapshot(),
                        "auto_config": adaptive.snapshot(),
                    },
                )
                log(conn, obs.get("reason", "Hardware insuficiente para tiempo real"), "warning")
            elif obs.get("stable") is False and not unstable_notified:
                unstable_notified = True
                send_json(
                    conn,
                    {
                        "type": "reconfigured",
                        "kind": "config",
                        **obs,
                        **proc.config_snapshot(),
                        "auto_config": adaptive.snapshot(),
                    },
                )
                log(conn, obs.get("reason", "Reproduccion inestable"), "warning")

        while True:
            kind, payload = recv_frame(conn)
            if kind is None:
                break
            if kind == KIND_JSON:
                cmd = json.loads(payload.decode("utf-8"))
                name = cmd.get("cmd")
                if name == "stop":
                    break
                if name == "feedback":
                    now_t = time.perf_counter()
                    obs = adaptive.observe_feedback(
                        int(cmd.get("underruns", 0) or 0),
                        int(cmd.get("dropped", 0) or 0),
                        now_t,
                    )
                    apply_adaptation(obs, now_t)
                    continue
                if name == "reload":
                    # Reservado para futuras ampliaciones; no se simula.
                    continue
                continue

            use_seq = kind == KIND_INPUT_SEQ
            if kind == KIND_INPUT_LEGACY:
                block = np.frombuffer(payload, dtype="<f4")
                seq = None
            elif use_seq:
                if len(payload) < SEQ_STRUCT.size:
                    continue
                seq = int(SEQ_STRUCT.unpack_from(payload, 0)[0])
                if seq <= last_seq:
                    # Secuencia duplicada o antigua: se ignora sin reproducirla de nuevo.
                    seq_duplicates += 1
                    continue
                last_seq = seq
                block = np.frombuffer(payload, dtype="<f4", offset=SEQ_STRUCT.size)
            else:
                continue

            if block.size != proc.block_frame_16k:
                fixed = np.zeros(proc.block_frame_16k, dtype=np.float32)
                m = min(block.size, fixed.size)
                fixed[:m] = block[:m]
                block = fixed
            try:
                out, details = proc.process(block)
            except Exception as exc:
                traceback.print_exc()
                send_json(
                    conn,
                    {
                        "type": "error",
                        "message": f"Fallo de inferencia en tiempo real: {type(exc).__name__}: {exc}",
                        "fatal": True,
                    },
                )
                return 1

            out_bytes = out.astype("<f4", copy=False).tobytes()
            if use_seq:
                send_frame(conn, KIND_OUTPUT_SEQ, SEQ_STRUCT.pack(seq) + out_bytes)
            else:
                legacy_seq += 1
                send_frame(conn, KIND_OUTPUT_LEGACY, out_bytes)

            now_t = time.perf_counter()
            # 1) Ajuste automatico de bloque/contexto solo en modo automatico.
            if auto_config:
                obs = adaptive.observe(
                    details["process_ms"],
                    proc.block_ms_effective,
                    now_t,
                    skipped=details["skipped"],
                )
                apply_adaptation(obs, now_t)
            # 2) Recomendacion automatica de pitch (una vez, tras ventana estable).
            #    Es independiente del modo de bloque/contexto: si el usuario la activa,
            #    se aplica una recomendacion bloqueada; si no, se respeta el valor manual.
            if pitch_auto and not details["skipped"]:
                pchange = pitch_advisor.observe(
                    details.get("f0_median_hz"),
                    details.get("f0_voiced_ratio", 0.0),
                    proc.block_ms_effective,
                )
                if pchange and pchange.get("changed"):
                    set_pitch(rvc, pchange["pitch_used"])
                    send_json(
                        conn,
                        {
                            "type": "reconfigured",
                            "kind": "pitch",
                            **pchange,
                            "pitch_used": int(rvc.f0_up_key),
                            "pitch": pitch_advisor.snapshot(),
                            "f0_method": f0_method,
                            "auto_config": adaptive.snapshot(),
                        },
                    )
                    log(conn, f"Pitch automatico: {pchange.get('reason', '')}")
            emit_stats(now_t)
        return 0
    except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
        return 0
    except Exception as exc:
        traceback.print_exc()
        try:
            send_json(conn, {"type": "error", "message": f"{type(exc).__name__}: {exc}", "fatal": True})
        except Exception:
            pass
        return 1
    finally:
        try:
            conn.close()
        except Exception:
            pass


if __name__ == "__main__":
    sys.exit(run())
