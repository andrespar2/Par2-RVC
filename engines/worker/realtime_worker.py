"""Worker de conversion de voz RVC en tiempo real para Par2 RVC.

Arquitectura: Rust captura el microfono con CPAL, remuestrea a 16 kHz con Rubato
y envia bloques PCM f32 por TCP loopback. Este proceso ejecuta el pipeline
streaming oficial de RVC (HuBERT + AstraF0 + sintetizador + indice FAISS + SOLA)
y devuelve bloques PCM f32 a la frecuencia del modelo. Rust los remuestrea a la
salida y los reproduce (altavoces o dispositivo virtual como VB-CABLE).

Protocolo TCP: cabecera [tipo u8][longitud u32 LE] + payload.
  tipo 1 = JSON de control/estado
  tipo 2 = audio de entrada f32le mono 16 kHz
  tipo 3 = audio convertido f32le mono a tgt_sr
"""
from __future__ import annotations

import json
import os
import socket
import struct
import sys
import time
import traceback
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parent
ENGINE_DIR = WORKER_DIR.parent
RVC_DIR = ENGINE_DIR / "rvc"
WORKER_VERSION = "1.0.0"

if str(RVC_DIR) not in sys.path:
    sys.path.insert(0, str(RVC_DIR))
os.chdir(RVC_DIR)

import numpy as np  # noqa: E402
import torch  # noqa: E402
import torch.nn.functional as F  # noqa: E402

torch.set_num_threads(max(1, min(4, os.cpu_count() or 1)))


# ---------------------------------------------------------------------------
# Protocolo
# ---------------------------------------------------------------------------
def send_frame(conn: socket.socket, kind: int, payload: bytes):
    conn.sendall(struct.pack("<BI", kind, len(payload)) + payload)


def send_json(conn: socket.socket, obj: dict):
    send_frame(conn, 1, json.dumps(obj, ensure_ascii=False).encode("utf-8"))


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
# Inferencia streaming RVC (adaptada de infer/rtrvc.py con proteccion de consonantes)
# ---------------------------------------------------------------------------
def streaming_infer(rvc, input_wav, block_frame_16k: int, skip_head: int, return_length: int, protect: float):
    from infer.hubert import extract_hubert_features
    from infer.pitch import HOP, SAMPLE_RATE
    from tools.cuda_graph import run_cuda_graph

    t1 = time.perf_counter()
    with torch.no_grad():
        feats = (input_wav.half() if rvc.config.is_half else input_wav.float()).view(1, -1).to(rvc.device)
        padding_mask = torch.BoolTensor(feats.shape).to(rvc.device).fill_(False)
        feats = extract_hubert_features(rvc.model, feats, rvc.version, padding_mask=padding_mask)
        feats = torch.cat((feats, feats[:, -1:, :]), 1)
        feats0 = feats.clone() if (protect < 0.5 and rvc.if_f0 == 1) else None
    t2 = time.perf_counter()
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
    t3 = time.perf_counter()
    p_len = input_wav.shape[0] // HOP
    factor = pow(2, rvc.formant_shift / 12)
    return_length2 = int(np.ceil(return_length * factor))
    pitchf = None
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
    t4 = time.perf_counter()

    feats = F.interpolate(feats.permute(0, 2, 1), scale_factor=2).permute(0, 2, 1)
    feats = feats[:, :p_len, :]
    if feats0 is not None and cache_pitchf is not None:
        feats0 = F.interpolate(feats0.permute(0, 2, 1), scale_factor=2).permute(0, 2, 1)[:, :p_len, :]
        pitchff = cache_pitchf.clone()
        pitchff[cache_pitchf > 0] = 1
        pitchff[cache_pitchf < 1] = protect
        pitchff = pitchff.unsqueeze(-1)
        feats = (feats * pitchff + feats0 * (1 - pitchff)).to(feats0.dtype)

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
    t5 = time.perf_counter()
    return audio_cpu.squeeze(0), (t2 - t1, t3 - t2, t4 - t3, t5 - t4)


class StreamProcessor:
    def __init__(self, rvc, cfg: dict, device_desc: str):
        self.rvc = rvc
        self.tgt_sr = int(rvc.tgt_sr)
        self.zc = self.tgt_sr // 100
        self.protect = float(cfg.get("protect", 0.33))
        self.block_ms = float(cfg.get("block_ms", 250))
        cross_ms = float(cfg.get("crossfade_ms", 50))
        extra_ms = float(cfg.get("extra_ms", 2500))
        # Los tiempos llegan en milisegundos; se redondean a multiplos de zc (10 ms al sr del modelo).
        self.block_frame = max(1, int(round((self.block_ms / 1000.0) * self.tgt_sr / self.zc))) * self.zc
        self.block_frame_16k = 160 * self.block_frame // self.zc
        self.block_ms_effective = self.block_frame / self.tgt_sr * 1000.0
        self.crossfade_frame = max(1, int(round((cross_ms / 1000.0) * self.tgt_sr / self.zc))) * self.zc
        self.sola_buffer_frame = min(self.crossfade_frame, 4 * self.zc)
        self.sola_search_frame = self.zc
        self.extra_frame = int(round((extra_ms / 1000.0) * self.tgt_sr / self.zc)) * self.zc
        self.skip_head = self.extra_frame // self.zc
        self.return_length = (self.block_frame + self.sola_buffer_frame + self.sola_search_frame) // self.zc
        total = self.extra_frame + self.crossfade_frame + self.sola_search_frame + self.block_frame
        self.input_wav = torch.zeros(total, dtype=torch.float32)
        self.input_wav_res = torch.zeros(160 * total // self.zc, dtype=torch.float32)
        self.sola_buffer = torch.zeros(self.sola_buffer_frame, dtype=torch.float32)
        self.sola_den_kernel = torch.ones(1, 1, self.sola_buffer_frame, dtype=torch.float32)
        x = torch.linspace(0.0, 1.0, steps=self.sola_buffer_frame, dtype=torch.float32)
        self.fade_in_window = torch.sin(0.5 * np.pi * x) ** 2
        self.fade_out_window = 1 - self.fade_in_window
        self.device_desc = device_desc
        self.frames = 0
        self.infer_times: list[float] = []
        self.prewarm()

    def prewarm(self):
        try:
            rng = np.random.default_rng(1234)
            noise = (0.001 * rng.standard_normal(self.block_frame_16k)).astype(np.float32)
            self.process(noise)
            self.input_wav.zero_()
            self.input_wav_res.zero_()
            self.sola_buffer.zero_()
            self.rvc.cache_pitch.zero_()
            self.rvc.cache_pitchf.zero_()
        except Exception as exc:
            print(f"[realtime] Precalentamiento omitido: {type(exc).__name__}: {exc}", flush=True)
            traceback.print_exc()

    def process(self, block_16k: np.ndarray):
        n = len(block_16k)
        # 1) Desplazar buffers e insertar el bloque de entrada a 16 kHz.
        self.input_wav[:-self.block_frame] = self.input_wav[self.block_frame:].clone()
        self.input_wav_res[:-n] = self.input_wav_res[n:].clone()
        self.input_wav_res[-n:] = torch.from_numpy(block_16k.astype(np.float32))
        # 2) Inferencia RVC streaming.
        infer_wav, times = streaming_infer(
            self.rvc, self.input_wav_res, self.block_frame_16k, self.skip_head, self.return_length, self.protect
        )
        # 3) SOLA: alinear el inicio del bloque con el buffer de solapamiento.
        head = self.sola_buffer_frame + self.sola_search_frame
        conv_input = infer_wav[None, None, :head]
        cor_nom = F.conv1d(conv_input, self.sola_buffer[None, None, :])
        cor_den = torch.sqrt(F.conv1d(conv_input ** 2, self.sola_den_kernel) + 1e-8)
        sola_offset = int(torch.argmax(cor_nom[0, 0] / cor_den[0, 0]).item())
        infer_wav = infer_wav[sola_offset:]
        infer_wav[: self.sola_buffer_frame] *= self.fade_in_window
        infer_wav[: self.sola_buffer_frame] += self.sola_buffer * self.fade_out_window
        self.sola_buffer[:] = infer_wav[self.block_frame : self.block_frame + self.sola_buffer_frame]
        out = infer_wav[: self.block_frame].clamp(-1.0, 1.0).numpy().astype(np.float32)
        self.frames += 1
        self.infer_times.append(sum(times) * 1000.0)
        if len(self.infer_times) > 20:
            self.infer_times.pop(0)
        return out, sum(times) * 1000.0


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


def run() -> int:
    import contextlib
    import io

    # Cualquier salida accidental de librerias a stdout no debe romper el handshake.
    real_stdout = sys.stdout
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
        if kind != 1:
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
                rvc, desc = load_rvc(request, conn)
        except Exception as exc:
            tail = sink.getvalue()[-1200:]
            log(conn, f"Error cargando RVC: {type(exc).__name__}: {exc}", "error")
            if tail.strip():
                print(tail, flush=True)
            send_json(conn, {"type": "error", "message": f"{type(exc).__name__}: {exc}", "detail": tail})
            return 1
        sink_text = sink.getvalue()
        proc = StreamProcessor(rvc, request, desc)
        if sink_text.strip():
            print(sink_text.strip()[-800:], flush=True)
        send_json(
            conn,
            {
                "type": "ready",
                "tgt_sr": proc.tgt_sr,
                "block_frame": proc.block_frame,
                "block_frame_16k": proc.block_frame_16k,
                "block_ms_effective": round(proc.block_frame / proc.tgt_sr * 1000.0, 2),
                "crossfade_frame": proc.crossfade_frame,
                "sola_buffer_frame": proc.sola_buffer_frame,
                "extra_frame": proc.extra_frame,
                "latency_hint_ms": round(
                    (proc.extra_frame + proc.block_frame + proc.crossfade_frame) / proc.tgt_sr * 1000.0, 1
                ),
                "device": desc,
                "worker_version": WORKER_VERSION,
            },
        )
        log(conn, f"Listo: sr={proc.tgt_sr}, bloque={proc.block_frame} muestras ({proc.block_ms_effective:.1f} ms)")
        last_stats = time.perf_counter()
        while True:
            kind, payload = recv_frame(conn)
            if kind is None:
                break
            if kind == 1:
                cmd = json.loads(payload.decode("utf-8"))
                if cmd.get("cmd") == "stop":
                    break
            elif kind == 2:
                block = np.frombuffer(payload, dtype="<f4")
                if block.size != proc.block_frame_16k:
                    # Ajuste defensivo: rellenar o recortar al tamano de bloque esperado.
                    fixed = np.zeros(proc.block_frame_16k, dtype=np.float32)
                    m = min(block.size, fixed.size)
                    fixed[:m] = block[:m]
                    block = fixed
                try:
                    out, infer_ms = proc.process(block)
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
                send_frame(conn, 3, out.astype("<f4").tobytes())
                now = time.perf_counter()
                if now - last_stats > 0.5:
                    last_stats = now
                    send_json(
                        conn,
                        {
                            "type": "stats",
                            "infer_ms": round(infer_ms, 2),
                            "avg_infer_ms": round(sum(proc.infer_times) / len(proc.infer_times), 2),
                            "realtime_factor": round(infer_ms / (proc.block_ms_effective or 1), 3),
                            "frames": proc.frames,
                        },
                    )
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
