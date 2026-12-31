# Arquitectura de Par2 RVC (1.1.0-beta.1)

Par2 RVC es una aplicación de escritorio **Tauri 2** con interfaz **React 19 + TypeScript + Vite** y backend **Rust** (edición 2021). El procesamiento pesado (RVC, HuBERT, AstraF0, FAISS, Piper) se ejecuta en un runtime Python 3.12 aislado dentro de `engines/runtime`; la aplicación no simula ninguna etapa.

**Desarrollado por: andrespar2**

## Visión general

```
┌──────────────────────────── Interfaz (React + TypeScript) ───────────────────────────┐
│ Inicio · Entrenamiento · Biblioteca · Tiempo real · Conversión · Texto a voz ·       │
│ Grabaciones · Historial · Configuración · [Gate de activación] · [Panel admin oculto]│
└───────────────────────────────────┬──────────────────────────────────────────────────┘
                                    │ invoke + eventos Tauri
┌───────────────────────────────────▼──────────────────────────────────────────────────┐
│ Backend Rust (src-tauri/src)                                                         │
│  commands/*  →  state::AppState { storage, db, settings, engine, realtime, training,  │
│                                   security }                                         │
│  Servicios: engine.rs · audio.rs · convert.rs · realtime.rs · tts.rs · training.rs    │
│             process.rs (gestor central) · security.rs (admin + activación)            │
│             db.rs / rows.rs / models.rs / storage.rs                                  │
└───────┬───────────────────────┬───────────────────────┬──────────────────────────────┘
        │ SQLite WAL            │ archivos locales      │ procesos registrados (timeouts,
        ▼                       ▼                       ▼ stdout/stderr, kill-tree sysinfo)
  par2rvc.db + backups     models/ datasets/       Python (RVC, workers, Piper) · ffmpeg/
  (migraciones v1→v5)      recordings/ tts/ ...    ffprobe · PowerShell solo SAPI
                                                         │
                                                         ▼
                                               engines/rvc + engines/worker
```

## Backend Rust

- **`lib.rs`**: inicializa Tauri, abre el almacén (bootstrap o `%LOCALAPPDATA%\Par2RVC\data`), ejecuta migraciones, recupera trabajos interrumpidos, crea `AppState` y registra los comandos. Al salir (`RunEvent::Exit`) detiene tiempo real/entrenamiento y llama a `process::manager().shutdown_all()`.
- **`state.rs`**: `AppState` con `storage`, `db`, `settings`, `engine` (`EnginePaths`), `engine_probe`, `realtime`, `training`, `security` (`Arc<SecurityService>`) y `handle` de Tauri.
- **`process.rs`**: gestor central de procesos. Registra id, nombre, propósito, PID, estado (`pending|starting|running|paused|finishing|finished|error`), fechas, código de salida y error. `run_command` captura stdout/stderr en hilos, aplica timeout y mata el árbol al agotarse; `spawn_child` para procesos de larga duración (entrenamiento y tiempo real). Los árboles se terminan con `sysinfo` (hijos primero), **sin `taskkill.exe`**. `shutdown_all` limpia los procesos activos al cerrar.
- **`engine.rs`**: descubre el motor (`PAR2RVC_ENGINE_DIR`, junto al ejecutable, `resources/engines`, cwd, `CARGO_MANIFEST_DIR/../engines`), prepara el entorno Python (`PYTHONUTF8`, `PYTHONUNBUFFERED`, modo offline de HuggingFace/Transformers, PATH con ffmpeg/ffprobe/Piper) y expone la sonda y la validación de modelos con timeout. La sonda inicial no inicializa DirectML; el refresco manual sí (`PAR2RVC_PROBE_DIRECTML=1`).
- **`audio.rs`**: enumeración de dispositivos CPAL, `ffprobe` (30 s), forma de onda con `ffmpeg` (120 s), codificación/normalización con `ffmpeg` (600 s), escritura WAV atómica.
- **`convert.rs`**: validación de parámetros, verificación SHA-256 del modelo/índice, inferencia RVC por archivo (`offline_convert.py`, timeout 1800 s), codificación final y registro en SQLite.
- **`tts.rs`**: catálogo real de motores/voces con estados y motivo (`catalog(refresh)`): Piper (archivos `.onnx` + `.onnx.json`, dependencia `piper` en el runtime) y SAPI (PowerShell `-NoProfile -NonInteractive`, timeout 30 s, caché invalidable con `refresh`); `validate_engine_and_voice` comprueba motor y voz antes de generar sin cambiar de motor en silencio; `autosave_draft`/`generate_blocking` recuperan ids huérfanos creando un borrador nuevo; síntesis SAPI (timeout 120 s) o Piper (`python -m piper`, texto por stdin, timeout 180 s), RVC opcional y codificación final. Al iniciar, los elementos `generating` se marcan como `error`.
- **`realtime.rs`**: `realtime_worker.py` registrado en `process.rs`. Protocolo TCP local con tramas `[tipo u8][longitud u32 LE]` y tipos 4/5 con secuencia `u64` (retrocompatible con 2/3). `FlowControl` limita a un bloque en vuelo con slot de último-gana; hilo escritor único (condvar) para audio/feedback/stop; relay no bloqueante; feeder acepta solo la secuencia en vuelo creciente, remuestrea, descarta bloques completos si no caben en el ring de 6 s o superan 4000 ms, y mide la latencia real (bloque + edad + cola). Underruns como episodios. `stop` despierta el control de flujo, envía `stop` por el hilo escritor, espera de forma acotada, termina el árbol si hace falta y une los hilos. `RealtimeParams`/`RealtimeSettings` añaden `autoConfig`, `vadEnabled`, `pitchAuto` y `f0Method` compatibles con ajustes antiguos.
- **`training.rs`**: valida la petición, crea `job-config.json`, inserta el trabajo y lanza `training_worker.py` registrado en `process.rs` (stdin abierto para `pause`/`resume`/`cancel`). Parsea `PAR2_EVENT`, mantiene pérdidas, epoch, ETA, fases (`phases_json`) y progreso general con pesos por etapa (máximo 0.99 durante la ejecución; 1.0 solo al completar y exportar). Al cancelar, un hilo de respaldo acotado (máx. ~12 s) termina el árbol con `process.rs`. `recover_interrupted_jobs` marca trabajos activos como `interrupted` al reiniciar.
- **`security.rs`**: administración local y activación offline (ver abajo).
- **`storage.rs` / `db.rs` / `rows.rs` / `models.rs`**: rutas del almacén, escrituras atómicas, SQLite WAL con migraciones v1→v5 (`phases_json` en v5) y DTOs serde camelCase. Las tablas históricas `sync_queue`/`sync_history` se conservan sin uso para no romper bases de versiones anteriores.
- **`audio_tools.rs`**: separación de pistas (Demucs 4.1.0) y reducción de ruido (RNNoise vía FFmpeg). Valida entradas/modelos/rangos, verifica tamaño y SHA-256 de los pesos en `engines/audio_models`, aplica la política de recurso compartido (`AudioToolsManager`: una tarea pesada a la vez; rechaza si hay entrenamiento/tiempo real/conversión activos), lanza `audio_tools_worker.py` registrado en `process.rs`, reenvía el progreso real por `audio://progress`, permite cancelar, limpia temporales, registra los resultados en Grabaciones/actividad y se cierra ordenadamente al salir.
- **`commands/`**: comandos Tauri por área (`system`, `library`, `training`, `conversion`, `audio_tools`, `realtime`, `tts`, `recordings`, `admin`). Los comandos protegidos comprueban `state.security.require_active()`: importar/exportar modelos, importar datasets, iniciar/reanudar entrenamiento, convertir, separar pistas, reducir ruido, iniciar tiempo real, generar TTS, guardar configuración y migrar almacenamiento.

## Workers Python (`engines/worker`)

- **`probe.py`**: sonda de capacidades; imprime `PAR2_JSON {...}`. DirectML solo se prueba si `PAR2RVC_PROBE_DIRECTML=1`.
- **`inspect_model.py`**: valida `.pth` e índice con PyTorch/FAISS e imprime `PAR2_JSON`.
- **`training_worker.py`**: orquesta `train.preprocess`, `train.dataset.extract_f0`, `train.dataset.extract_hubert_feature`, preparación de `filelist.txt`/`config.json`, `train.train`, exportación de respaldo, `train.train_index` y verificación. Emite `PAR2_EVENT {json}` por stdout. Control por stdin (`pause`, `resume`, `cancel`); la pausa usa `NtSuspendProcess`/`NtResumeProcess`; cada etapa se asigna a un Job Object de Windows con `KILL_ON_JOB_CLOSE` y al cancelar se llama a `TerminateJobObject` (sin `taskkill`). Procesa los eventos `PAR2_PROGRESS` del motor y emite `progress` con época, batch, total de batches, pérdidas, ETA real y checkpoint.
- **`offline_convert.py`**: envoltorio del CLI oficial de inferencia RVC (`infer/cli.py`) con selección de dispositivo (auto: CUDA si existe, si no CPU; cpu; gpu con DirectML experimental).
- **`realtime_worker.py`**: servidor TCP local que carga el modelo y convierte bloques en streaming. Protocolo 4/5 con secuencia (ignora duplicados/antiguos); VAD por energía con drenaje de cola; SOLA + vocoder de fase (concepto adaptado de Applio, MIT, ver `THIRD_PARTY_NOTICES.md`) con fallback temporal; precalentamiento forzado; `StreamProcessor.realloc` en caliente preservando contexto; estadísticas agregadas (inferencia, p50/p95, RTF, desglose por etapa, silencio omitido) y mensajes `stats`/`reconfigured`.
- **`realtime_config.py`**: política pura sin torch: configuración inicial por dispositivo (CPU 1200/500, CUDA 250/750, DirectML 400/500), adaptación con histéresis/cooldown, bloqueo tras tamaño fallido y `hardware_insufficient`; asesor de pitch automático estable (F0 mediana de entrada frente a 155 Hz, límite ±12 st, una sola recomendación bloqueada por sesión).
- **`audio_tools_worker.py`**: motores offline. Separación: decodifica a 44,1 kHz estéreo con ffmpeg, carga Demucs (`htdemucs` o `htdemucs_6s`) desde `engines/audio_models/demucs`, usa el callback de bloques de Demucs para progreso real, combina fuentes en 2/4/6 pistas y exporta WAV/FLAC/MP3 con nombres únicos. Reducción de ruido: decodifica conservando frecuencia/canales, construye el grafo `arnndn` por canal a 48 kHz con mezcla seco/húmedo y retardo compensado (479 muestras), recorta a la duración exacta y exporta; el progreso sale de `ffmpeg -progress`.
- **`engines/audio_models/`**: manifiesto, README, licencias (`LICENSES/`) y pesos ignorados en Git (`*.th`, `*.rnnn`) descargados por `scripts/download_audio_models.ps1` con SHA-256 y copiados al portable por `scripts/build_portable.ps1`.
- **`sapi_tts.ps1` / `list_sapi_voices.ps1`**: único uso de PowerShell (Windows SAPI), siempre con entrada local, `-NonInteractive` y bajo timeout desde Rust.

## Motor RVC (`engines/rvc`)

RVC WebUI en el commit `918fd76` (MIT) con parches mínimos propios. En `train/train.py` se añadió telemetría `PAR2_PROGRESS {json}` por stdout (sin cambiar el algoritmo): `resume`, `already_trained`, `epoch_start`, `batch` (pérdidas reales), `epoch_end`, `checkpoint` y `complete`. Antes del `os._exit(0)` final se vacían stdout/stderr. El resto del motor conserva el comportamiento original.

## Progreso de entrenamiento

1. `train.py` emite eventos reales por stdout.
2. `training_worker.py` los convierte en `PAR2_EVENT` de tipo `progress` con fracción de entrenamiento `((época-1)+batch/total_batches)/épocas`, ETA calculado solo si hay avance real (≥2 %) y tiempo transcurrido.
3. Rust mapea cada etapa a un tramo del progreso general y actualiza `phases_json`:
   `preprocess` 0–5 %, `pitch` 5–16 %, `hubert` 16–34 %, `prepare` 34–36 %, `train` 36–90 %, `export` 90–92 %, `index` 92–97 %, `verify` 97–99 %. Al finalizar la exportación validada se marca 100 % y todas las fases `done`.
4. La interfaz muestra porcentaje, época actual/total, pérdidas, tiempo transcurrido, ETA y una tarjeta por fase. Mientras el trabajo está activo nunca se muestra 100 %; el porcentaje usa `floor` y tope 99 %.

## Seguridad y activación offline

- **Archivos:** `%LOCALAPPDATA%\Par2RVC\security\{admin.dat,activation.dat,anchor.dat}` (fuera del almacén de usuario y del repositorio). En pruebas puede usarse `PAR2RVC_SECURITY_DIR`.
- **`admin.dat`:** usuario, hash Argon2id (64 MiB, t=3, p=1, sal aleatoria), fechas, contador de fallos y bloqueo. Cifrado con DPAPI (`CryptProtectData`/`CryptUnprotectData` con entropy fija de la app).
- **`activation.dat`:** revisión, activo, fechas de activación/vencimiento, duración, revocación. Cifrado con DPAPI.
- **`anchor.dat`:** revisión máxima y `max_seen_utc` (se actualiza como mucho cada 60 s), fecha de vencimiento. Cifrado con DPAPI.
- **Estados:** `unactivated` (sin archivos), `active`, `expired`, `inactive` (desactivada), `corrupt` (archivo dañado, falta de un archivo con el otro presente, revisión de activación menor que la del ancla, vencimiento inválido) y `clock_rollback` (`now + 300 s < max_seen_utc`). Cualquier reparación o renovación exige sesión de administrador y crea una revisión nueva.
- **Sesiones:** token aleatorio en memoria, TTL deslizante de 30 minutos; no se persiste. Bloqueo tras 5 fallos durante 300 s (persistido en `admin.dat`).
- **Límite honesto:** al ser 100 % offline, no existe protección inviolable frente a un atacante con control del ejecutable, del reloj del sistema o de la cuenta de Windows. DPAPI liga los datos al usuario de Windows: copiarlos a otro usuario los invalida y se tratan como `corrupt`.

## Almacenamiento

- Raíz configurable; por defecto `%LOCALAPPDATA%\Par2RVC\data`. El bootstrap (`%APPDATA%\Par2RVC\bootstrap.json`) solo se escribe al migrar la carpeta.
- `par2rvc.db` (SQLite WAL, `busy_timeout` 5 s, claves foráneas), `models/`, `datasets/`, `recordings/`, `outputs/`, `tts/`, `training/`, `avatars/`, `backups/` (5 copias), `logs/`, `tmp/`, `exports/` y tablas históricas sin uso de sincronización.
- Escrituras atómicas (temporal + `sync_all` + renombrado). Migración de almacenamiento con checkpoint WAL y verificación de la base destino.

## Git y releases (fuera de la aplicación)

GitHub se usa solo para el repositorio (`andrespar2/Par2-RVC`) y las publicaciones. `tools/uploader` (crate Rust separado con `reqwest`) sube los recursos del release; `scripts/publish_release.ps1` lo compila y lo invoca. El binario de la aplicación no incluye cliente GitHub, tokens ni workers de sincronización.

**Desarrollado por: andrespar2**
