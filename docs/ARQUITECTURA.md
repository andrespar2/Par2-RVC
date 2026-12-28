# Arquitectura de Par2 RVC

## Visión general

Par2 RVC es una aplicación de escritorio **Tauri 2** con interfaz **React 19 + TypeScript + Vite** y backend **Rust** (edición 2021). Rust es el núcleo: gestiona la interfaz, la base de datos SQLite, el almacenamiento, el audio (CPAL + Rubato), el control de entrenamientos, la conversión, el TTS, la cola de sincronización con GitHub y la seguridad. La IA se delega en un **motor Python aislado** que integra RVC WebUI real y Piper.

```
┌──────────────────────────── Interfaz React/TS (WebView2) ───────────────────────────┐
│ Inicio · Entrenamiento · Biblioteca · Tiempo real · Conversión · TTS · Grabaciones  │
│ Historial · GitHub · Configuración        (invoke + eventos Tauri)                  │
└───────────────────────────────────────┬─────────────────────────────────────────────┘
                                        │ comandos Tauri / eventos
┌───────────────────────────────────────▼─────────────────────────────────────────────┐
│                              Backend Rust (src-tauri)                               │
│  AppState: Storage · SQLite(WAL) · Settings · EnginePaths · Training · Realtime ·   │
│            SyncManager                                                              │
│  ┌────────────┬──────────────┬───────────────┬──────────────┬─────────────────────┐ │
│  │ audio.rs   │ training.rs  │ convert.rs    │ realtime.rs  │ sync.rs             │ │
│  │ cpal,      │ procesos +   │ CLI RVC +     │ cpal + rubato│ cola persistente +  │ │
│  │ ffmpeg,    │ eventos +    │ ffmpeg +      │ + TCP worker │ API GitHub +        │ │
│  │ ondas      │ exportación  │ metadatos IA  │ + grabación  │ Releases + manifest │ │
│  └─────┬──────┴──────┬───────┴───────┬───────┴──────┬───────┴──────────┬──────────┘ │
│        │             │               │              │                  │            │
└────────┼─────────────┼───────────────┼──────────────┼──────────────────┼────────────┘
         │             │               │              │ TCP loopback     │ HTTPS
         ▼             ▼               ▼              ▼                  ▼
   ffmpeg/ffprobe   training_worker  offline_convert  realtime_worker   api.github.com
   (bin del motor)  (orquesta RVC)   (CLI RVC)        (RVC streaming)   uploads.github.com
                         │               │              │
                         └───────────────┴──────────────┴──► RVC WebUI + PyTorch + FAISS
                                                              (engines/rvc, runtime Python 3.12)
   TTS: Windows SAPI (powershell System.Speech) y Piper 1.9 (piper-tts en el runtime)
```

## Decisiones de diseño

### Híbrido Rust + Python
Reimplementar RVC en Rust comprometería la compatibilidad con pesos, HuBERT, AstraF0, FAISS y el ecosistema PyTorch. Se integra RVC WebUI (commit `918fd76`) mediante procesos controlados con protocolos explícitos:

- **Entrenamiento**: `engines/worker/training_worker.py` orquesta los módulos oficiales `train.preprocess`, `train.dataset.extract_f0`, `train.dataset.extract_hubert_feature`, `train.train` y `train.train_index`. Rust lanza el worker, lee eventos `PAR2_EVENT {json}` por stdout, escribe el registro y actualiza SQLite. Los comandos `pause`, `resume` y `cancel` viajan por stdin; la pausa suspende el árbol de entrenamiento con `NtSuspendProcess` y la cancelación usa `taskkill /T /F` tras pedir cierre seguro.
- **Conversión offline**: `engines/worker/offline_convert.py` envuelve el CLI oficial `infer/cli.py`. Modos: `auto` (CUDA si existe; si no, bloquea DirectML y usa CPU), `cpu` (oculta CUDA con `CUDA_VISIBLE_DEVICES=""` y bloquea DirectML) y `gpu` (permite DirectML experimental si no hay CUDA). Rust ejecuta un proceso por archivo, muestra progreso por lotes y codifica la salida con ffmpeg añadiendo metadatos de IA.
- **Tiempo real**: `engines/worker/realtime_worker.py` escucha en un puerto TCP local efímero (anunciado por stdout con `PAR2_TCP_PORT`) y habla un protocolo binario `[tipo u8][longitud u32 LE][payload]`: 1 = JSON de control/estado, 2 = PCM f32 de entrada a 16 kHz, 3 = PCM f32 convertido a la frecuencia del modelo. Implementa el algoritmo streaming de RVC (HuBERT, AstraF0, índice FAISS, sintetizador, crossfade SOLA) añadiendo la protección de consonantes de `Pipeline.vc` y remuestreo por formante. La selección de dispositivo sigue la misma regla: `auto` = CUDA válida o CPU; `cpu` = CPU; `gpu` = CUDA o DirectML experimental (error si no hay).

### Audio en tiempo real sin bloqueos
- **Captura**: callbacks CPAL solo convierten a mono y escriben en un ring buffer lock-free (`rtrb`); si se llena, incrementan `overruns`.
- **Relay**: un hilo consume el ring, remuestrea con Rubato (`FftFixedIn`) de la frecuencia del micrófono a 16 kHz y envía bloques exactos al worker por TCP.
- **Feeder**: recibe audio convertido, lo remuestrea con Rubato a la frecuencia de salida, aplica volumen, lo publica en otro ring buffer y, si se pidió, escribe un WAV con `hound` en un archivo `.part.wav` que se renombra al finalizar.
- **Reproducción**: el callback CPAL solo lee del ring buffer y rellena canales; los underruns se cuentan solo tras el primer bloque convertido.
- **Latencia**: se muestra la estimación `contexto extra + bloque + crossfade + inferencia (media móvil) + cola del ring`. No se promete una latencia que el hardware no pueda sostener.
- **Dispositivos**: si un dispositivo desaparece o falla, CPAL informa el error, se emite `realtime://error` y la sesión se detiene de forma segura. Los dispositivos virtuales (VB-CABLE, VoiceMeeter, etc.) se detectan por nombre y se marcan como virtuales; el audio se envía a la salida elegida, sin instalar controladores.

### Persistencia y recuperación
- SQLite en modo WAL con `PRAGMA user_version` y migraciones incrementales (v1 esquema base, v2 etapa de entrenamiento y modelo activo, v3 índices, v4 estado del personaje). Las operaciones importantes usan transacciones implícitas de SQLite.
- Escrituras de archivos atómicas: temporal en el mismo directorio + `sync_all` + renombrado. Los ZIP y exportaciones también.
- Cada archivo de modelo guarda SHA-256 (modelo e índice) y tamaño; antes de usarlo se recalcula y compara. Si no coincide, se marca `corrupt` y se rechaza.
- Al iniciar: copia de seguridad de la base (se conservan 5), los trabajos `preparing/running/paused` pasan a `interrupted` y los trabajos de sincronización `running` vuelven a `pending`. Los entrenamientos se pueden reanudar desde el último checkpoint.
- El almacenamiento se puede migrar: checkpoint WAL, copia completa (sin `tmp/` ni `logs/`) a la nueva carpeta, apertura y migración de la base allí, actualización de `bootstrap.json` y cambio de estado. La carpeta anterior se conserva.

### Entrenamiento RVC
- El dataset se normaliza en Rust con ffmpeg (mono, 44.1 kHz, PCM 16 bits, loudnorm -18 LUFS) y se rechazan archivos ilegibles, demasiado cortos (<1,5 s) o excesivamente largos.
- El worker replica la preparación de la WebUI: `filelist.txt` con rutas de `0_gt_wavs`, `3_feature768`, `2a_f0`, `2b-f0nsf`, dos muestras de silencio oficiales por época y `config.json` (para 40 kHz se usa `configs/v1/40k.json` como hace la WebUI; para 48 kHz `configs/v2/48k.json`).
- Pesos preentrenados v2 con pitch: `assets/pretrained_v2/f0G40k.pth` / `f0D40k.pth` (o 48k). Extracción de pitch con AstraF0; características con HuBERT (768 dimensiones, v2).
- Progreso: el worker traduce líneas del entrenamiento (`====> Época: N`, líneas de pérdidas, porcentajes) a eventos con época, pérdidas, tiempo transcurrido y ETA; Rust pondera las etapas (preprocesado 5 %, pitch 12 %, HuBERT 17 %, preparación 2 %, entrenamiento 55 %, índice 7 %, verificación 2 %).
- Exportación: copia el `.pth` de inferencia y el `.index` añadido a `models/<id>/`, valida con `inspect_model.py` (PyTorch + FAISS), calcula SHA-256, guarda checkpoints G/D y metadatos en `training/<job>/checkpoints`, crea el personaje/modelo y registra la actividad. Si el entrenamiento ya estaba completo y RVC no regeneró el modelo pequeño, el worker lo reconstruye desde el último `G_*.pth` con la misma configuración de `savee`.
- Límite del motor: 1–1200 épocas por ejecución. La interfaz no impone `max`; el backend y el worker validan.

### TTS en dos etapas
1. Motor TTS local: Windows SAPI (voces instaladas, `System.Speech`) o Piper 1.9 (ONNX, `piper-tts`).
2. Conversión opcional con RVC (`offline_convert.py`) y codificación final con metadatos de IA. Se guardan texto, voz base (`base.wav`), audio convertido y una exportación JSON para sincronización. Si no hay motor TTS, la UI lo muestra como dependencia pendiente y no permite generar.

### Sincronización GitHub
- Cola `sync_queue` persistente con deduplicación por `remote_path` y omisión si el mismo SHA-256 ya está `done`.
- Un único trabajador (`tokio::sync::Mutex::try_lock` + `Notify`) procesa en orden de `id`; nunca hay dos publicaciones simultáneas.
- Archivos ≤ umbral (20 MB por defecto): API de contenidos (`PUT /contents/...`) con verificación del blob SHA-1 de Git y del SHA-256 local; archivos mayores: recurso de un release pre-release (`uploads.github.com`), con nombre content-addressed `<sha256_12>-<archivo>` y verificación de tamaño; después se actualiza `par2rvc/manifest.json` con SHA-256, tamaño y ubicación.
- Errores: clasificación reintentable (red, 5xx, 408, 429, rate limit) con espera progresiva 5 s·2^(n-1) hasta 1 h, máximo 6 intentos; errores permanentes (401, 403 no-límite, 422, archivo local modificado) pasan a `failed` y permiten reintento manual. La cola se detiene ante un error reintentable para no saturar la API.
- Credenciales: `keyring` (Administrador de credenciales de Windows), con alternativas `gh auth token` y Git Credential Manager (`git credential fill`, sin interacción). El token nunca se devuelve al frontend ni se guarda en SQLite; las exportaciones excluyen credenciales, rutas locales y dispositivos.

### Seguridad y uso responsable
- Confirmación obligatoria de derechos/consentimiento al importar datasets.
- Metadatos `comment=Generado o modificado con IA por Par2 RVC`, `artist=Par2 RVC`, `encoded_by=Par2 RVC` en WAV/MP3/FLAC generados, además de la marca visual `IA` y el campo `ai_generated` en base de datos.
- CSP desactivada solo porque la app es local y sirve recursos embebidos; el protocolo de assets está limitado por alcance. No hay telemetría ni red saliente salvo GitHub cuando el usuario lo activa.
