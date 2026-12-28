# Auditoría inicial — Par2 RVC (previa a v1.0.0-beta.2)

- **Fecha:** 2026-12-28
- **Rama de trabajo:** `fix/auditoria-beta2` (creada desde `main` en `3e644c8`)
- **Punto de recuperación:** etiqueta `v1.0.0-beta.1` → commit `f0219da` (mismo contenido que el release publicado `v1.0.0`); la etiqueta `v1.0.0` y su release no se modifican.
- **Entorno:** Windows 10 Pro 19045 x64, Intel Core i5-6200U (2 núcleos / 4 hilos), 7,9 GB RAM, Intel HD Graphics 520, sin NVIDIA/CUDA.
- **Estado de Git al iniciar:** `main` limpio (`## main...origin/main`), commits `70ae719`, `f0219da`, `3e644c8`; etiqueta `v1.0.0`; release `v1.0.0` con 2 recursos.
- **Procesos observados al iniciar:** solo los servidores MCP del entorno (`node`: sequential-thinking, memory, playwright). Ninguna instancia de `par2-rvc` ni WebView2 en ejecución.

## 1. Inventario técnico

| Área | Tecnología / implementación |
|---|---|
| Núcleo | Rust (Tauri 2, edición 2021, `par2-rvc` 1.0.0) |
| Interfaz | React 19 + TypeScript 5.9 + Vite 8; 10 páginas; CSS propio |
| Persistencia | SQLite (rusqlite bundled, WAL), migraciones v1→v4; archivos atómicos |
| Audio | CPAL 0.15, Rubato 0.16, `rtrb`, Hound; ffmpeg/ffprobe del motor |
| Motor IA | RVC WebUI commit `918fd76` (MIT) en `engines/rvc`; Python 3.12 standalone; PyTorch 2.4.1+cpu; DirectML experimental; FAISS; AstraF0; HuBERT; Piper 1.9.2 |
| Workers | `engines/worker/probe.py`, `inspect_model.py`, `training_worker.py`, `offline_convert.py`, `realtime_worker.py`, `sapi_tts.ps1`, `list_sapi_voices.ps1` |
| GitHub en la app | `src-tauri/src/sync.rs` (1754 líneas), `commands/sync.rs`, `src/pages/SyncPage.tsx`, `src/components/GitHubIcon.tsx`; `reqwest`, `keyring`, `sha1`, `urlencoding` |
| Empaquetado | `scripts/build_portable.ps1` + ZIP ~1,22 GiB publicado; `scripts/publish_release.ps1`, `upload_release_asset.py`, bin `upload_asset.rs` |

Documentación existente: `README.md`, `PROJECT_STATUS.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `docs/INSTALACION.md`, `ARQUITECTURA.md`, `USO.md`, `MICROFONO_VIRTUAL.md`, `GITHUB_SYNC.md`, `SOLUCION_PROBLEMAS.md`, `PRUEBAS.md`.

## 2. Hallazgos

### Críticos

| ID | Hallazgo | Causa raíz | Impacto |
|---|---|---|---|
| C-01 | **Progreso de entrenamiento congelado en 0 % durante la época** | `training_worker.py` solo reconoce `====> ... época` (fin de época) y `loss_...`; ignora `Training epoch: N [p%]` que RVC emite al iniciar. Además RVC solo registra ese avance cada `log_interval=200` pasos, inalcanzable en datasets pequeños (6 pasos/época). | La UI no refleja épocas ni avance real; ETA engañoso; no se distingue entrenamiento vivo de colgado. |
| C-02 | **Reanudación que no reentrena y exportación ausente** | En la prueba smoke, tras la época 1 el checkpoint `G_2333333.pth` quedó con `iteration=2`; al reanudar con `-te 2`, `train.train` respondió «Already trained 2/2 epochs» y no ejecutó `savee`, por lo que `assets/weights/<exp>.pth` no existía. | Sin el respaldo `export_inference_from_checkpoint` del worker el entrenamiento se marca fallido. El respaldo existe, pero el flujo de épocas no es fiable ni comprensible. |
| C-03 | **Sincronización GitHub dentro de la app (contradice el nuevo alcance)** | Se implementó panel, cola, tokens, subida automática y worker en segundo plano (`sync::auto_sync_worker`). | Funcionalidad no deseada; añade dependencias (`reqwest`, `keyring`, `sha1`), superficie de seguridad y un worker permanente al inicio. Debe eliminarse de la aplicación. |
| C-04 | **Sin panel de administración ni activación temporal** | No existe módulo de seguridad local. | Requisito nuevo bloqueante. |

### Importantes

| ID | Hallazgo | Causa raíz | Impacto |
|---|---|---|---|
| I-01 | **Procesos sin registro ni control centralizado** | Cada módulo usa `Command`/`subprocess` por su cuenta; no hay PID registry, estado, salida ni limpieza global al cerrar. | Difícil auditar duplicados/huérfanos; si la app muere, los árboles de entrenamiento/inferencia pueden quedar vivos. |
| I-02 | **Cancelación basada en `taskkill.exe`** | `training.rs` (hilo de respaldo) y `training_worker.py` lanzan `taskkill /T /F`. | Proceso auxiliar innecesario, dependiente de consola; debe sustituirse por terminación de árbol en Rust (sysinfo/WinAPI) y cierre cooperativo. |
| I-03 | **Ausencia de timeouts en procesos de PowerShell/Python/ffmpeg** | `tts.rs` ejecuta `powershell.exe` (`list_sapi_voices.ps1`, `sapi_tts.ps1`) con `.output()` sin timeout; `run_piper` espera indefinidamente; `offline_convert`, `probe`, `inspect_model`, `ffmpeg` usan `.output()` bloqueante. | Una voice SAPI colgada o un script bloqueado deja PowerShell/Python abiertos «para siempre» (percepción de bucles). |
| I-04 | **Voces SAPI consultadas en cada carga de la página TTS** | `get_tts_voices` ejecuta PowerShell cada vez; no hay caché. | Lentitud (en E2E llegó a ~90 s bajo carga) y procesos repetidos. |
| I-05 | **Sonda del motor pesada al inicio** | `probe.py` importa PyTorch y además inicializa DirectML (hasta ~60 s en esta GPU) aunque el modo Automático no usa DirectML. | Arranque lento, pico de CPU/RAM y sensación de proceso colgado. |
| I-06 | **Sin verificación de activación en backend** | No existe el concepto. | El requisito de bloquear funciones protegidas al vencer exige control en frontend **y** backend. |
| I-07 | **Créditos e identidad incompletos** | No aparece «Desarrollado por: andrespar2»; `SyncConfig` usa `andrespar2` como valor por defecto (se elimina con la sincronización). | Requisito de identidad. |
| I-08 | **Documentación orientada a la sincronización GitHub** | README, docs y configuración describen el panel GitHub y tokens. | Debe retirarse de la app y actualizarse la documentación. |

### Medios / mejoras

| ID | Hallazgo | Detalle |
|---|---|---|
| M-01 | Hilos de audio en tiempo real pueden quedar sin unir | `realtime::stop` deja `unfinishedThreads` si un hilo no termina en 5 s; el `kill_pid` final usa `taskkill`. Con el nuevo gestor se mata el árbol y se cierra el socket para forzar el final. |
| M-02 | Dependencias innecesarias tras retirar GitHub | `reqwest`, `rustls`, `keyring`, `sha1`, `urlencoding` solo se usan en `sync`/scripts; se retiran del ejecutable (los scripts de publicación Python siguen usando `requests`). |
| M-03 | Código muerto y avisos | 23 avisos de funciones auxiliares sin usar en Rust; helpers `path_to_data_url`, etc. Limpiar lo seguro sin romper API. |
| M-04 | `AppContext` hace polling de sistema cada 5 s | Aceptable, pero debe acompañarse de comprobación de activación (cada 15–30 s) y sin solapamientos. |
| M-05 | Formulario de entrenamiento con `NaN` posibles | `epochs` puede quedar `NaN`; el backend valida, pero conviene sanear en UI y mensajes. |
| M-06 | Sin `TEST_REPORT.md`, `AUDITORIA_INICIAL.md` ni `CONTEXT.md` | Requeridos por la nueva misión. |
| M-07 | `PROJECT_STATUS.md` y `README.md` de v1.0.0 describen sincronización GitHub | Actualizar para beta.2 y conservar histórico en release v1.0.0. |

## 3. Componentes que funcionan y deben conservarse

- Motor RVC real y workers de entrenamiento/inferencia/tiempo real (smoke real: modelo v2 40 kHz + índice FAISS válidos; conversión CPU real; TTS Piper+RVC real; tiempo real con 9 bloques y grabación).
- Persistencia SQLite WAL + escrituras atómicas + backups + recuperación de trabajos interrumpidos.
- Biblioteca, conversión de grabaciones, TTS, grabaciones, historial, configuración y migración de almacenamiento.
- Empaquetado portable y proceso de release (con correcciones de subida en streaming).
- Pruebas existentes: Rust 10/10, frontend 6/6, Python 7/7, E2E 17/17, portable 4/4 (evidencia en `test-output/`).

## 4. Plan de reparación (resumen)

1. **Procesos**: nuevo `process.rs` (registro central, estados, PID, tiempos, salidas, kill-tree sin `taskkill`, timeouts, limpieza al salir). Integrar en workers, inferencia, TTS/SAPI/Piper, ffmpeg/ffprobe, sonda y tiempo real. PowerShell solo para SAPI imprescindible, con `-NonInteractive`, timeout, caché de voces y sin ventanas.
2. **Entrenamiento**: instrumentar `engines/rvc/train/train.py` con líneas estructuradas `PAR2_PROGRESS {...}` (inicio de época, avance por batch con pérdidas reales, checkpoint, fin de época, ya entrenado) y reescribir el parser del worker y la agregación Rust. Eliminar fórmulas basadas en tiempo; ETA solo con avance real. Añadir fases por etapa en `training_jobs` (migración v5) y mostrarlas en la UI. Probar con entrenamiento real corto (2 épocas) verificando épocas/porcentajes frente al log.
3. **Retirar GitHub de la app**: borrar `sync.rs`, `commands/sync.rs`, `SyncPage.tsx`, `GitHubIcon.tsx`, tipos/API/estado, worker de auto-sync, dependencias y textos. Mantener tablas SQLite históricas sin uso (no destructivo).
4. **Seguridad local**: `security.rs` con Argon2id (sal aleatoria), DPAPI de Windows, límite de intentos (5 → bloqueo 300 s) persistido, sesiones de admin en memoria; activación offline con fechas UTC, anclaje anti-retroceso y detección de corrupción; comandos admin; gate de activación en frontend y comprobación en comandos protegidos.
5. **Panel de administración**: componente discreto accesible con `Ctrl+Alt+Shift+A` (y triple clic en la versión/Acerca de); login/setup, estado, duración (7/15/30/60/90/180/365/personalizada), activar/renovar/desactivar, cambio de contraseña, procesos. Sin credenciales en código; inicialización local con las credenciales indicadas por el propietario, almacenadas solo como hash Argon2id protegido por DPAPI.
6. **Identidad**: «Desarrollado por: andrespar2» en Acerca de/versión; valores por defecto neutrales; sin usuarios personales preconfigurados.
7. **Versión**: mantener `v1.0.0` y `v1.0.0-beta.1`; nueva `v1.0.0-beta.2` con commits pequeños en español, pruebas, ZIP portable y release prerelease.
8. **Documentación**: `AUDITORIA_INICIAL.md`, `CONTEXT.md`, `TEST_REPORT.md`, actualización de README/PROJECT_STATUS/CHANGELOG/docs y notas de versión.

## 5. Riesgos y limitaciones asumidas

- Sin GPU NVIDIA/CUDA en el entorno: las pruebas CUDA seguirán **NO VERIFICADAS**.
- Sin VB-CABLE: el enrutado a micrófono virtual físico seguirá **NO VERIFICADO**.
- La protección offline (DPAPI + anclaje de tiempo + integridad) eleva el coste de manipulación casual, pero **no es inviolable** frente a un atacante con control del ejecutable, del reloj o de la cuenta de usuario; se documentará.
- El primer administrador se crea localmente en el equipo; en un equipo sin administrador inicializado cualquiera con acceso local podría inicializarlo. El propietario debe inicializarlo antes de distribuir el equipo.
