"""Orquestador de entrenamiento RVC real para Par2 RVC.

Uso: python -s -u training_worker.py <config.json>
Protocolo: lineas `PAR2_EVENT {json}` por stdout. Comandos por stdin: pause, resume, cancel.
Todas las etapas delegan en los modulos oficiales de RVC (preprocess, AstraF0,
HuBERT, train, train_index). No se simula ninguna etapa.
"""
from __future__ import annotations

import ctypes
import glob
import json
import os
import random
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parent
ENGINE_DIR = WORKER_DIR.parent
RVC_DIR = ENGINE_DIR / "rvc"
PREFIX = "PAR2_EVENT "
MAX_EPOCHS = 1200

STOP = threading.Event()
CANCEL = threading.Event()
PAUSED = threading.Event()
LOCK = threading.Lock()
CURRENT_CHILD: subprocess.Popen | None = None
CURRENT_JOB = None
CURRENT_STAGE = "init"
START_TIME = time.time()
LOG_FILE = None


def emit(event: dict):
    print(PREFIX + json.dumps(event, ensure_ascii=False), flush=True)


def log_line(stage: str, message: str, level: str = "info"):
    if LOG_FILE is not None:
        try:
            LOG_FILE.write(f"[{time.strftime('%H:%M:%S')}][{stage}] {message}\n")
            LOG_FILE.flush()
        except Exception:
            pass
    emit({"type": "log", "stage": stage, "level": level, "message": message[:1200]})


def emit_stage(stage: str, status: str, progress: float = 0.0, message: str = ""):
    emit(
        {
            "type": "stage",
            "stage": stage,
            "status": status,
            "progress": round(max(0.0, min(1.0, progress)), 4),
            "message": message,
            "elapsed_seconds": round(time.time() - START_TIME, 1),
        }
    )


# ---------------------------------------------------------------------------
# Control de pausa / cancelacion (Windows, sin taskkill: Job Objects + WinAPI)
# ---------------------------------------------------------------------------
if os.name == "nt":
    _ntdll = ctypes.WinDLL("ntdll")
    _kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _PROCESS_SUSPEND_RESUME = 0x0800
    _PROCESS_SET_QUOTA = 0x0100
    _PROCESS_TERMINATE = 0x0001
    _JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x00002000

    class _JOBOBJECT_BASIC_LIMIT_INFORMATION(ctypes.Structure):
        _fields_ = [
            ("PerProcessUserTimeLimit", ctypes.c_int64),
            ("PerJobUserTimeLimit", ctypes.c_int64),
            ("LimitFlags", ctypes.c_uint32),
            ("MinimumWorkingSetSize", ctypes.c_size_t),
            ("MaximumWorkingSetSize", ctypes.c_size_t),
            ("ActiveProcessLimit", ctypes.c_uint32),
            ("Affinity", ctypes.c_void_p),
            ("PriorityClass", ctypes.c_uint32),
            ("SchedulingClass", ctypes.c_uint32),
        ]

    class _IO_COUNTERS(ctypes.Structure):
        _fields_ = [
            ("ReadOperationCount", ctypes.c_uint64),
            ("WriteOperationCount", ctypes.c_uint64),
            ("OtherOperationCount", ctypes.c_uint64),
            ("ReadTransferCount", ctypes.c_uint64),
            ("WriteTransferCount", ctypes.c_uint64),
            ("OtherTransferCount", ctypes.c_uint64),
        ]

    class _JOBOBJECT_EXTENDED_LIMIT_INFORMATION(ctypes.Structure):
        _fields_ = [
            ("BasicLimitInformation", _JOBOBJECT_BASIC_LIMIT_INFORMATION),
            ("IoInfo", _IO_COUNTERS),
            ("ProcessMemoryLimit", ctypes.c_size_t),
            ("JobMemoryLimit", ctypes.c_size_t),
            ("PeakProcessMemoryUsed", ctypes.c_size_t),
            ("PeakJobMemoryUsed", ctypes.c_size_t),
        ]

    _kernel32.CreateJobObjectW.restype = ctypes.c_void_p
    _kernel32.CreateJobObjectW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p]
    _kernel32.SetInformationJobObject.argtypes = [
        ctypes.c_void_p,
        ctypes.c_int,
        ctypes.c_void_p,
        ctypes.c_uint32,
    ]
    _kernel32.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    _kernel32.TerminateJobObject.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
    _kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    _kernel32.OpenProcess.restype = ctypes.c_void_p
    _kernel32.OpenProcess.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_uint32]
    _kernel32.GetStdHandle.restype = ctypes.c_void_p
    _kernel32.GetStdHandle.argtypes = [ctypes.c_uint32]
    _kernel32.ReadFile.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.c_void_p,
    ]
    _kernel32.ReadFile.restype = ctypes.c_int
    _kernel32.PeekNamedPipe.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.c_void_p,
    ]
    _kernel32.PeekNamedPipe.restype = ctypes.c_int

    def _suspend(pid: int, suspend: bool):
        handle = _kernel32.OpenProcess(_PROCESS_SUSPEND_RESUME, False, int(pid))
        if not handle:
            return False
        try:
            fn = _ntdll.NtSuspendProcess if suspend else _ntdll.NtResumeProcess
            return int(fn(handle)) == 0
        finally:
            _kernel32.CloseHandle(handle)

    def _assign_job(child_pid: int):
        """Asigna el proceso hijo a un Job Object con KILL_ON_JOB_CLOSE.

        Asi el hijo y todos sus descendientes (p. ej. workers del DataLoader) mueren juntos
        al cerrar el job o al cancelar, sin invocar taskkill.exe.
        """
        job = _kernel32.CreateJobObjectW(None, None)
        if not job:
            return None
        info = _JOBOBJECT_EXTENDED_LIMIT_INFORMATION()
        info.BasicLimitInformation.LimitFlags = _JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not _kernel32.SetInformationJobObject(
            job, 9, ctypes.byref(info), ctypes.sizeof(info)
        ):
            _kernel32.CloseHandle(job)
            return None
        handle = _kernel32.OpenProcess(
            _PROCESS_SET_QUOTA | _PROCESS_TERMINATE, False, int(child_pid)
        )
        if not handle:
            _kernel32.CloseHandle(job)
            return None
        ok = _kernel32.AssignProcessToJobObject(job, handle)
        _kernel32.CloseHandle(handle)
        if not ok:
            _kernel32.CloseHandle(job)
            return None
        return job

    def _terminate_job(job) -> bool:
        if not job:
            return False
        try:
            return bool(_kernel32.TerminateJobObject(job, 1))
        except Exception:
            return False

    def _close_job(job):
        if job:
            try:
                _kernel32.CloseHandle(job)
            except Exception:
                pass

else:  # pragma: no cover

    def _suspend(pid: int, suspend: bool):
        try:
            os.kill(pid, signal.SIGSTOP if suspend else signal.SIGCONT)
            return True
        except Exception:
            return False

    def _assign_job(child_pid: int):
        return None

    def _terminate_job(job) -> bool:
        return False

    def _close_job(job):
        pass


def _handle_control_command(cmd: str):
    if cmd == "pause":
        with LOCK:
            child = CURRENT_CHILD
            if child is not None and child.poll() is None and not PAUSED.is_set():
                if _suspend(child.pid, True):
                    PAUSED.set()
                    emit({"type": "control", "state": "paused", "stage": CURRENT_STAGE})
    elif cmd == "resume":
        with LOCK:
            child = CURRENT_CHILD
            if PAUSED.is_set():
                if child is not None and child.poll() is None:
                    _suspend(child.pid, False)
                PAUSED.clear()
                emit({"type": "control", "state": "running", "stage": CURRENT_STAGE})
    elif cmd == "cancel":
        CANCEL.set()
        with LOCK:
            child = CURRENT_CHILD
            job = CURRENT_JOB
            terminated = _terminate_job(job)
            if child is not None and child.poll() is None and not terminated:
                try:
                    child.kill()
                except Exception:
                    pass
        emit({"type": "control", "state": "cancelling", "stage": CURRENT_STAGE})


def control_reader():
    """Lee comandos de Rust por stdin en un hilo separado sin bloquear el GIL.

    En Windows, una lectura bloqueante de Python (o de ReadFile via ctypes) sobre una
    tuberia mientras el hilo principal importa PyTorch provoca un deadlock: el hilo
    lector retiene el GIL y `import torch` nunca termina (reproducido al lanzar el
    entrenamiento desde la app). La solucion es sondear con `PeekNamedPipe` (no bloqueante)
    y solo leer cuando hay datos, durmiendo brevemente entre sondeos.
    """
    try:
        buf = b""
        if os.name == "nt":
            stdin_handle = _kernel32.GetStdHandle(0xFFFFFFF6)  # STD_INPUT_HANDLE (-10)
            while True:
                available = ctypes.c_uint32(0)
                ok = _kernel32.PeekNamedPipe(
                    stdin_handle, None, 0, None, ctypes.byref(available), None
                )
                if not ok:
                    # stdin no es una tuberia (p. ej. NUL): no hay comandos que leer.
                    return
                if available.value > 0:
                    take = min(int(available.value), 256)
                    raw = ctypes.create_string_buffer(take)
                    read = ctypes.c_uint32(0)
                    ok = _kernel32.ReadFile(
                        stdin_handle, raw, take, ctypes.byref(read), None
                    )
                    if not ok or read.value == 0:
                        return
                    buf += raw.raw[: read.value]
                    while b"\n" in buf:
                        raw_bytes, buf = buf.split(b"\n", 1)
                        cmd = raw_bytes.decode("utf-8", errors="replace").strip().lower()
                        if cmd:
                            _handle_control_command(cmd)
                else:
                    time.sleep(0.05)
        while True:
            chunk = os.read(0, 256)
            if not chunk:
                break
            buf += chunk
            while b"\n" in buf:
                raw_bytes, buf = buf.split(b"\n", 1)
                cmd = raw_bytes.decode("utf-8", errors="replace").strip().lower()
                if cmd:
                    _handle_control_command(cmd)
    except Exception:
        pass


def kill_tree(child: subprocess.Popen | None):
    """Respaldo directo: termina el proceso hijo (el Job Object cubre a sus descendientes)."""
    if child is None:
        return
    try:
        if child.poll() is None:
            child.kill()
    except Exception:
        pass


# ---------------------------------------------------------------------------
# Ejecucion de modulos RVC
# ---------------------------------------------------------------------------
def base_env() -> dict:
    env = os.environ.copy()
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONUNBUFFERED"] = "1"
    env["HF_HUB_OFFLINE"] = "1"
    env["TRANSFORMERS_OFFLINE"] = "1"
    env["GRADIO_ANALYTICS_ENABLED"] = "False"
    # Asegura ffmpeg/ffprobe del paquete portable
    extra = env.get("PAR2RVC_FFMPEG_DIR")
    if extra:
        env["PATH"] = extra + os.pathsep + env.get("PATH", "")
    return env


def _parse_numbers(text: str):
    m = re.search(r"(\d+)\s*/\s*(\d+)", text)
    if m:
        a, b = int(m.group(1)), int(m.group(2))
        if b > 0 and 0 <= a <= b:
            return a / b
    return None


class StageError(RuntimeError):
    def __init__(self, stage: str, code: int, detail: str):
        super().__init__(f"Etapa {stage} fallo (codigo {code}): {detail}")
        self.stage = stage
        self.code = code
        self.detail = detail


class StageCancelled(RuntimeError):
    def __init__(self, stage: str):
        super().__init__(f"Etapa {stage} cancelada por el usuario")
        self.stage = stage


def run_stage(stage: str, args: list[str], total_weight: float, on_line=None, allow_fail_codes=(0,)):
    """Ejecuta un modulo RVC, reenvia eventos y devuelve (codigo, salida).

    El avance de etapas genericas se emite como fraccion 0..1 (Rust aplica los pesos).
    La etapa `train` usa exclusivamente eventos estructurados `PAR2_PROGRESS`.
    """
    global CURRENT_CHILD, CURRENT_JOB, CURRENT_STAGE
    _ = total_weight
    if CANCEL.is_set():
        emit_stage(stage, "cancelled", 0.0, "Cancelado por el usuario")
        raise StageCancelled(stage)
    while PAUSED.is_set() and not CANCEL.is_set():
        time.sleep(0.1)
    if CANCEL.is_set():
        emit_stage(stage, "cancelled", 0.0, "Cancelado por el usuario")
        raise StageCancelled(stage)
    CURRENT_STAGE = stage
    emit_stage(stage, "running", 0.0, f"Iniciando etapa {stage}")
    cmd = [sys.executable, "-s", "-u"] + args
    log_line(stage, "$ " + " ".join(args[:10]) + (" ..." if len(args) > 10 else ""))
    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    child = subprocess.Popen(
        cmd,
        cwd=str(RVC_DIR),
        env=base_env(),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
        creationflags=creationflags,
    )
    job = _assign_job(child.pid)
    with LOCK:
        CURRENT_CHILD = child
        CURRENT_JOB = job
        if PAUSED.is_set() and not CANCEL.is_set():
            _suspend(child.pid, True)
    tail: list[str] = []
    last_emit = 0.0
    read_error: str | None = None
    try:
        assert child.stdout is not None
        while True:
            try:
                raw = child.stdout.readline()
            except Exception as exc:  # canal roto por un cierre abrupto del hijo
                read_error = f"{type(exc).__name__}: {exc}"
                break
            if raw == "":
                break
            line = raw.rstrip("\r\n")
            if not line:
                continue
            tail.append(line)
            if len(tail) > 80:
                tail.pop(0)
            if line.startswith("PAR2_PROGRESS "):
                # Telemetria estructurada del motor: la procesa on_line, no se duplica como log.
                if on_line is not None:
                    try:
                        on_line(line)
                    except Exception:
                        pass
                continue
            log_line(stage, line)
            if on_line is not None:
                try:
                    on_line(line)
                except Exception:
                    pass
            now = time.time()
            frac = _parse_numbers(line)
            if stage != "train" and frac is not None and now - last_emit > 0.4:
                last_emit = now
                emit(
                    {
                        "type": "stage_progress",
                        "stage": stage,
                        "progress": round(min(1.0, max(0.0, frac)), 4),
                        "message": line[:240],
                        "elapsed_seconds": round(now - START_TIME, 1),
                    }
                )
    finally:
        if read_error:
            log_line(stage, f"Aviso leyendo la salida del proceso: {read_error}", "warning")
        # Esperar al proceso; si sigue vivo (p. ej. canal roto), terminar su arbol.
        try:
            code = child.poll()
        except Exception:
            code = None
        if code is None:
            try:
                code = child.wait(timeout=5)
            except Exception:
                _terminate_job(job)
                kill_tree(child)
                try:
                    code = child.wait(timeout=15)
                except Exception:
                    code = -1
        with LOCK:
            CURRENT_CHILD = None
            CURRENT_JOB = None
        # Cerrar el Job Object con KILL_ON_JOB_CLOSE garantiza que no queden descendientes.
        _close_job(job)
        if PAUSED.is_set() and CANCEL.is_set():
            PAUSED.clear()
    if CANCEL.is_set():
        emit_stage(stage, "cancelled", 0.0, "Cancelado por el usuario")
        raise StageCancelled(stage)
    if code not in allow_fail_codes:
        emit_stage(stage, "error", 0.0, f"La etapa {stage} fallo (codigo {code})")
        raise StageError(stage, code, tail[-1] if tail else "Sin salida del motor")
    emit_stage(stage, "done", 1.0, f"Etapa {stage} completada")
    return code, "\n".join(tail)


# ---------------------------------------------------------------------------
# Preparacion de filelist/config (misma logica que la WebUI oficial)
# ---------------------------------------------------------------------------
def prepare_training_files(exp_dir: Path, cfg: dict) -> None:
    from train.feature_cache import training_names

    version = cfg["version"]
    sr = int(cfg["sample_rate"])
    sr_label = "40k" if sr == 40000 else "48k"
    names = sorted(training_names(Path(exp_dir), version))
    if not names:
        raise RuntimeError(
            "No hay clips utilizables con caracteristicas completas. "
            "Comprueba que los audios duren al menos el segmento configurado."
        )
    feature_dir = Path(exp_dir) / ("3_feature256" if version == "v1" else "3_feature768")
    gt_dir = Path(exp_dir) / "0_gt_wavs"
    f0_dir = Path(exp_dir) / "2a_f0"
    f0nsf_dir = Path(exp_dir) / "2b-f0nsf"
    lines: list[str] = []
    for name in names:
        lines.append(
            f"{gt_dir / (name + '.wav')}|{feature_dir / (name + '.npy')}|"
            f"{f0_dir / (name + '.wav.npy')}|{f0nsf_dir / (name + '.wav.npy')}|0"
        )
    # Muestras de silencio oficiales (2 por epoca, como en la WebUI)
    mute_root = RVC_DIR / "logs" / "mute"
    for _ in range(2):
        lines.append(
            f"{mute_root / '0_gt_wavs' / ('mute' + sr_label + '.wav')}|"
            f"{mute_root / '3_feature768' / 'mute.npy'}|"
            f"{mute_root / '2a_f0' / 'mute.wav.npy'}|"
            f"{mute_root / '2b-f0nsf' / 'mute.wav.npy'}|0"
        )
    random.Random(1234).shuffle(lines)
    (Path(exp_dir) / "filelist.txt").write_text("\n".join(lines), encoding="utf-8")

    config_rel = f"configs/v1/{sr_label}.json" if (version == "v1" or sr_label == "40k") else f"configs/v2/{sr_label}.json"
    config_data = json.loads((RVC_DIR / config_rel).read_text(encoding="utf-8"))
    config_data.pop("speaker_info", None)
    (Path(exp_dir) / "config.json").write_text(
        json.dumps(config_data, ensure_ascii=False, indent=4, sort_keys=True) + "\n", encoding="utf-8"
    )
    log_line("prepare", f"filelist.txt y config.json preparados ({len(names)} clips, {config_rel})")


# ---------------------------------------------------------------------------
# Flujo principal
# ---------------------------------------------------------------------------
def find_index(exp_name: str) -> str | None:
    pattern = str(RVC_DIR / "assets" / "indices" / f"{exp_name}_added_*.index")
    matches = [p for p in glob.glob(pattern) if os.path.isfile(p)]
    if not matches:
        pattern = str(RVC_DIR / "logs" / exp_name / "added_*.index")
        matches = [p for p in glob.glob(pattern) if os.path.isfile(p)]
    if not matches:
        return None
    return max(matches, key=os.path.getmtime)


def detect_cuda() -> bool:
    try:
        import torch

        return bool(torch.cuda.is_available())
    except Exception:
        return False


def export_inference_from_checkpoint(exp_name: str, exp_dir: Path) -> Path:
    """Reconstruye el modelo de inferencia (pesos half sin enc_q) desde el ultimo G_*.pth.

    Se usa como respaldo si train.train reanudo y detecto el entrenamiento ya
    completado sin volver a ejecutar savee, o si el archivo pequeno no existe.
    """
    import torch
    from collections import OrderedDict
    from infer.module.commons import has_pitch_embedding

    candidates = sorted(exp_dir.glob("G_*.pth"), key=lambda p: p.stat().st_mtime)
    if not candidates:
        raise RuntimeError("No hay checkpoint G_*.pth para exportar el modelo de inferencia.")
    src = candidates[-1]
    log_line("export", f"Generando modelo de inferencia desde el checkpoint {src.name}")
    raw = torch.load(str(src), map_location="cpu", weights_only=False)
    state = raw.get("model", raw)
    opt = OrderedDict()
    opt["weight"] = {k: (v.half() if hasattr(v, "half") else v) for k, v in state.items() if "enc_q" not in k}
    config = json.loads((exp_dir / "config.json").read_text(encoding="utf-8"))
    m = config["model"]
    d = config["data"]
    opt["config"] = [
        d["filter_length"] // 2 + 1,
        32,
        m["inter_channels"],
        m["hidden_channels"],
        m["filter_channels"],
        m["n_heads"],
        m["n_layers"],
        m["kernel_size"],
        m["p_dropout"],
        m["resblock"],
        m["resblock_kernel_sizes"],
        m["resblock_dilation_sizes"],
        m["upsample_rates"],
        m["upsample_initial_channel"],
        m["upsample_kernel_sizes"],
        m["spk_embed_dim"],
        m["gin_channels"],
        d["sampling_rate"],
    ]
    epoch_tag = raw.get("iteration", "?")
    opt["info"] = f"{epoch_tag}epoch"
    opt["sr"] = "40k" if int(d["sampling_rate"]) == 40000 else "48k"
    opt["f0"] = has_pitch_embedding(opt["weight"])
    opt["version"] = "v2"
    speaker_info = config.get("speaker_info")
    if speaker_info:
        opt["speaker_info"] = speaker_info
    out = RVC_DIR / "assets" / "weights" / f"{exp_name}.pth"
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_suffix(".tmp.pth")
    torch.save(opt, str(tmp))
    tmp.replace(out)
    return out


def main() -> int:
    global LOG_FILE
    if len(sys.argv) < 2:
        emit({"type": "error", "message": "Uso: training_worker.py <config.json>"})
        return 2
    cfg_path = Path(sys.argv[1])
    cfg = json.loads(cfg_path.read_text(encoding="utf-8-sig"))
    if not RVC_DIR.is_dir():
        emit({"type": "error", "message": "No se encontro el motor RVC en engines/rvc."})
        return 2

    os.chdir(RVC_DIR)
    sys.path.insert(0, str(RVC_DIR))
    # Directorios que RVC espera para guardar modelos e indices (no vienen vacios en el repo).
    for required_dir in ("assets/weights", "assets/indices", "logs"):
        (RVC_DIR / required_dir).mkdir(parents=True, exist_ok=True)
    log_path = Path(cfg["log_path"])
    log_path.parent.mkdir(parents=True, exist_ok=True)
    LOG_FILE = log_path.open("a", encoding="utf-8")
    threading.Thread(target=control_reader, daemon=True).start()

    exp_name = str(cfg["exp_name"])
    raw_dir = Path(cfg["raw_dir"]).resolve()
    exp_dir = RVC_DIR / "logs" / exp_name
    sr = int(cfg["sample_rate"])
    sr_label = "40k" if sr == 40000 else "48k"
    epochs = int(cfg["epochs"])
    batch_size = int(cfg["batch_size"])
    save_every = int(cfg["save_every"])
    version = str(cfg.get("version", "v2"))
    segment_seconds = float(cfg.get("segment_seconds", 3.7))
    requested_device = str(cfg.get("device", "auto")).lower()

    try:
        # Validaciones de motor
        if version != "v2":
            raise ValueError("Esta compilacion del motor solo admite modelos RVC v2.")
        if sr not in (40000, 48000):
            raise ValueError("La frecuencia de muestreo debe ser 40000 o 48000 Hz.")
        if epochs < 1 or epochs > MAX_EPOCHS:
            raise ValueError(f"El motor RVC admite entre 1 y {MAX_EPOCHS} epocas por entrenamiento.")
        if batch_size < 1 or batch_size > 64:
            raise ValueError("El tamano de batch debe estar entre 1 y 64.")
        if save_every < 1 or save_every > epochs:
            raise ValueError("La frecuencia de guardado debe estar entre 1 y el total de epocas.")
        if segment_seconds < 0.5 or segment_seconds > 30:
            raise ValueError("La duracion de segmento debe estar entre 0.5 y 30 segundos.")
        if not raw_dir.is_dir():
            raise ValueError("La carpeta del dataset no existe.")
        if not any(p.is_file() for p in raw_dir.iterdir()):
            raise ValueError("El dataset no contiene archivos de audio.")

        has_cuda = detect_cuda()
        if requested_device == "gpu" and not has_cuda:
            raise RuntimeError(
                "Se solicito GPU/CUDA pero el motor no detecta una GPU NVIDIA con CUDA. "
                "Selecciona CPU o instala el motor CUDA."
            )
        use_cuda = has_cuda and requested_device in ("auto", "gpu")
        if not use_cuda:
            # Si se pidio CPU (o no hay CUDA), ocultar CUDA a los subprocesos para que
            # train.train no seleccione la GPU por device_count() aunque no se pase -g.
            os.environ["CUDA_VISIBLE_DEVICES"] = ""
        log_line(
            "init",
            f"Entrenamiento {exp_name}: sr={sr_label}, epochs={epochs}, batch={batch_size}, "
            f"device={'cuda' if use_cuda else 'cpu'}, resume={bool(cfg.get('resume'))}, cuda={has_cuda}",
        )
        emit(
            {
                "type": "engine",
                "device": "cuda" if use_cuda else "cpu",
                "cuda": has_cuda,
                "directml": False,
                "epochs": epochs,
                "message": "Motor RVC v2 listo",
            }
        )

        # 1. Preprocesado (corta, normaliza, remuestrea y genera 0_gt_wavs / 1_16k_wavs)
        run_stage(
            "preprocess",
            [
                "-m",
                "train.preprocess",
                "--input",
                str(raw_dir),
                "--sr",
                str(sr),
                "--workers",
                str(max(1, int(cfg.get("num_workers", 1)))),
                "--exp-dir",
                str(exp_dir),
                "--seconds",
                str(segment_seconds),
            ],
            0.06,
        )

        # 2. Extraccion de pitch (AstraF0)
        run_stage("pitch", ["-m", "train.dataset.extract_f0", "--exp-dir", str(exp_dir)], 0.12)

        # 3. Extraccion de caracteristicas HuBERT
        if use_cuda:
            hubert_args = [
                "-m",
                "train.dataset.extract_hubert_feature",
                "--device",
                "cuda",
                "--gpu",
                str(int(cfg.get("gpu_index", 0))),
                "--version",
                version,
                "--exp-dir",
                str(exp_dir),
                "--half",
                "true",
            ]
        else:
            hubert_args = [
                "-m",
                "train.dataset.extract_hubert_feature",
                "--device",
                "cpu",
                "--version",
                version,
                "--exp-dir",
                str(exp_dir),
                "--half",
                "false",
            ]
        run_stage("hubert", hubert_args, 0.17)

        # 4. filelist + config.json
        emit_stage("prepare", "running", 0.0, "Preparando filelist y configuracion")
        prepare_training_files(exp_dir, cfg)
        emit_stage("prepare", "done", 1.0, "Lista de entrenamiento preparada")

        # 5. Entrenamiento: progreso real desde eventos estructurados de train.train
        # (epocas, batches, perdidas, checkpoints). Sin temporizadores ni formulas basadas
        # solo en tiempo: la fraccion siempre sale de lo que el motor ha completado.
        train_state = {
            "epoch": 0,
            "total_epochs": epochs,
            "batch": 0,
            "total_batches": 0,
            "fraction": 0.0,
            "losses": {},
        }

        def emit_train_progress(checkpoint=None):
            st = train_state
            total_b = int(st["total_batches"] or 0)
            epoch = int(st["epoch"])
            frac = max(0.0, min(1.0, float(st["fraction"])))
            elapsed = time.time() - START_TIME
            eta = None
            if frac >= 0.02 and elapsed >= 1.0:
                eta = round(elapsed * (1.0 - frac) / frac, 1)
            payload = {
                "type": "progress",
                "stage": "train",
                "epoch": epoch,
                "total_epochs": int(st["total_epochs"]),
                "batch": int(st["batch"]),
                "total_batches": total_b,
                "epoch_fraction": round(min(1.0, st["batch"] / total_b), 4) if total_b else 0.0,
                "progress": round(frac, 4),
                "elapsed_seconds": round(elapsed, 1),
                "eta_seconds": eta,
            }
            payload.update(st["losses"])
            if checkpoint is not None:
                payload["checkpoint"] = checkpoint
            emit(payload)

        def on_train_line(line: str):
            if not line.startswith("PAR2_PROGRESS "):
                return
            try:
                data = json.loads(line[len("PAR2_PROGRESS "):])
            except Exception:
                return
            if not isinstance(data, dict):
                return
            ev = str(data.get("event", ""))
            st = train_state
            total_epochs = int(data.get("total_epochs") or st["total_epochs"] or epochs)
            st["total_epochs"] = total_epochs
            if data.get("total_batches"):
                st["total_batches"] = int(data["total_batches"])
            if ev == "resume":
                log_line(
                    "train",
                    f"Reanudando desde el ultimo checkpoint (epoca {data.get('saved_epoch', '?')})",
                )
                return
            if ev == "already_trained":
                st["epoch"] = int(data.get("epoch") or total_epochs)
                st["batch"] = int(st["total_batches"] or 0)
                st["fraction"] = min(1.0, st["epoch"] / max(1, total_epochs))
                log_line(
                    "train",
                    f"El modelo ya estaba entrenado ({st['epoch']}/{total_epochs} epocas); se omite el reentrenamiento",
                )
                emit_train_progress()
                return
            if ev == "epoch_start":
                st["epoch"] = int(data.get("epoch") or 1)
                st["batch"] = 0
                st["fraction"] = (st["epoch"] - 1) / max(1, total_epochs)
                log_line(
                    "train",
                    f"Iniciando epoca {st['epoch']} de {total_epochs} ({st['total_batches']} batches)",
                )
                emit_train_progress()
                return
            if ev == "batch":
                st["epoch"] = int(data.get("epoch") or st["epoch"])
                tb = int(data.get("total_batches") or st["total_batches"] or 0)
                st["total_batches"] = tb
                st["batch"] = int(data.get("batch") or 0)
                for key in ("loss_disc", "loss_gen", "loss_fm", "loss_mel", "loss_kl"):
                    if data.get(key) is not None:
                        st["losses"][key] = data[key]
                if tb > 0:
                    st["fraction"] = ((st["epoch"] - 1) + (st["batch"] / tb)) / max(
                        1, total_epochs
                    )
                emit_train_progress()
                return
            if ev == "epoch_end":
                st["epoch"] = int(data.get("epoch") or st["epoch"])
                st["batch"] = int(st["total_batches"] or 0)
                st["fraction"] = min(1.0, st["epoch"] / max(1, total_epochs))
                log_line(
                    "train",
                    f"Epoca {st['epoch']} de {total_epochs} completada en {data.get('seconds', '?')} s",
                )
                emit_train_progress()
                return
            if ev == "checkpoint":
                cp = {
                    "epoch": int(data.get("epoch") or st["epoch"]),
                    "step": int(data.get("step") or 0),
                    "file": data.get("file") or "",
                    "weights": data.get("weights"),
                }
                log_line(
                    "train",
                    f"Checkpoint guardado: epoca {cp['epoch']} · paso {cp['step']} · {cp['file']}",
                )
                emit_train_progress(checkpoint=cp)
                return
            if ev == "complete":
                st["epoch"] = int(data.get("epoch") or total_epochs)
                st["total_epochs"] = total_epochs
                st["fraction"] = 1.0
                if st["total_batches"]:
                    st["batch"] = int(st["total_batches"])
                log_line(
                    "train",
                    f"Entrenamiento RVC completado: {st['epoch']}/{total_epochs} epocas",
                )
                emit_train_progress()

        train_args = [
            "-m",
            "train.train",
            "-e",
            exp_name,
            "-sr",
            sr_label,
            "-bs",
            str(batch_size),
            "-te",
            str(epochs),
            "-se",
            str(save_every),
            "-l",
            "1" if cfg.get("keep_latest", True) else "0",
            "-c",
            "1" if (use_cuda and cfg.get("cache_gpu", False)) else "0",
            "-sw",
            "1",
            "-v",
            version,
            "-pg",
            f"assets/pretrained_v2/f0G{sr_label}.pth",
            "-pd",
            f"assets/pretrained_v2/f0D{sr_label}.pth",
        ]
        if use_cuda:
            train_args += ["-g", str(int(cfg.get("gpu_index", 0)))]
        emit(
            {
                "type": "progress",
                "stage": "train",
                "epoch": 0,
                "total_epochs": epochs,
                "batch": 0,
                "total_batches": 0,
                "epoch_fraction": 0.0,
                "progress": 0.0,
                "elapsed_seconds": round(time.time() - START_TIME, 1),
                "eta_seconds": None,
            }
        )
        run_stage("train", train_args, 0.58, on_line=on_train_line)

        # 5b. Garantizar el modelo de inferencia (respaldo si el entreno ya estaba completo).
        expected_model = RVC_DIR / "assets" / "weights" / f"{exp_name}.pth"
        if not expected_model.is_file():
            emit_stage("export", "running", 0.0, "Generando modelo de inferencia desde el ultimo checkpoint")
            export_inference_from_checkpoint(exp_name, exp_dir)
            emit_stage("export", "done", 1.0, "Modelo de inferencia generado desde el checkpoint")

        # 6. Indice FAISS
        run_stage(
            "index",
            [
                "-m",
                "train.train_index",
                "--experiment",
                exp_name,
                "--version",
                version,
                "--output",
                "assets/indices",
                "--workers",
                str(max(1, int(cfg.get("num_workers", 1)))),
                "--mode",
                "single",
                "--force",
            ],
            0.05,
        )

        # 7. Verificacion de artefactos
        emit_stage("verify", "running", 0.0, "Verificando modelo e indice generados")
        model_path = RVC_DIR / "assets" / "weights" / f"{exp_name}.pth"
        if not model_path.is_file() or model_path.stat().st_size < 1024 * 64:
            raise RuntimeError("El entrenamiento termino pero no se genero el modelo de inferencia.")
        index_path = find_index(exp_name)
        checkpoint_files = sorted(
            [str(p) for p in (exp_dir.glob("G_*.pth"))] + [str(p) for p in (exp_dir.glob("D_*.pth")) if p.is_file()]
        )
        emit_stage("verify", "done", 1.0, "Modelo e indice verificados")
        total_elapsed = round(time.time() - START_TIME, 1)
        result = {
            "type": "result",
            "status": "ok",
            "model_path": str(model_path),
            "index_path": index_path or "",
            "experiment_dir": str(exp_dir),
            "checkpoint_files": checkpoint_files,
            "epochs": epochs,
            "sample_rate": sr,
            "version": version,
            "device": "cuda" if use_cuda else "cpu",
            "total_elapsed_seconds": total_elapsed,
            "worker_version": "1.0.0",
        }
        emit(result)
        return 0
    except StageCancelled as exc:
        log_line(exc.stage, "Entrenamiento cancelado por el usuario", "warning")
        return 130
    except StageError as exc:
        log_line(exc.stage, str(exc), "error")
        emit({"type": "error", "message": str(exc), "stage": exc.stage})
        return 1
    except Exception as exc:
        log_line(CURRENT_STAGE, f"{type(exc).__name__}: {exc}", "error")
        emit({"type": "error", "message": f"{type(exc).__name__}: {exc}", "stage": CURRENT_STAGE})
        return 1
    finally:
        if CANCEL.is_set():
            log_line(CURRENT_STAGE, "Entrenamiento cancelado por el usuario", "warning")
        if LOG_FILE is not None:
            try:
                LOG_FILE.close()
            except Exception:
                pass


if __name__ == "__main__":
    sys.exit(main())
