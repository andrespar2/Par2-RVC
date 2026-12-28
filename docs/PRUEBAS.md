# Pruebas y resultados

Entorno de ejecución de esta validación (27–28/12/2026):

- Windows 10 Pro 19045 x64, Intel Core i5-6200U (2 núcleos / 4 hilos), 7,9 GB RAM, Intel HD Graphics 520, **sin GPU NVIDIA/CUDA**.
- Rust 1.100.0 (`x86_64-pc-windows-msvc`), Node.js 24.21.0, npm 11.19.0, TypeScript 5.9.3, Vite 8.4.6, Tauri 2 (runtime wry 2.14).
- Motor: Python 3.12.15 standalone, PyTorch 2.4.1+cpu, torch-directml 0.2.5.dev240914, torchaudio 2.4.1, transformers 4.49.0, FAISS CPU, piper-tts 1.9.2, ffmpeg/ffprobe del paquete RVC.
- RVC WebUI commit `918fd76` (27/12/2026).

Los resultados marcados como **NO VERIFICADO** no se pudieron comprobar en este entorno (hardware o credenciales ausentes) y no deben interpretarse como aprobados.

## 1. Compilación y análisis estático

| Prueba | Comando | Resultado |
|---|---|---|
| Formato Rust | `cargo fmt --manifest-path src-tauri\Cargo.toml -- --check` | **OK** (sin diferencias) |
| Chequeo Rust | `cargo check --manifest-path src-tauri\Cargo.toml` | **OK** (23 avisos de funciones auxiliares sin usar; 0 errores) |
| Build frontend | `npm run build` (`tsc --noEmit && vite build`) | **OK** — 2269 módulos; JS 476,89 kB (gzip 134,82 kB), CSS 35,81 kB (gzip 8,08 kB) |
| Build release Windows | `cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml` | **OK** — `par2-rvc.exe` 17,5 MB (21:57 y 22:34 hora local; el segundo incorpora las correcciones de sincronización) |
| Carga de recursos embebidos | ejecución del `.exe` release sin Vite | **OK** — la ventana carga `http://tauri.localhost/` con título «Par2 RVC - Estudio de voces IA» |
| Clippy | `cargo clippy ...` | **NO EJECUTADO** (se priorizó compilación, pruebas y publicación; `cargo check` sin errores) |

## 2. Pruebas unitarias e integración

### Rust (`cargo test --release --lib --features custom-protocol`)

Resultado: **10 pasaron, 0 fallaron**. Cubren:

- `storage`: saneado de nombres de archivo, slug con acentos, escritura atómica + SHA-256, prefijo `\\?\`.
- `db`: migraciones v1→v4, 11 tablas esperadas, columnas `active_model_id`, `stage`, `status`, persistencia de ajustes y actividad al reabrir.
- `sync`: SHA-1 de blob Git (`hello\n`), espera progresiva 5/10/20… hasta 3600 s, validación de configuración, clasificación de errores reintentables (429/5xx/403 rate limit) vs permanentes (401/422), saneado y codificación de rutas remotas.

### Frontend (`npm test` → `node --test tests/frontend/*.test.mjs`)

Resultado: **6 pasaron, 0 fallaron** (`tests/frontend/utils.test.mjs`): duraciones, ETA, bytes, RMS→dB, rutas, truncado, etiquetas/tonos de estado.

### Workers Python (`engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v`)

Resultado: **7 pasaron, 0 fallaron**: compilación de todos los workers, contrato `PAR2_JSON`/`PAR2_TCP_PORT`, parseo de progreso, evento `PAR2_EVENT`, forzado de CPU en el wrapper offline, creación de directorios de salida de RVC y exportación de respaldo del modelo.

## 3. Motor de IA: pruebas reales

### 3.1 Sonda de capacidades (`probe.py`)

- `ok: true`, `torch 2.4.1+cpu`, `cuda_available: false`, `directml_available: true` (Intel HD Graphics 520), `inference_device: cpu` en modo automático, `missing_assets: []`, ffmpeg/ffprobe presentes, RVC presente.
- La primera ejecución de la sonda con inicialización DirectML tardó ~67 s; ejecuciones posteriores ~10–20 s.

### 3.2 DirectML explícito (modo GPU) — limitación comprobada

- La sonda básica de DirectML (`torch.ones(...).to(dml) + 1`) pasa.
- La inferencia RVC real con DirectML (`offline_convert.py --device-mode auto` antes del cambio, usando DirectML) **falla** con `RuntimeError: unknown error` dentro de `torch.nn.functional.conv1d` del sintetizador.
- Decisión: el modo **Automático** usa CUDA si existe y, si no, **CPU**; DirectML solo se usa con *Forzar GPU* (experimental). No se declara DirectML funcional para RVC en esta GPU.

### 3.3 Entrenamiento RVC real (smoke test)

Dataset de prueba: 4 audios TTS reales de 12–14 s → 12 clips tras el segmentado de RVC; configuración RVC v2, 40 kHz, batch 2, CPU (`device=cpu`), 2 épocas solicitadas, checkpoints cada época.

- `preprocess`: OK (12 clips en `0_gt_wavs`/`1_16k_wavs`).
- `extract_f0` (AstraF0): OK, 12/12 clips, ~170 s.
- `extract_hubert_feature` (CPU, v2): OK.
- `train.train`: época 1 completada en ~30 min de CPU; se guardaron `G_2333333.pth` (417,9 MB) y `D_2333333.pth` (817,4 MB). El primer intento falló al guardar el modelo pequeño porque faltaba `assets/weights`; se corrigió el worker para crear los directorios de trabajo.
- Al reanudar, RVC informó «Already trained 2/2 epochs» (el checkpoint guardado llevaba `iteration=2`); el worker, gracias al respaldo `export_inference_from_checkpoint`, generó `par2_smoke_v1.pth` (52,66 MB) desde el último `G_*.pth`.
- `train_index`: OK; índice `added_IVF46_Flat_nprobe_1_...index` de 5,42 MB con 1800 vectores.
- `inspect_model.py`: **válido** — `ok: true`, `version: v2`, `sample_rate: 40000`, `f0: 1`, `speaker_count: 109`, índice válido (1800 vectores).
- **Alcance real verificado**: una época efectiva de gradiente (6 pasos de batch 2) en CPU; no se completó una segunda época nise midió convergencia/calidad de voz. El flujo de entrenamiento desde la UI (iniciar/pausar/reanudar/cancelar) no se ejecutó completo en la interfaz; sí se validaron formulario, listado de datasets y el worker real por línea de comandos.

### 3.4 Conversión offline real

| Caso | Entrada | Modo | Resultado | Tiempo |
|---|---|---|---|---|
| WAV TTS 13,8 s → WAV con índice | `muestra0.wav` | CPU forzada | **OK**, 779,7 KB; `Status: Success`; Features 12,29 s, F0 80,05 s, Synthesis 65,92 s | 232,6 s (con compilación Rust en paralelo) |
| Piper 3,2 s → WAV con índice | `piper-test.wav` | Automático (CPU) | **OK**, 204,7 KB; Features 3,22 s, F0 1,95 s, Synthesis 18,43 s | 50,9 s (con compilación en paralelo) |
| WAV TTS 12,5 s → MP3 192 kbps con metadatos IA | `muestra1.wav` | CPU (app real) | **OK**, 218.946 bytes, duración 9,09 s, registrado en `conversions` y `recordings` | 155,0 s |

- El archivo original no se modificó; la salida se creó con nombre único (`muestra1_demo_v2_40_khz_e2e.mp3`).
- La integridad SHA-256 del modelo y del índice se comprobó antes de usar.

### 3.5 Tiempo real

**Worker aislado** (`tests/integration/realtime_worker_smoke.py`, 3 bloques de 400 ms, contexto 1000 ms, CPU, modelo + índice reales):

- Carga y precalentamiento: listo en ~16 s (sin contención) a ~100 s (con compilación en paralelo).
- Salida: 3 bloques de 16.000 muestras (±1), todas finitas, RMS 0,152 / 0,045 / 0,054; no silenciosas.
- Inferencia: ~2,8–3,1 s por bloque de 400 ms (factor de tiempo real ~7× más lento que tiempo real en este i5 de 2 núcleos). **No es apto para conversación en tiempo real en esta CPU**; sí demuestra el pipeline completo.

**Aplicación real** (E2E con CPAL, micrófono y salida predeterminados, bloque 1200 ms, contexto 2500 ms, CPU, grabación activada):

- Sesión iniciada, dispositivo de inferencia CPU, 50–55 s de sesión; **9 bloques** procesados; latencia estimada 11.444 ms; inferencia media 5.649 ms; 1.136.064 underruns de salida (esperables al ser la inferencia más lenta que el bloque); 0 overruns de captura.
- La grabación se finalizó y registró: `microfono_20261227-221931.wav`, 1.036.844 bytes (~11 s), reproducible con onda en la interfaz.
- La UI mostró avisos claros de cortes y de inferencia más lenta que el bloque; no se ocultó ningún problema.

**Micrófono virtual físico**: no había VB-CABLE/VoiceMeeter instalado. La salida se envió al dispositivo de salida real; **NO VERIFICADO** el enrutado a un dispositivo virtual físico (implementación y documentación presentes, ver `docs/MICROFONO_VIRTUAL.md`).

**GPU NVIDIA/CUDA**: **NO VERIFICADO** (no hay GPU NVIDIA en el equipo). El código de selección CUDA, el paso de `-g` y la regla de precisión de RVC están implementados, pero no se ejecutaron en hardware CUDA.

### 3.6 TTS

- Windows SAPI (`sapi_tts.ps1`, voz «Microsoft Helena Desktop», es-ES): 4 audios WAV reales generados (12,1–13,8 s). La UI detecta 2 voces SAPI.
- Piper 1.9.2 (`python -m piper -m es_ES-davefx-medium.onnx`): audio WAV real generado (113,5 KB) y usado en conversión. La UI detecta 3 voces Piper (es_ES, es_MX, en_US).
- **TTS + RVC en la aplicación**: elemento real `completed` con `base.wav` (Piper, 241 KB) y `voz_demo_v2_40_khz.wav` (RVC, 480,8 KB, 5,58 s), reproducibles con onda; exportación y metadatos IA. La generación tardó ~7 min con la CPU saturada por compilaciones; en una ejecución sin contención el caso equivalente de 3,2 s tardó ~51 s.
- La combinación SAPI + RVC dentro de la app no se ejecutó por separado (SAPI directo y Piper+RVC en la app sí).

### 3.7 Sincronización real con GitHub

Repositorio `andrespar2/Par2-RVC` (público, permisos de administración), rama de prueba `par2rvc-sync-test`, release de prueba `par2rvc-sync-test-assets`, umbral de archivo grande 1 MB, token con scopes `repo`, `workflow`, `gist`.

- Prueba de conexión: **OK** en 1,3 s (`login=andrespar2`, `canPush=true`, rama `main` detectada).
- *Encolar datos existentes*: 8 trabajos. *Sincronizar ahora*: **8 correctos, 0 fallidos** en 50,2 s, procesados secuencialmente.
- Archivos pequeños por API de contenidos: 4 audios WAV/MP3 (218.946–1.036.844 bytes), texto TTS (740 bytes), configuración exportable (1.177 bytes) y manifiesto `par2rvc/manifest.json` (3.591 bytes), verificados por blob SHA-1.
- Archivos grandes por GitHub Releases: `par2_smoke_v1.pth` (55.221.922 bytes → recurso `bd49979fb28e-par2_smoke_v1.pth`) y el índice (5.685.819 bytes → `92f0592b8be2-par2_smoke_v1.index`), ambos `state=uploaded` y con tamaño correcto.
- Manifiesto remoto con 8 entradas, `storage=release` para modelo/índice y `storage=repo` para el resto.
- Limpieza posterior verificada: rama, release y etiqueta de prueba eliminados (consulta 404).
- **NO VERIFICADO en vivo**: agotamiento real de reintentos con espera progresiva ante fallo de red/5xx (cubierto por pruebas unitarias y revisión de código), propagación automática en segundo plano con `autoSync=true` (la prueba usó sincronización manual), y sincronización de proyectos de entrenamiento (no había trabajos de entrenamiento en la app durante la prueba E2E; la exportación JSON existe y está cubierta por el código).

## 4. Pruebas E2E de la interfaz (WebView2 real vía CDP + Playwright)

Script: `tests/e2e/ui-smoke.mjs` (conecta por CDP al WebView2 de la app real; invoca comandos Tauri y maneja la UI). Capturas en `docs/capturas/`.

- Descubrimiento de páginas y capturas: **8/8** pasos, 0 errores de consola.
- Ejecución con sincronización (`--skip-realtime --skip-tts`, sobre datos ya generados): **17/17 pasos correctos, 0 fallidos, 0 errores de consola** (`test-output/e2e-results.json`).
- Ejecución con tiempo real (run 4): importación de modelo (18,1 s), dataset (15,1 s), biblioteca, entrenamiento (formulario y dataset), tiempo real (95,0 s, 9 bloques, grabación), TTS+RVC (elemento completado), conversión MP3 (155,0 s), grabaciones, historial, configuración y GitHub (8/8).
- Errores de consola de la WebView: 0 en todas las ejecuciones.

## 5. Paquete portable y publicación

- `scripts/build_portable.ps1 -Version 1.0.0 -SkipBuild -CompressionLevel 1`: **OK**. ZIP de 19.631 archivos (~1,22 GiB), extraído con `tar.exe` (139 s) en una carpeta temporal: 2.166 MB, `Par2-RVC.exe` 17,5 MB, motor y runtime presentes.
- `tests/e2e/portable-check.mjs` sobre la app extraída, sin `PAR2RVC_ENGINE_DIR`: **4/4 pasos correctos** (`test-output/portable-results.json`): interfaz embebida, motor descubierto dentro de la carpeta portable (`ok=true`, `missing_assets=[]`), TTS Piper local (3,0 s, 265.380 bytes, 6,4 s), importación validada de modelo real (20 s) y conversión RVC (3,2 s → 2,62 s, 231.248 bytes, 183 s).
- ZIP final: 1.278.597.380 bytes, SHA-256 `c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099` (coincide con `release/SHA256SUMS.txt` y con el digest calculado por GitHub).
- Release **v1.0.0** publicado en https://github.com/andrespar2/Par2-RVC/releases/tag/v1.0.0 con `Par2-RVC-Portable-1.0.0.zip` (estado `uploaded`, HTTP 200, `Content-Length` correcto) y `SHA256SUMS.txt`. Ver `PROJECT_STATUS.md` §5.
