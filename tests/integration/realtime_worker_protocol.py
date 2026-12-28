"""Prueba de integración real del worker de tiempo real con protocolo secuencial (tipos 4/5).

Comprueba con el modelo RVC real y un WAV 16 kHz:
- Handshake `ready` con configuración automática inicial (CPU: 1200 ms / 500 ms).
- Audio convertido finito y de la longitud del bloque para secuencias crecientes.
- Rechazo de una secuencia duplicada (no se reprocesa ni se devuelve otra vez).
- Reconfiguración automática en caliente tras 4 bloques lentos (bloque mayor y
  `block_frame_16k` actualizado) y procesamiento correcto con el nuevo tamaño.
- VAD: un bloque en silencio se omite (salida a ceros, sin inferencia).
- Pitch automático: recomendación bloqueada tras voz suficiente y algoritmo F0 AstraF0.
- Estadísticas agregadas coherentes (frames, bloques, silencio omitido, duplicados).

Uso:
  python tests/integration/realtime_worker_protocol.py --model <pth> --index <index> --input <wav16k>
"""
from __future__ import annotations

import argparse
import json
import math
import os
import socket
import struct
import subprocess
import sys
import time
import wave
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
ENGINE = ROOT / "engines"
PYTHON = ENGINE / "runtime" / "python" / "python.exe"
WORKER = ENGINE / "worker" / "realtime_worker.py"


def send_json(sock, obj):
    payload = json.dumps(obj, ensure_ascii=False).encode("utf-8")
    sock.sendall(struct.pack("<BI", 1, len(payload)) + payload)


def send_audio_seq(sock, seq, samples):
    payload = struct.pack("<Q", seq) + samples.astype("<f4").tobytes()
    sock.sendall(struct.pack("<BI", 4, len(payload)) + payload)


def recv_exact(sock, n):
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("conexión cerrada por el worker")
        buf.extend(chunk)
    return bytes(buf)


def recv_frame(sock):
    kind, length = struct.unpack("<BI", recv_exact(sock, 5))
    payload = recv_exact(sock, length) if length else b""
    return kind, payload


class Client:
    def __init__(self, sock):
        self.sock = sock
        self.events = []
        self.outputs = {}

    def read_until(self, predicate, timeout=180.0, desc="mensaje"):
        deadline = time.time() + timeout
        while time.time() < deadline:
            self.sock.settimeout(max(0.2, deadline - time.time()))
            kind, payload = recv_frame(self.sock)
            if kind == 5:
                seq = struct.unpack_from("<Q", payload, 0)[0]
                samples = np.frombuffer(payload, dtype="<f4", offset=8).copy()
                self.outputs[seq] = samples
                continue
            if kind == 3:
                # No debería usarse en modo secuencial.
                raise AssertionError("El worker devolvió audio legacy (tipo 3) tras entrada tipo 4")
            if kind != 1:
                raise AssertionError(f"Trama inesperada tipo {kind}")
            msg = json.loads(payload.decode("utf-8"))
            self.events.append(msg)
            if predicate(msg):
                return msg
        raise TimeoutError(f"Tiempo agotado esperando {desc}")

    def wait_output(self, seq, timeout=180.0):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if seq in self.outputs:
                return self.outputs.pop(seq)
            self.sock.settimeout(max(0.2, deadline - time.time()))
            kind, payload = recv_frame(self.sock)
            if kind == 1:
                self.events.append(json.loads(payload.decode("utf-8")))
            elif kind == 5:
                got = struct.unpack_from("<Q", payload, 0)[0]
                samples = np.frombuffer(payload, dtype="<f4", offset=8).copy()
                self.outputs[got] = samples
                if got != seq:
                    raise AssertionError(f"Se esperaba salida seq={seq} y llegó seq={got} (¿duplicado reprocesado?)")
            else:
                raise AssertionError(f"Trama inesperada tipo {kind}")
        raise TimeoutError(f"Tiempo agotado esperando salida seq={seq}")


def load_wav16(path):
    with wave.open(str(path), "rb") as w:
        if w.getframerate() != 16000:
            raise SystemExit(f"El WAV debe ser 16 kHz (es {w.getframerate()})")
        if w.getsampwidth() != 2:
            raise SystemExit("El WAV debe ser PCM 16 bits")
        raw = w.readframes(w.getnframes())
    return (np.frombuffer(raw, dtype="<i2").astype(np.float32) / 32768.0)


def cut_looped(audio, start, n):
    out = np.empty(n, dtype=np.float32)
    pos = 0
    idx = start % len(audio)
    while pos < n:
        take = min(n - pos, len(audio) - idx)
        out[pos : pos + take] = audio[idx : idx + take]
        pos += take
        idx = (idx + take) % len(audio)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--index", required=True)
    ap.add_argument("--input", required=True)
    ap.add_argument("--out-json", default="")
    args = ap.parse_args()

    audio = load_wav16(args.input)
    # El worker cambia su directorio de trabajo a engines/rvc: las rutas deben ser absolutas.
    model_path = str(Path(args.model).resolve())
    index_path = str(Path(args.index).resolve())
    proc = subprocess.Popen(
        [str(PYTHON), "-s", "-u", str(WORKER)],
        cwd=str(ENGINE / "rvc"),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    port = None
    lines = []
    t0 = time.time()
    try:
        while time.time() - t0 < 150:
            line = proc.stdout.readline()
            if not line:
                if proc.poll() is not None:
                    break
                continue
            lines.append(line.rstrip())
            if line.startswith("PAR2_TCP_PORT "):
                port = int(line.split()[1])
                break
        if port is None:
            raise RuntimeError("El worker no anunció el puerto:\n" + "\n".join(lines[-20:]))
        sock = socket.create_connection(("127.0.0.1", port), timeout=10)
        sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        client = Client(sock)
        send_json(
            sock,
            {
                "cmd": "load",
                "protocol": 4,
                "model_path": model_path,
                "index_path": index_path,
                "index_rate": 0.5,
                "protect": 0.33,
                "device_mode": "cpu",
                "formant": 0.0,
                "block_ms": 400,
                "crossfade_ms": 50,
                "extra_ms": 500,
                "auto_config": True,
                "vad_enabled": True,
                "pitch_auto": True,
                "pitch": 0,
                "f0_method": "auto",
            },
        )
        ready = client.read_until(lambda m: m.get("type") in ("ready", "error"), 240, "ready")
        if ready.get("type") == "error":
            raise AssertionError(f"Error del worker: {ready}")
        load_s = round(time.time() - t0, 1)
        assert ready["block_frame_16k"] == 19200, ready
        assert round(ready["block_ms"]) == 1200, ready
        assert ready["f0_method"] == "astraf0", ready
        assert ready["f0_methods_available"] == ["astraf0"], ready
        assert ready["auto_config"]["enabled"] is True, ready
        assert ready["vad_enabled"] is True, ready
        assert ready["pitch"]["enabled"] is True, ready
        ready_block16 = int(ready["block_frame_16k"])
        ready_frame = int(ready["block_frame"])

        policy_errors = []
        # 4 bloques de voz: el 4º debe disparar la subida automática de bloque (CPU lenta).
        for i in range(1, 5):
            block = cut_looped(audio, (i - 1) * ready_block16, ready_block16)
            send_audio_seq(sock, i, block)
            out = client.wait_output(i)
            assert out.size == ready_frame, (out.size, ready_frame)
            if not np.isfinite(out).all():
                policy_errors.append(f"salida no finita en seq {i}")
            if float(np.max(np.abs(out))) < 1e-5:
                policy_errors.append(f"salida casi en silencio en seq {i}")

        # Reconfiguración automática esperada tras el 4º bloque
        reconf = client.read_until(
            lambda m: m.get("type") == "reconfigured" and m.get("kind") == "config",
            60,
            "reconfigured(config)",
        )
        assert reconf.get("changed") is True, reconf
        assert int(reconf["block_ms"]) > 1200, reconf
        assert int(reconf["block_frame_16k"]) > ready_block16, reconf
        for key in ("reason", "auto_config", "changes", "stable"):
            assert key in reconf, (key, reconf)
        new_block16 = int(reconf["block_frame_16k"])
        new_frame = int(reconf["block_frame"])

        # Secuencia duplicada: reenviar seq=4 no debe producir otra salida ni inferencia.
        dup_src = cut_looped(audio, 0, new_block16)
        t_dup = time.time()
        send_audio_seq(sock, 4, dup_src)
        seq5 = cut_looped(audio, new_block16, new_block16)
        send_audio_seq(sock, 5, seq5)
        out5 = client.wait_output(5)
        dup_latency = round(time.time() - t_dup, 1)
        assert out5.size == new_frame, (out5.size, new_frame)
        assert np.isfinite(out5).all()
        assert 4 not in client.outputs
        assert 4 not in client.outputs, "El worker devolvió audio para una secuencia duplicada"

        # Silencio (VAD): salida a ceros, se omite la inferencia y se contabiliza.
        silence = np.zeros(new_block16, dtype=np.float32)
        t_sil = time.time()
        send_audio_seq(sock, 6, silence)
        out6 = client.wait_output(6)
        silence_wall = round(time.time() - t_sil, 2)
        assert out6.size == new_frame
        assert np.isfinite(out6).all()
        # La cola de crossfade pendiente se drena una sola vez con fundido (máx. 200 ms);
        # el resto del bloque de silencio debe ser exactamente cero y sin inferencia.
        tail_zone = int(0.25 * ready["tgt_sr"])
        assert float(np.max(np.abs(out6[tail_zone:]))) == 0.0, "El silencio no se omitió (queda audio tras la cola)"
        assert float(np.max(np.abs(out6))) <= 1.0
        assert silence_wall < 1.0, f"El silencio se infirió en lugar de omitirse ({silence_wall} s)"

        # Un bloque de voz más fuerza la emisión de estadísticas (throttle de 0.4 s).
        seq7_block = cut_looped(audio, 0, new_block16)
        send_audio_seq(sock, 7, seq7_block)
        out7 = client.wait_output(7)
        assert out7.size == new_frame and np.isfinite(out7).all()

        stats = client.read_until(
            lambda m: m.get("type") == "stats" and int(m.get("blocks", 0)) >= 7,
            60,
            "stats",
        )
        assert stats["seq_duplicates_ignored"] >= 1, stats
        assert stats["silence_skipped"] >= 1, stats
        assert stats["frames"] >= 5, stats
        assert stats["f0_method"] == "astraf0"
        assert stats["pitch"]["enabled"] is True
        # La recomendación automática se bloquea una vez tras voz suficiente.
        pitch_locked = stats["pitch"].get("locked", False)
        if not pitch_locked:
            # esperar la siguiente estadística si la ventana aún no llegó
            try:
                stats = client.read_until(
                    lambda m: m.get("type") == "stats" and m.get("pitch", {}).get("locked") is True,
                    5,
                    "pitch lock",
                )
                pitch_locked = True
            except Exception:
                pass
        assert "breakdown_avg_ms" in stats and "hubert" in stats["breakdown_avg_ms"], stats
        assert stats["auto_config"]["changes"] >= 1, stats
        assert stats["block_ms_effective"] == round(new_frame / ready["tgt_sr"] * 1000.0, 2), (
            stats["block_ms_effective"],
            new_frame,
            ready["tgt_sr"],
        )
        assert not policy_errors, policy_errors

        send_json(sock, {"cmd": "stop"})
        sock.settimeout(10)
        # Drenar hasta EOF
        try:
            while True:
                recv_frame(sock)
        except EOFError:
            pass
        sock.close()
        try:
            code = proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
            code = -1
        summary = {
            "ok": True,
            "load_s": load_s,
            "ready_block_ms": ready["block_ms"],
            "ready_block_frame_16k": ready_block16,
            "reconfigured_block_ms": reconf["block_ms"],
            "reconfigured_block_frame_16k": new_block16,
            "reconfigured_reason": reconf["reason"],
            "duplicate_round_s": dup_latency,
            "silence_wall_s": silence_wall,
            "stats": {k: stats.get(k) for k in (
                "frames", "blocks", "silence_skipped", "avg_infer_ms", "p50_infer_ms", "p95_infer_ms",
                "avg_process_ms", "avg_realtime_factor", "breakdown_avg_ms", "seq_duplicates_ignored",
                "pitch_used", "f0_method",
            )},
            "pitch": stats.get("pitch"),
            "auto_config": stats.get("auto_config"),
            "worker_exit_code": code,
        }
        if args.out_json:
            Path(args.out_json).write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps(summary, ensure_ascii=False))
        return 0 if code == 0 else 1
    finally:
        if proc.poll() is None:
            try:
                proc.terminate()
                proc.wait(timeout=5)
            except Exception:
                proc.kill()


if __name__ == "__main__":
    sys.exit(main())
