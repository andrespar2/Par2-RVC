# Motores de audio open source, integración y optimización (1.1.0-beta.1)

Rama: `feat/audio-engines-and-optimization` (desde `main` `474ca87`, beta.3). Fecha: 2026-12-30.
Objetivo: integrar motores open source reales para conversión de voz en tiempo real, separación de pistas y
reducción de ruido, dentro de la misma aplicación y distribución portable, sin instalar Python ni herramientas de
desarrollo, optimizando peso y rendimiento.

## 1. Investigación y selección de proyectos

| Función | Candidatos evaluados | Licencia / estado observado | Decisión y motivo |
|---|---|---|---|
| **Conversión de voz en tiempo real** | RVC-Project/Retrieval-based-Voice-Conversion-WebUI; Applio (IAHispano); w-okada/voice-changer | RVC MIT (commit `918fd76` ya incluido); Applio MIT; w-okada `NOASSERTION` / dependencias muy pesadas | **Se mantiene el motor RVC + AstraF0 ya integrado** (runtime Python privado, HuBERT, FAISS, sintetizador, SOLA + vocoder de fase, control de flujo con secuencias, auto/manual, VAD). Está distribuido dentro del paquete portable y verificado en E2E real. Applio se mantiene como referencia técnica atribuida (MIT) en `THIRD_PARTY_NOTICES.md`. No se añade un segundo motor en tiempo real para no duplicar dependencias/pesos ni crear conflictos de audio/GPU. |
| **Separación de pistas** | Demucs 4.1.0 (Meta / facebookresearch); Ultimate Vocal Remover (UVR); BS-RoFormer | Demucs MIT; UVR sin licencia SPDX clara y con GUI/entorno enorme; BS-RoFormer con dependencias/pesos adicionales complejos | **Demucs 4.1.0 (MIT)** desde PyPI. Solo añade 4 paquetes pequeños (`julius`, `sphn`, `lameenc`, `demucs`) y reutiliza el PyTorch CPU existente. Modelos `htdemucs` (4 fuentes, 84 MB) y `htdemucs_6s` (6 fuentes, 55 MB) descargados de `dl.fbaipublicfiles.com` con SHA-256 verificado e incluidos en el portable. Ofrece 2/4/6 pistas, progreso real por bloques, salida WAV/FLAC/MP3 y funciona sin conexión. |
| **Reducción de ruido** | DeepFilterNet (Rikorose); RNNoise (xiph) | DeepFilterNet dual MIT/Apache-2.0, pero su paquete Python `deepfilternet` exige `deepfilterlib==0.5.6` sin rueda Windows para Python 3.12 (solo hasta cp311) y el CLI necesita un modelo `.tar.gz` no incluido en el release; RNNoise BSD-3 | **RNNoise (BSD-3)** a través del filtro `arnndn` **ya presente** en el FFmpeg del runtime, con el modelo `bd.rnnn` (300 KB) de `rnnoise-models` (modelos sin copyright según su README). No añade binarios ni dependencias, funciona en Python 3.12/CPU, conserva duración/canales y permite progreso real con `ffmpeg -progress`. |

Otras referencias revisadas: RVC-Project es la base ya existente; no se reconstruyó nada desde cero.

## 2. Licencias y atribuciones

- **Demucs**: MIT, Copyright (c) Meta Platforms, Inc. and affiliates. Texto completo en
  `engines/audio_models/LICENSES/demucs-MIT.txt`. Pesos oficiales descargados de
  `https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/`.
- **RNNoise**: BSD-3-Clause, Copyright (c) 2017 Mozilla; Copyright (c) 2007-2017 Jean-Marc Valin. Texto en
  `engines/audio_models/LICENSES/rnnoise-BSD-3-Clause.txt`.
- **rnnoise-models**: `README.md` original en `engines/audio_models/LICENSES/rnnoise-models-README.txt`; los
  modelos no están sujetos a copyright según ese documento.
- **Applio**: MIT, Copyright (c) 2026 AI Hispano; solo conceptos adaptados en tiempo real (`phase_vocoder`,
  drenaje de cola, bloque automático, umbral 155 Hz), aviso en `engines/worker/THIRD_PARTY_NOTICES.md`.
- **FFmpeg**: el runtime incluye ffmpeg/ffprobe con sus licencias GPL/LGPL ya existentes; el filtro `arnndn` es
  parte de ese binario.
- **RVC WebUI / AstraF0 / HuBERT / Piper**: se conservan sus licencias y avisos existentes (ver runtime y
  `engines/rvc/LICENSE`).

## 3. Arquitectura de integración

```
UI React (Separación de pistas / Reducción de ruido)
  │ invoke separate_audio / denoise_audio / cancel_audio_tool / get_audio_tools_info
  ▼
Rust audio_tools.rs
  ├─ valida entrada, rangos, modelo, formato y carpeta de salida
  ├─ verifica tamaño y SHA-256 del peso del modelo (Demucs/RNNoise)
  ├─ AudioToolsManager: una sola tarea pesada a la vez (mutex de recurso compartido)
  ├─ crea config JSON y lanza audio_tools_worker.py con process.rs (CREATE_NO_WINDOW, PID, timeout)
  ├─ lee PAR2_AUDIO_EVENT de stdout → evento Tauri audio://progress
  ├─ cancelación: bandera + kill_tree; cierre de app: shutdown() mata el árbol
  └─ registra resultados en Grabaciones (SQLite) y actividad
  ▼
engines/worker/audio_tools_worker.py
  ├─ separate: ffmpeg decodifica a 44,1 kHz estéreo → Demucs Separator (repo local) → combina pistas
  │            (instrumental/otros) → guarda WAV/FLAC/MP3 con nombres únicos
  └─ denoise: ffmpeg decodifica a la frecuencia/canales originales → grafo arnndn por canal a 48 kHz
               + mezcla seco/húmedo con retardo compensado (479 muestras) → recorte exacto → codifica
```

- **Progreso real:** en separación, Demucs invoca el callback al terminar cada bloque; el worker calcula
  `bloques terminados / total` (modelos × shifts × segmentos) y emite el porcentaje. En reducción de ruido el
  porcentaje es `out_time_us / duración` que FFmpeg informa por `-progress pipe:1`. No hay porcentajes simulados.
- **Un trabajo pesado a la vez:** `audio_tools::ensure_resources_free` rechaza el inicio si hay entrenamiento,
  tiempo real, otra tarea de audio o una conversión `python-offline-convert` activa. `realtime::start`,
  `training::start_training` y `convert_files_blocking` rechazan iniciar si hay una tarea de audio activa.
- **Gestión de procesos y errores:** proceso registrado en `process.rs`, timeout 3600 s (separación) / 1800 s
  (ruido), cancelación con `kill_tree`, limpieza de carpeta temporal `storage/tmp/audio-<uuid>` siempre, errores
  con detalle del motor, y comprobación de disponibilidad (`get_audio_tools_info`) con motivo claro (modelo
  ausente, incompleto, Demucs no importable, filtro `arnndn` ausente).
- **Formatos y canales:** separación acepta cualquier formato que decodifique ffmpeg y trabaja a 44,1 kHz estéreo
  (frecuencia nativa de Demucs). Reducción de ruido conserva frecuencia y canales originales (mono o estéreo; si
  hay más de 2 canales se procesa en estéreo), con duración exacta al recortar tras remuestrear.
- **Intensidad de RNNoise:** 0 % devuelve el audio original; 100 % aplica RNNoise completo; valores intermedios
  son una mezcla ponderada seco/húmedo. El camino seco se retarda 479 muestras (10 ms medidos) para alinearse con
  el lookahead de `arnndn` y evitar cancelaciones de fase. El retardo se elimina al recortar el inicio.
- **Sin sobrescritura:** los nombres de salida usan sufijos `_2`, `_3`… si ya existen. El original no se modifica.
- **Registro:** cada pista/resultado se inserta en `recordings` con origen `separation`/`denoise`, marca IA y
  etiquetas; las páginas nuevas y Grabaciones permiten reproducir/comparar/exportar/abrir carpeta.

## 4. Modelos, descarga y distribución independiente

Los pesos **no se versionan en Git** (`.gitignore`: `engines/audio_models/demucs/*.th`,
`engines/audio_models/rnnoise/*.rnnn`). Se descargan y verifican con:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\download_audio_models.ps1
```

| Archivo | Origen | Tamaño | SHA-256 |
|---|---|---|---|
| `demucs/955717e8-8726e21a.th` (`htdemucs`) | `dl.fbaipublicfiles.com/demucs/hybrid_transformer/` | 84 141 911 B | `8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4` |
| `demucs/5c90dfd2-34c22ccb.th` (`htdemucs_6s`) | `dl.fbaipublicfiles.com/demucs/hybrid_transformer/` | 54 996 327 B | `34c22ccb381c6f9fdbf324f04e1e2fe21aaaf293f5ded163a162697ff9a02ddd` |
| `rnnoise/bd.rnnn` | `raw.githubusercontent.com/GregorR/rnnoise-models/master/beguiling-drafter-2018-08-30/` | 299 693 B | `ae3f7411e1e6a884f839a4a145c394408398f09854dbc1216ee02faafc98a17b` |

- `scripts/setup_engine.ps1` llama al script de modelos en un paso nuevo; `requirements-engine.txt` incluye
  `demucs==4.1.0`, `sphn==0.2.2`, `julius==0.2.8`, `lameenc==1.9.0`.
- `scripts/build_portable.ps1` exige y copia `engines/audio_models` (pesos, yaml, manifiesto, README y licencias)
  al paquete portable. El usuario final no descarga nada: los modelos van dentro del ZIP y funcionan sin conexión.
- No se requieren descargas automáticas en tiempo de ejecución porque ambos modelos caben en la distribución
  (139,4 MB). `engines/audio_models/manifest.json` documenta tamaño/hash y `README.md` las fuentes.

## 5. Dependencias

- **Python (runtime privado):** nuevas `demucs==4.1.0`, `sphn==0.2.2`, `julius==0.2.8`, `lameenc==1.9.0` (MIT;
  ~1,8 MB instalados; comparten torch/torchaudio/numpy ya presentes). Retirada `opencv-python-headless` (no se
  importaba en ningún componente; ~108 MB).
- **Node/Rust:** sin dependencias nuevas. `React.lazy`/`Suspense` usan React ya presente; Rust usa crates ya
  existentes.
- **Binarios nativos:** no se añade ningún ejecutable nuevo; RNNoise usa el ffmpeg existente y Demucs el runtime
  Python/PyTorch existente.

## 6. Optimización de peso y rendimiento

| Elemento | Antes (beta.3) | Después (1.1.0-beta.1) | Cambio |
|---|---|---|---|
| Runtime `engines/runtime` (repo) | 2 542,6 MB | 2 434,9 MB | **−107,7 MB** (retirada de OpenCV no usado) |
| Exclusiones nuevas en el portable | `pip`: 450 entradas; `tests`: 3 258 entradas; `cv2`: 80 entradas | 0 entradas de `pip`/`cv2`/`tests` en el ZIP | **−58,8 MB** adicionales al empaquetar (`pip`/`wheel` 10,1 MB + tests 48,7 MB) |
| Modelos de audio nuevos (Demucs + RNNoise) | — | 84 141 911 + 54 996 327 + 299 693 B | **+139 437 931 B** (133,0 MiB) |
| Ejecutable release `par2-rvc.exe` | 15 469 568 B | 15 810 560 B | +340 992 B (+0,34 MB) |
| JS inicial del frontend | 519,76 KB | 491,81 KB + páginas bajo demanda (15,1/15,3 KB) | **−28 KB** inicial; sin aviso de >500 KB |
| Instalación extraída (contenido real del ZIP) | 2 269 022 050 B (2 164,0 MiB), 19 638 archivos | 2 244 043 414 B (2 140,1 MiB), 15 929 archivos | **−24 978 636 B (−25,0 MB, −1,1 %)** y −3 709 archivos |
| ZIP portable (distribución) | 1 277 917 762 B (1 218,7 MiB) | 1 348 473 365 B (1 286,0 MiB) | **+70 555 603 B (+5,52 %)** |

Lectura honesta: la **instalación extraída baja ~25 MB** pese a incorporar 139,4 MB de modelos, gracias a retirar
OpenCV/pip/tests. El **ZIP descargable sube 70,6 MB** porque los pesos `.th` de Demucs son poco comprimibles
(139,4 MB → ~129 MB comprimidos), mientras que los archivos retirados sí comprimían bien. No se afirma reducción del
ZIP; se documenta el intercambio real por incluir los motores sin descargas en tiempo de ejecución.

- **Carga bajo demanda:** las páginas nuevas se importan con `React.lazy`; los motores Python solo se inician al
  usarlos. No hay procesos en segundo plano nuevos ni trabajo al arrancar la app.
- **Caché/recursos:** Demucs se carga una vez por trabajo y se libera al terminar el proceso; las tareas usan
  archivos temporales en `storage/tmp/audio-<uuid>` que se eliminan siempre. No se mantiene el modelo en RAM entre
  tareas (trade-off: ~4 s de carga por trabajo a cambio de liberar >1 GB de RAM).
- **Medición real de recursos de los nuevos workers** (`test-output/audio-tools-resources.json`, Windows,
  i5-6200U):
  - Separación `htdemucs`, 4 s estéreo, 2 pistas, calidad Rápida: 27,9 s de pared, 43,6 s de CPU (2 hilos
    efectivos), pico de working set **1 014 MB** (privado 1 345 MB). El uso de CPU es mayor que el de pared por
    las hebras internas de PyTorch (4 hilos lógicos).
  - Reducción de ruido RNNoise, 10 s estéreo: 1,13 s de pared, 0,36 s de CPU, pico de working set **33 MB**
    (privado 120 MB).

## 7. Pruebas y resultados reales

- **Rust:** `cargo test --lib -- --test-threads=1` → **23/23 OK** (19 previas + 4 de audio_tools: validación de
  ruido, validación/modelos/modos de separación, manifiesto vs código, verificación de tamaño/SHA-256). `cargo fmt
  --check` OK.
- **Frontend:** `npm test` → **25/25 OK** (21 previas + 4 de `audioToolsState`: modos por modelo, modo por
  defecto, intensidad/mezcla, etiquetas/tiempos). `npm run build` OK.
- **Python:** `unittest discover` → **27/27 OK** (21 previas + 6 de filtros/mezcla/pistas/nombres únicos).
- **Integración real de motores** (`tests/integration/audio_tools_real.py` → `test-output/audio-tools-results.json`):
  - Separación 2 pistas (`htdemucs`) con entrada MP3 estéreo y salida WAV: **OK** en 31,7 s; 2 pistas finitas con
    energía; progreso monotónico hasta 100 %.
  - Separación 6 pistas (`htdemucs_6s`) con entrada WAV mono 16 kHz y salida FLAC: **OK** en 31,1 s; 6 pistas
    (voz, batería, bajo, otros, guitarra, piano) a 44,1 kHz estéreo.
  - Separación 4 pistas (`htdemucs`) con entrada WAV estéreo y salida MP3: **OK** en 30,5 s; 4 pistas.
  - Reducción de ruido estéreo 48 kHz, intensidad 100 %: **OK** en 1,63 s; duración exacta (479 539 muestras),
    SNR frente a la voz limpia de referencia **0,94 dB → 6,90 dB (+5,96 dB)**.
  - Reducción de ruido con entrada MP3, intensidad 40 % y salida WAV: **OK** en 1,72 s; 44,1 kHz estéreo,
    duración exacta.
  - Reducción de ruido intensidad 0 % y salida FLAC mono: **OK** en 0,75 s; correlación 1,00000 con el original.
- **E2E sobre la app release** (`tests/e2e/audio-tools-fix.mjs`, almacén/seguridad temporales verificados):
  **OK** con 0 errores de consola: información de motores/modelos y modos correctos; UI de Separación con
  `htdemucs` 2 pistas en 57 s registrando 2 pistas en Grabaciones; UI de Reducción de ruido en 2 s conservando
  22050 Hz, 1 canal y duración con diferencia 0,000 s; sin tareas colgadas.
- **Compatibilidad:** TTS/tiempo real/conversión conservan sus pruebas; los motores nuevos no se inician si hay
  otra tarea pesada activa. Pruebas del paquete portable y release en `TEST_REPORT.md` §10.
- **NO VERIFICADO:** escucha humana subjetiva; GPU CUDA/DirectML física; VB-CABLE; audio muy largo (>30 min) no
  probado en este hardware (Demucs usa segmentación por bloques y memoria proporcional a la duración).

## 8. Uso responsable y limitaciones

- La separación de pistas y la reducción de ruido son herramientas de procesamiento; el usuario debe respetar
  derechos de autor y consentimiento de las voces. Los resultados se marcan como IA en Grabaciones.
- En CPU lenta la separación es costosa; se recomienda calidad Rápida para pruebas y Estándar/Alta para resultados
  finales en equipos más potentes. No se oculta ni se simula el tiempo.
- Demucs puede separar fuentes mezcladas; la calidad depende del modelo y de la mezcla original. RNNoise está
  orientado a voz y ruido de fondo estacionario; con música fuerte o ruidos no estacionarios puede perder detalle
  (la intensidad permite conservar más señal original).
- Los modelos de 6 fuentes de Demucs son experimentales (denominación del propio proyecto).

## 9. Publicación y punto de continuación

- **Release `v1.1.0-beta.1`** (id `504683812`, prerelease, publicado 2026-12-31T00:03:39Z, tag
  `v1.1.0-beta.1` → merge commit `b04101d` en `main`). El ZIP completo (1 348 473 365 B, SHA-256
  `3ada10549cc4ab7a82dd212acb04cac58f6e4f25d52f4d3fd15b711105f388c6`) se distribuye en **5 partes**
  `.001`–`.005` (269 694 673 B cada una) + `Unir_Y_Extraer_Par2RVC.ps1` + `SHA256SUMS.txt` porque la red
  de subida estaba limitada (~0,33 MB/s) y GitHub cerraba conexiones a los ~30 min; el script une,
  verifica el SHA-256 completo y permite extraer con `-Extraer`. Todos los recursos están `uploaded` con
  digest API coincidente y el script se probó reconstruyendo el ZIP exacto. Guía de uso reproducible:
  mantener actualizado `CONTEXT.md`/`TEST_REPORT.md`; no tocar versiones publicadas anteriores.
- **Punto de continuación:** revisar escucha humana de los resultados y, si hay GPU NVIDIA, repetir
  separación/tiempo real con CUDA para medir tiempos. Las versiones `1.0.0` y `1.0.0-beta.1`–`beta.3`
  permanecen intactas.
