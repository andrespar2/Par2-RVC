"""Prueba de integración real del worker de tiempo real (sin dispositivo de audio).

Lanza engines/worker/realtime_worker.py, se conecta por TCP, carga un modelo RVC
y envia bloques PCM de 16 kHz de un WAV real; comprueba que devuelve audio
convertido finito y con la longitud esperada.

Uso:
  python tests/integration/realtime_worker_smoke.py --model <pth> --index <index> --input <wav16k> [--blocks 3] [--cpu]
"""
from __future__ import annotations

import argparse
import json
import math
import os
import queue
import socket
import struct
import subprocess
import sys
import threading
import time
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ENGINE = ROOT / "engines"
PYTHON = ENGINE / "runtime" / "python" / "python.exe"
WORKER = ENGINE / "worker" / "realtime_worker.py"
RVC = ENGINE / "rvc"


def send_frame(sock, kind, payload):
    sock.sendall(struct.pack("<BI", kind, len(payload)) + payload)


def recv_exact(sock, n):
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            return None
        buf.extend(chunk)
    return bytes(buf)


def recv_frame(sock):
    header = recv_exact(sock, 5)
    if header is None:
        return None, None
    kind, length = struct.unpack("<BI", header)
    payload = recv_exact(sock, length) if length else b""
    return kind, payload


def load_wav_16k(path: str):
    with wave.open(path, "rb") as w:
        if w.getsampwidth() != 2:
            raise SystemExit("El WAV de prueba debe ser PCM 16 bits")
        if w.getframerate() != 16000:
            raise SystemExit(f"El WAV de prueba debe ser 16 kHz (es {w.getframerate()})")
        if w.getnchannels() != 1:
            raise SystemExit("El WAV de prueba debe ser mono")
        raw = w.readframes(w.getnframes())
    samples = [v / 32768.0 for v in struct.unpack("<" + "h" * (len(raw) // 2), raw)]
    return samples


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--index", default="")
    ap.add_argument("--input", required=True)
    ap.add_argument("--blocks", type=int, default=3)
    ap.add_argument("--block-ms", type=int, default=400)
    ap.add_argument("--extra-ms", type=int, default=1000)
    ap.add_argument("--device", default="cpu", choices=["cpu", "auto", "gpu"])
    ap.add_argument("--index-rate", type=float, default=0.5)
    args = ap.parse_args()

    env = os.environ.copy()
    env["PATH"] = str(ENGINE / "runtime" / "bin") + os.pathsep + env.get("PATH", "")
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    env["PAR2RVC_FFMPEG_DIR"] = str(ENGINE / "runtime" / "bin")
    t0 = time.time()
    proc = subprocess.Popen(
        [str(PYTHON), "-s", "-u", str(WORKER)],
        cwd=str(RVC),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
    )
    stdout_lines: "queue.Queue[str]" = queue.Queue()
    logs: list[str] = []
    port_holder = [False]

    def reader():
        assert proc.stdout is not None
        for line in proc.stdout:
            text = line.rstrip("\r\n")
            stdout_lines.put(text)
            if not text.startswith("PAR2_TCP_PORT "):
                logs.append(text)
                if port_holder:
                    print("[worker-out]", text, flush=True)
        stdout_lines.put("__EOF__")

    threading.Thread(target=reader, daemon=True).start()

    port = None
    deadline = time.time() + 60
    while time.time() < deadline:
        try:
            line = stdout_lines.get(timeout=1)
        except queue.Empty:
            if proc.poll() is not None:
                break
            continue
        logs.append(line)
        if not line.startswith("PAR2_TCP_PORT "):
            pass
        if line.startswith("PAR2_TCP_PORT "):
            port = int(line.split()[1])
            port_holder[0] = True
            break
        if line == "__EOF__":
            break
    if port is None:
        print("No se obtuvo el puerto TCP. Salida del worker:")
        print("\n".join(logs[-30:]))
        proc.kill()
        return 2
    print(f"[smoke] worker escuchando en 127.0.0.1:{port}")

    sock = socket.create_connection(("127.0.0.1", port), timeout=30)
    sock.settimeout(420)
    load = {
        "cmd": "load",
        "model_path": str(Path(args.model).resolve()),
        "index_path": str(Path(args.index).resolve()) if args.index else "",
        "pitch": 0,
        "index_rate": args.index_rate,
        "protect": 0.33,
        "formant": 0.0,
        "device_mode": args.device,
        "block_ms": args.block_ms,
        "crossfade_ms": 50,
        "extra_ms": args.extra_ms,
    }
    send_frame(sock, 1, json.dumps(load).encode("utf-8"))
    ready = None
    while True:
        kind, payload = recv_frame(sock)
        if kind is None:
            print("[smoke] conexion cerrada durante la carga")
            print("\n".join(logs[-20:]))
            return 2
        if kind == 1:
            msg = json.loads(payload.decode("utf-8"))
            if msg.get("type") == "ready":
                ready = msg
                break
            if msg.get("type") == "error":
                print("[smoke] error del worker:", msg.get("message"))
                print((msg.get("detail") or "")[-1500:])
                return 2
            if msg.get("type") == "log":
                print("[worker]", msg.get("message"))
    print(f"[smoke] listo en {time.time() - t0:.1f}s: {json.dumps({k: ready[k] for k in ('tgt_sr', 'block_frame', 'block_frame_16k', 'block_ms_effective', 'latency_hint_ms', 'device') if k in ready})}")

    block_16k = int(ready["block_frame_16k"])
    block_out = int(ready["block_frame"])
    samples = load_wav_16k(args.input)
    needed = block_16k * args.blocks
    if len(samples) < needed:
        samples = samples + [0.0] * (needed - len(samples))
    results = []
    stats = {}
    for b in range(args.blocks):
        block = samples[b * block_16k : (b + 1) * block_16k]
        payload = struct.pack("<" + "f" * len(block), *block)
        t_send = time.perf_counter()
        send_frame(sock, 2, payload)
        out = None
        while out is None:
            kind, data = recv_frame(sock)
            if kind is None:
                raise RuntimeError("El worker cerro la conexion antes de devolver audio")
            if kind == 1:
                msg = json.loads(data.decode("utf-8"))
                if msg.get("type") == "error":
                    raise RuntimeError("Error del worker: " + str(msg.get("message")))
                if msg.get("type") == "stats":
                    stats = msg
                continue
            if kind == 3:
                out = struct.unpack("<" + "f" * (len(data) // 4), data)
        elapsed_ms = (time.perf_counter() - t_send) * 1000
        finite = all(math.isfinite(x) for x in out)
        peak = max(abs(x) for x in out) if out else 0.0
        rms = math.sqrt(sum(x * x for x in out) / max(1, len(out)))
        results.append({"block": b, "out_samples": len(out), "expected": block_out, "finite": finite, "peak": round(peak, 5), "rms": round(rms, 6), "wall_ms": round(elapsed_ms, 1), "worker_infer_ms": stats.get("infer_ms")})
        print(f"[smoke] bloque {b}: {len(out)} muestras, rms={rms:.5f}, peak={peak:.5f}, infer={stats.get('infer_ms')} ms, pared={elapsed_ms:.0f} ms")

    try:
        send_frame(sock, 1, json.dumps({"cmd": "stop"}).encode("utf-8"))
    except OSError:
        pass
    sock.close()
    try:
        code = proc.wait(timeout=15)
    except subprocess.TimeoutExpired:
        proc.kill()
        code = proc.wait()
    ok = all(r["out_samples"] == r["expected"] and r["finite"] for r in results) and any(r["rms"] > 1e-5 for r in results)
    summary = {"ok": ok, "ready": ready, "blocks": results, "worker_exit": code, "elapsed_s": round(time.time() - t0, 1)}
    print("PAR2_SMOKE_RESULT " + json.dumps(summary, ensure_ascii=False))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
