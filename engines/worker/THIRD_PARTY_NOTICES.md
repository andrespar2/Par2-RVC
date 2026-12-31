# Avisos de terceros — worker de tiempo real

## Applio

Parte del diseño del pipeline de tiempo real de `engines/worker/realtime_worker.py` y de la
política automática de `engines/worker/realtime_config.py` está adaptada de **Applio**:

- Repositorio: <https://github.com/IAHispano/Applio>
- Archivos de referencia: `backend/realtime/core.py`, `backend/realtime/pipeline.py`,
  `backend/realtime/configuration.py`, `backend/realtime/utils/chunks.py`.
- Elementos adaptados: `phase_vocoder` (crossfade con alineación de fase tras SOLA), drenaje
  de la cola de solapamiento al detectar silencio, idea de bloque automático con margen e
  histéresis, y recomendación de semitonos a partir de la F0 mediana de entrada frente a un
  umbral de 155 Hz (`proposed_pitch`).
- El código adaptado es propio, está marcado en los archivos con la atribución correspondiente
  y no se copian modelos ni pesos de Applio. El motor F0 de Par2 RVC sigue siendo AstraF0;
  RMVPE/FCPE de Applio no se incluyen en el runtime.

## Demucs (separación de pistas)

- Repositorio: <https://github.com/facebookresearch/demucs>
- Paquete Python `demucs==4.1.0` y pesos `htdemucs` / `htdemucs_6s` descargados de
  `https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/`.
- Licencia: MIT (Copyright (c) Meta Platforms, Inc. and affiliates). Texto completo en
  `engines/audio_models/LICENSES/demucs-MIT.txt`.
- Uso en Par2 RVC: `engines/worker/audio_tools_worker.py` usa la API pública `demucs.api.Separator`
  para separar pistas localmente en CPU. No se modifica el modelo ni se simula la inferencia.

## RNNoise (reducción de ruido)

- Repositorio: <https://github.com/xiph/rnnoise>
- Modelo `bd.rnnn` de <https://github.com/GregorR/rnnoise-models> (los modelos de ese repositorio
  no están sujetos a copyright según su README; herramientas y README con su aviso original).
- Licencia RNNoise: BSD-3-Clause (Copyright (c) 2017, Mozilla; Copyright (c) 2007-2017, Jean-Marc Valin).
  Textos en `engines/audio_models/LICENSES/rnnoise-BSD-3-Clause.txt` y `rnnoise-models-README.txt`.
- Uso en Par2 RVC: el worker invoca el filtro `arnndn` del ffmpeg incluido en el runtime con el
  modelo `bd.rnnn`. El binario ffmpeg mantiene sus propias licencias (GPL/LGPL) ya incluidas en el
  runtime.

Licencia de Applio:

```
MIT License

Copyright (c) 2026 AI Hispano

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
