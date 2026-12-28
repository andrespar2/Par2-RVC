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
# Control de pausa / cancelacion (Windows)
# ---------------------------------------------------------------------------
if os.name == "nt":
    _ntdll = ctypes.WinDLL("ntdll")
    _kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _PROCESS_SUSPEND_RESUME = 0x0800

    def _suspend(pid: int, suspend: bool):
        handle = _kernel32.OpenProcess(_PROCESS_SUSPEND_RESUME, False, int(pid))
        if not handle:
            return False
        try:
            fn = _ntdll.NtSuspendProcess if suspend else _ntdll.NtResumeProcess
            return int(fn(handle)) == 0
        finally:
            _kernel32.CloseHandle(handle)
else:  # pragma: no cover

    def _suspend(pid: int, suspend: bool):
        try:
            os.kill(pid, signal.SIGSTOP if suspend else signal.SIGCONT)
            return True
        except Exception:
            return False


def control_reader():
    """Lee comandos de Rust por stdin en un hilo separado."""
    try:
        for raw in sys.stdin:
            cmd = raw.strip().lower()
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
                    if child is not None and child.poll() is None:
                        kill_tree(child)
                emit({"type": "control", "state": "cancelling", "stage": CURRENT_STAGE})
    except Exception:
        pass


def kill_tree(child: subprocess.Popen | None):
    if child is None:
        return
    try:
        if os.name == "nt":
            subprocess.run(
                ["taskkill", "/PID", str(child.pid), "/T", "/F"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                timeout=15,
            )
        else:
            child.kill()
    except Exception:
        try:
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


def run_stage(stage: str, args: list[str], total_weight: float, on_line=None, allow_fail_codes=(0,)):
    """Ejecuta un modulo RVC, reenvia eventos y devuelve (codigo, salida)."""
    global CURRENT_CHILD, CURRENT_STAGE
    if CANCEL.is_set():
        return 130, ""
    while PAUSED.is_set() and not CANCEL.is_set():
        time.sleep(0.1)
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
    with LOCK:
        CURRENT_CHILD = child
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
            log_line(stage, line)
            if on_line is not None:
                try:
                    on_line(line)
                except Exception:
                    pass
            now = time.time()
            frac = _parse_numbers(line)
            if frac is not None and now - last_emit > 0.4:
                last_emit = now
                emit(
                    {
                        "type": "stage_progress",
                        "stage": stage,
                        "progress": round(min(1.0, max(0.0, (frac * total_weight))), 4),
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
                kill_tree(child)
                try:
                    code = child.wait(timeout=15)
                except Exception:
                    code = -1
        with LOCK:
            CURRENT_CHILD = None
        if PAUSED.is_set() and CANCEL.is_set():
            PAUSED.clear()
    if CANCEL.is_set():
        emit_stage(stage, "cancelled", 0.0, "Cancelado por el usuario")
        return 130, "\n".join(tail)
    if code not in allow_fail_codes:
        emit_stage(stage, "error", 0.0, f"La etapa {stage} fallo (codigo {code})")
        raise StageError(stage, code, tail[-1] if tail else "Sin salida del motor")
    emit_stage(stage, "done", 1.0, f"Etapa {stage} completada")
    return code, "\n".join(tail)


class StageError(RuntimeError):
    def __init__(self, stage: str, code: int, detail: str):
        super().__init__(f"Etapa {stage} fallo (codigo {code}): {detail}")
        self.stage = stage
        self.code = code
        self.detail = detail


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

        # 5. Entrenamiento
        def on_train_line(line: str):
            nonlocal last_epoch
            m = re.search(r"====>\s*[^:]*:\s*(\d+)\b", line)
            if m:
                last_epoch = max(last_epoch, min(epochs, int(m.group(1))))
                emit_progress()
                return
            m = re.search(
                r"loss_disc=([\d.]+), loss_gen=([\d.]+), loss_fm=([\d.]+),loss_mel=([\d.]+), loss_kl=([\d.]+)",
                line,
            )
            if m:
                loss_state.update(
                    {
                        "loss_disc": float(m.group(1)),
                        "loss_gen": float(m.group(2)),
                        "loss_fm": float(m.group(3)),
                        "loss_mel": float(m.group(4)),
                        "loss_kl": float(m.group(5)),
                    }
                )
                emit_progress()
                return
            m = re.search(r"\[\s*(\d+)%\]", line)
            if m and last_epoch >= 1:
                batch_state["fraction"] = max(0.0, min(0.999, int(m.group(1)) / 100.0))
                emit_progress()

        last_epoch = 0
        loss_state: dict = {}
        batch_state = {"fraction": 0.0}
        last_progress_emit = [0.0]

        def emit_progress(force: bool = False):
            now = time.time()
            if not force and now - last_progress_emit[0] < 0.3:
                return
            last_progress_emit[0] = now
            done = max(0.0, min(1.0, (last_epoch - 1 + batch_state["fraction"]) / epochs)) if last_epoch > 0 else 0.0
            elapsed = now - START_TIME
            eta = None
            trained_fraction = (max(1, last_epoch - 1) + batch_state["fraction"]) / epochs
            if trained_fraction > 0.02:
                eta = round(elapsed * (1.0 - trained_fraction) / trained_fraction, 1)
            emit(
                {
                    "type": "progress",
                    "stage": "train",
                    "epoch": last_epoch,
                    "total_epochs": epochs,
                    "epoch_fraction": round(batch_state["fraction"], 4),
                    "progress": round(done, 4),
                    "elapsed_seconds": round(elapsed, 1),
                    "eta_seconds": eta,
                    **loss_state,
                }
            )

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
                "epoch_fraction": 0.0,
                "progress": 0.0,
                "elapsed_seconds": round(time.time() - START_TIME, 1),
                "eta_seconds": None,
            }
        )
        run_stage("train", train_args, 0.58, on_line=on_train_line)
        emit_progress(force=True)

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
