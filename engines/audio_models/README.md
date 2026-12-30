# Modelos de motores de audio abiertos

Los pesos pesados **no se versionan en Git** (ver `.gitignore`); se descargan con
`scripts/download_audio_models.ps1`, que verifica tamaño y SHA-256, y `scripts/build_portable.ps1`
los copia al paquete portable para que la aplicación funcione sin conexión.

| Motor | Uso | Repositorio / origen | Versión | Licencia | Archivos |
|---|---|---|---|---|---|
| **Demucs** (`htdemucs`, `htdemucs_6s`) | Separación de pistas | <https://github.com/facebookresearch/demucs> (paquete PyPI `demucs==4.1.0`), pesos en `https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/` | 4.1.0 | MIT (código y pesos; ver `LICENSES/demucs-MIT.txt`) | `demucs/955717e8-8726e21a.th` (84 141 911 B), `demucs/5c90dfd2-34c22ccb.th` (54 996 327 B), `htdemucs.yaml`, `htdemucs_6s.yaml` |
| **RNNoise** (filtro `arnndn` de FFmpeg) | Reducción de ruido | <https://github.com/xiph/rnnoise> — modelo `bd.rnnn` del repositorio <https://github.com/GregorR/rnnoise-models> | Modelo 2018-08-30; filtro del FFmpeg 4.3.2 del runtime | RNNoise BSD-3-Clause; modelos sin copyright según README (ver `LICENSES/`) | `rnnoise/bd.rnnn` (299 693 B) |

## Verificación manual

```powershell
powershell -ExecutionPolicy Bypass -File scripts\download_audio_models.ps1
```

El script comprueba las huellas SHA-256:

- `8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4` — `955717e8-8726e21a.th`
- `34c22ccb381c6f9fdbf324f04e1e2fe21aaaf293f5ded163a162697ff9a02ddd` — `5c90dfd2-34c22ccb.th`
- `ae3f7411e1e6a884f839a4a145c394408398f09854dbc1216ee02faafc98a17b` — `bd.rnnn`

## Atribución

- **Demucs**: Copyright (c) Meta Platforms, Inc. and affiliates. MIT.
- **RNNoise**: Copyright (c) 2017, Mozilla; Copyright (c) 2007-2017, Jean-Marc Valin. BSD-3-Clause.
- **rnnoise-models**: modelos sin copyright; herramientas y README con su aviso original.
- **FFmpeg**: el runtime incluye ffmpeg/ffprobe con el filtro `arnndn` (ver avisos de FFmpeg en el runtime).
- **Applio**: conceptos de tiempo real atribuidos en `engines/worker/THIRD_PARTY_NOTICES.md`.
