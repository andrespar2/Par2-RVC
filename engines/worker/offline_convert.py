"""Envoltorio del CLI oficial de inferencia RVC (infer/cli.py).

Modos de dispositivo:
  - auto: usa CUDA si el motor la expone; si no, fuerza CPU (bloquea DirectML).
  - cpu:  fuerza CPU ocultando CUDA y bloqueando DirectML.
  - gpu:  permite CUDA y, si no hay, DirectML (experimental); RVC elige el mejor.

Uso:
  python -s -u offline_convert.py [--device-mode auto|cpu|gpu] --model ... --input ...
"""
import os
import sys
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parent
RVC_DIR = WORKER_DIR.parent / "rvc"


def main() -> int:
    # RVC imprime mensajes con caracteres Unicode (p. ej. corchetes de estado);
    # forzar UTF-8 evita UnicodeEncodeError cuando la consola usa cp1252.
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass
    argv = sys.argv[1:]
    mode = "auto"
    rest: list[str] = []
    i = 0
    while i < len(argv):
        if argv[i] == "--device-mode" and i + 1 < len(argv):
            mode = argv[i + 1].lower()
            i += 2
        else:
            rest.append(argv[i])
            i += 1
    os.chdir(RVC_DIR)
    sys.path.insert(0, str(RVC_DIR))
    if mode == "cpu":
        # Ocultar CUDA antes de que PyTorch se inicialice en RVC.
        os.environ["CUDA_VISIBLE_DEVICES"] = ""
        # Bloquea la deteccion automatica de DirectML dentro de configs.config.
        sys.modules["torch_directml"] = None  # type: ignore[assignment]
    elif mode == "auto":
        # Modo automatico fiable: CUDA si existe; si no, CPU (DirectML es experimental).
        try:
            import torch

            has_cuda = bool(torch.cuda.is_available())
        except Exception:
            has_cuda = False
        if not has_cuda:
            sys.modules["torch_directml"] = None  # type: ignore[assignment]
    # mode == "gpu": se permite DirectML si no hay CUDA (el usuario lo pidio explicitamente).
    # configs.config parsea sys.argv al importarse; el CLI recibe 'rest' aparte.
    sys.argv = [sys.argv[0]]
    from infer import cli

    return int(cli.main(rest) or 0)


if __name__ == "__main__":
    sys.exit(main())
