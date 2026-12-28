"""Valida un modelo RVC (.pth) y un indice FAISS (.index) opcionales.

Uso: python -s inspect_model.py <modelo.pth> [indice.index]
Salida: una linea `PAR2_JSON {...}`.
"""
import contextlib
import io
import json
import os
import sys
from pathlib import Path

PREFIX = "PAR2_JSON "


def inspect_model(model_path: str, index_path: str | None = None):
    import torch

    path = Path(model_path).expanduser().resolve()
    result = {
        "ok": False,
        "model_path": str(path),
        "valid": False,
        "version": None,
        "sample_rate": None,
        "f0": None,
        "info": None,
        "speaker_count": None,
        "speakers": [],
        "has_pitch": False,
        "index_path": None,
        "index_valid": False,
        "index_vectors": 0,
        "error": None,
    }
    if not path.is_file():
        result["error"] = "El archivo del modelo no existe."
        return result
    if path.stat().st_size < 1024 * 64:
        result["error"] = "El archivo es demasiado pequeno para ser un modelo RVC valido."
        return result
    try:
        try:
            ckpt = torch.load(str(path), map_location="cpu", weights_only=True)
        except Exception:
            ckpt = torch.load(str(path), map_location="cpu", weights_only=False)
        if not isinstance(ckpt, dict):
            raise ValueError("El checkpoint no es un diccionario RVC.")
        weight = ckpt.get("weight")
        if not isinstance(weight, dict) or "emb_g.weight" not in weight:
            raise ValueError("Falta la tabla weight/emb_g.weight (no es un modelo RVC).")
        config = ckpt.get("config")
        if not isinstance(config, (list, tuple)) or len(config) < 3:
            raise ValueError("El checkpoint no contiene una configuracion de sintetizador valida.")
        emb = weight["emb_g.weight"]
        speaker_count = int(emb.shape[0])

        def _parse_sr(raw, fallback):
            try:
                if isinstance(raw, (int, float)):
                    return int(raw)
                if isinstance(raw, str):
                    text = raw.strip().lower()
                    if text.endswith("k"):
                        return int(float(text[:-1]) * 1000)
                    return int(float(text))
            except Exception:
                pass
            try:
                return int(fallback)
            except Exception:
                return 40000

        sample_rate = _parse_sr(ckpt.get("sr"), config[-1])
        version = str(ckpt.get("version") or "v1")
        if version not in ("v1", "v2"):
            raise ValueError(f"Version de modelo no soportada: {version}")
        speakers = []
        for item in ckpt.get("speaker_info", []) or []:
            try:
                sid = int(item.get("id"))
                name = str(item.get("name"))
                if 0 <= sid < speaker_count and name:
                    speakers.append({"id": sid, "name": name})
            except Exception:
                continue
        speakers.sort(key=lambda s: s["id"])
        f0 = ckpt.get("f0")
        if f0 is None:
            f0 = int(any(str(k).startswith("enc_p.") and "f0" in str(k).lower() for k in weight))
        result.update(
            {
                "valid": True,
                "version": version,
                "sample_rate": sample_rate,
                "f0": int(f0) if f0 is not None else 1,
                "has_pitch": bool(int(f0 or 0)),
                "info": str(ckpt.get("info") or ""),
                "speaker_count": speaker_count,
                "speakers": speakers,
            }
        )
    except Exception as exc:
        result["error"] = f"Modelo RVC invalido: {type(exc).__name__}: {exc}"
        return result

    if index_path:
        ipath = Path(index_path).expanduser().resolve()
        result["index_path"] = str(ipath)
        if not ipath.is_file():
            result["error"] = "El indice FAISS indicado no existe."
            result["valid"] = False
            return result
        try:
            import faiss

            index = faiss.read_index(str(ipath))
            vectors = int(index.ntotal)
            dim = int(index.d)
            if vectors <= 0:
                raise ValueError("El indice no contiene vectores.")
            expected_dim = 768 if result["version"] == "v2" else 256
            if dim != expected_dim:
                raise ValueError(f"Dimension del indice {dim} incompatible con modelo {result['version']} (esperado {expected_dim}).")
            result["index_valid"] = True
            result["index_vectors"] = vectors
        except Exception as exc:
            result["error"] = f"Indice FAISS invalido: {type(exc).__name__}: {exc}"
            result["valid"] = False
            return result

    result["ok"] = True
    return result


if __name__ == "__main__":
    out = {"ok": False, "valid": False, "error": "Argumentos insuficientes."}
    try:
        if len(sys.argv) >= 2:
            with contextlib.redirect_stdout(io.StringIO()):
                out = inspect_model(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 and sys.argv[2] else None)
        else:
            out = {"ok": False, "valid": False, "error": "Uso: inspect_model.py <modelo.pth> [indice.index]"}
    except Exception as exc:
        out = {"ok": False, "valid": False, "error": f"{type(exc).__name__}: {exc}"}
    print(PREFIX + json.dumps(out, ensure_ascii=False), flush=True)
    sys.exit(0 if out.get("ok") else 1)
