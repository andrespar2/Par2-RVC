"""Sube un recurso a un GitHub Release en streaming (sin cargarlo entero en memoria).

Uso: python upload_release_asset.py <owner> <repo> <release_id> <archivo> [content_type]
Token: variable PAR2RVC_SYNC_TOKEN o `git credential fill` (nunca se imprime).
Salida: una linea JSON con el recurso subido.
"""
import json
import mimetypes
import os
import subprocess
import sys
import time
from pathlib import Path

import requests


def resolve_token() -> str:
    token = os.environ.get("PAR2RVC_SYNC_TOKEN", "").strip()
    if token:
        return token
    proc = subprocess.run(
        ["git", "credential", "fill"],
        input="protocol=https\nhost=github.com\n\n",
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=60,
    )
    for line in proc.stdout.splitlines():
        if line.startswith("password="):
            return line.split("=", 1)[1].strip()
    raise SystemExit("No hay token de GitHub disponible (PAR2RVC_SYNC_TOKEN o Git Credential Manager).")


def main() -> int:
    if len(sys.argv) < 5:
        raise SystemExit("Uso: upload_release_asset.py <owner> <repo> <release_id> <archivo> [content_type]")
    owner, repo, release_id, path = sys.argv[1], sys.argv[2], sys.argv[3], Path(sys.argv[4])
    content_type = sys.argv[5] if len(sys.argv) > 5 else (mimetypes.guess_type(path.name)[0] or "application/octet-stream")
    if not path.is_file():
        raise SystemExit(f"No existe el archivo {path}")
    size = path.stat().st_size
    token = resolve_token()
    headers = {"Authorization": f"Bearer {token}", "User-Agent": "Par2RVC-Release", "Accept": "application/vnd.github+json"}
    api = f"https://api.github.com/repos/{owner}/{repo}/releases/{release_id}"
    # Reutilizar si ya existe un recurso con el mismo nombre y tamano.
    try:
        rel = requests.get(api, headers=headers, timeout=60).json()
        for asset in rel.get("assets", []):
            if asset.get("name") == path.name and asset.get("size") == size and asset.get("state") == "uploaded":
                print(json.dumps({"name": asset["name"], "size": asset["size"], "id": asset["id"], "browser_download_url": asset["browser_download_url"], "reused": True}))
                return 0
    except Exception:
        pass
    url = f"https://uploads.github.com/repos/{owner}/{repo}/releases/{release_id}/assets"
    started = time.time()
    print(f"[upload] {path.name} ({size / 1048576:.1f} MiB)...", file=sys.stderr, flush=True)

    # data=fh: requests calcula Content-Length y envia en streaming (sin cargar el archivo en RAM).
    with path.open("rb") as fh:
        resp = requests.post(
            url,
            params={"name": path.name},
            headers={**headers, "Content-Type": content_type},
            data=fh,
            timeout=(30, 7200),
        )
    if resp.status_code not in (200, 201):
        raise SystemExit(f"GitHub respondio {resp.status_code}: {resp.text[:500]}")
    asset = resp.json()
    if int(asset.get("size", -1)) != size:
        raise SystemExit(f"Tamano inesperado tras subir: {asset.get('size')} != {size}")
    print(f"[upload] {asset['name']} subido en {time.time() - started:.0f}s ({asset['size'] / 1048576:.1f} MiB)", file=sys.stderr, flush=True)
    print(json.dumps({"name": asset["name"], "size": asset["size"], "id": asset["id"], "browser_download_url": asset["browser_download_url"], "reused": False}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
