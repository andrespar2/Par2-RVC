"""Sonda de capacidades del motor Par2 RVC.

Imprime una unica linea `PAR2_JSON {...}` por stdout. Los mensajes de librerias
se redirigen a stderr para no contaminar el protocolo con Rust.
"""
import contextlib
import json
import os
import platform
import shutil
import sys
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parent
ENGINE_DIR = WORKER_DIR.parent
RVC_DIR = ENGINE_DIR / "rvc"
RESULT_PREFIX = "PAR2_JSON "


def _probe():
    result = {
        "ok": True,
        "python": platform.python_version(),
        "python_executable": sys.executable,
        "platform": platform.platform(),
        "engine_dir": str(ENGINE_DIR),
        "rvc_dir": str(RVC_DIR),
        "rvc_present": RVC_DIR.is_dir(),
        "torch": None,
        "cuda_available": False,
        "cuda_device_count": 0,
        "cuda_devices": [],
        "directml_available": False,
        "directml_error": None,
        "inference_device": "cpu",
        "inference_precision": "fp32",
        "ffmpeg": None,
        "assets": {},
        "missing_assets": [],
    }
    os.chdir(RVC_DIR if RVC_DIR.is_dir() else WORKER_DIR)
    sys.path.insert(0, str(RVC_DIR))

    asset_paths = {
        "hubert_config": "assets/hubert_base/config.json",
        "hubert_weights": "assets/hubert_base/pytorch_model.bin",
        "astraf0": "assets/astraf0.pt",
        "pretrained_v2_G40k": "assets/pretrained_v2/f0G40k.pth",
        "pretrained_v2_D40k": "assets/pretrained_v2/f0D40k.pth",
        "pretrained_v2_G48k": "assets/pretrained_v2/f0G48k.pth",
        "pretrained_v2_D48k": "assets/pretrained_v2/f0D48k.pth",
        "mute_40k": "logs/mute/0_gt_wavs/mute40k.wav",
        "mute_48k": "logs/mute/0_gt_wavs/mute48k.wav",
        "mute_feature768": "logs/mute/3_feature768/mute.npy",
        "mute_f0": "logs/mute/2a_f0/mute.wav.npy",
        "mute_f0nsf": "logs/mute/2b-f0nsf/mute.wav.npy",
    }
    for key, rel in asset_paths.items():
        present = (RVC_DIR / rel).is_file()
        result["assets"][key] = present
        if not present:
            result["missing_assets"].append(rel)

    ffmpeg = os.environ.get("PAR2RVC_FFMPEG") or shutil.which("ffmpeg")
    ffprobe = os.environ.get("PAR2RVC_FFPROBE") or shutil.which("ffprobe")
    result["ffmpeg"] = ffmpeg if ffmpeg and Path(ffmpeg).is_file() else None
    result["ffprobe"] = ffprobe if ffprobe and Path(ffprobe).is_file() else None
    if not result["ffmpeg"]:
        result["missing_assets"].append("ffmpeg")
    if not result["ffprobe"]:
        result["missing_assets"].append("ffprobe")

    try:
        import torch  # noqa: F401

        result["torch"] = torch.__version__
        result["cuda_available"] = bool(torch.cuda.is_available())
        result["cuda_device_count"] = int(torch.cuda.device_count()) if result["cuda_available"] else 0
        if result["cuda_available"]:
            for i in range(result["cuda_device_count"]):
                try:
                    result["cuda_devices"].append(
                        {
                            "index": i,
                            "name": torch.cuda.get_device_name(i),
                            "memory_mb": int(torch.cuda.get_device_properties(i).total_memory / 1048576),
                        }
                    )
                except Exception as exc:  # pragma: no cover - hardware dependent
                    result["cuda_devices"].append({"index": i, "name": str(exc), "memory_mb": 0})
    except Exception as exc:
        result["torch_error"] = str(exc)

    # DirectML es experimental y su inicializacion puede tardar decenas de segundos en algunas
    # GPU. Solo se sondea cuando el usuario lo pide (refresco manual de la sonda / modo GPU).
    if os.environ.get("PAR2RVC_PROBE_DIRECTML") == "1":
        try:
            import torch_directml

            device = torch_directml.device(torch_directml.default_device())
            probe = torch.ones(4, dtype=torch.float32).to(device)
            _ = (probe + 1).cpu()
            result["directml_probed"] = True
            result["directml_available"] = True
            result["directml_device_name"] = str(torch_directml.device_name(torch_directml.default_device()))
        except Exception as exc:
            result["directml_available"] = False
            result["directml_error"] = f"{type(exc).__name__}: {exc}"
    else:
        result["directml_available"] = False
        result["directml_probed"] = False
        result["directml_error"] = "No sondeado (DirectML es experimental; usa Actualizar sonda o el modo GPU)."

    # Modo automatico fiable: CUDA si existe; si no, CPU. DirectML queda como opcion
    # explicita (modo GPU) porque algunas operaciones RVC fallan en ciertas GPUs.
    if result["cuda_available"]:
        result["inference_device"] = "cuda:0"
        result["inference_precision"] = "fp16"
        result["ideal_cuda_device"] = "cuda:0"
    else:
        result["inference_device"] = "cpu"
        result["inference_precision"] = "fp32"
        if result["directml_available"]:
            result["ideal_cuda_device"] = "privateuseone:0"
    return result


if __name__ == "__main__":
    # Las librerias pueden escribir avisos en stdout durante la importacion.
    with contextlib.redirect_stdout(sys.stderr):
        try:
            payload = _probe()
        except Exception as exc:  # pragma: no cover
            payload = {"ok": False, "error": f"{type(exc).__name__}: {exc}"}
    print(RESULT_PREFIX + json.dumps(payload, ensure_ascii=False), flush=True)
