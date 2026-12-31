# Registro de cambios

Todas las fechas en UTC. El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa versionado semántico.

## [1.1.0-beta.1] – 2026-12-30

Versión con nuevos motores open source de audio integrados en la aplicación y optimización de peso/rendimiento.
Se conservan intactas `1.0.0`, `1.0.0-beta.1`, `1.0.0-beta.2` y `1.0.0-beta.3`.

### Añadido

- **Separación de pistas con Demucs 4.1.0 (MIT):** nueva sección con modelos **HTDemucs** (4 fuentes) y
  **HTDemucs 6 fuentes** (añade guitarra y piano), modos 2/4/6 pistas según modelo, calidad Rápida/Estándar/Alta,
  formatos WAV/FLAC/MP3, carpeta de salida seleccionable, reproductor por pista, apertura de carpeta, cancelación,
  progreso real por bloques terminados de Demucs y registro de cada pista en Grabaciones con marca IA.
- **Reducción de ruido con RNNoise (BSD-3) sobre el filtro `arnndn` del FFmpeg incluido:** modelo `bd.rnnn` de
  rnnoise-models; intensidad 0–100 % con mezcla seco/húmedo compensada en retardo (10 ms); conserva frecuencia,
  canales (mono/estéreo) y duración exacta; progreso real por tiempo procesado; comparación original/procesado;
  formatos WAV/FLAC/MP3; cancelación y registro en Grabaciones.
- **Modelos integrados en la distribución:** pesos de Demucs (139 MB) y RNNoise incluidos en el paquete portable
  (`engines/audio_models`), con descarga y verificación SHA-256 reproducible mediante
  `scripts/download_audio_models.ps1` y `scripts/setup_engine.ps1`. Avisos de licencias en
  `engines/audio_models/LICENSES` y `engines/worker/THIRD_PARTY_NOTICES.md`.
- **Gestión de recursos compartida:** una única tarea pesada de audio a la vez; separación/ruido se rechazan con
  mensaje claro si hay entrenamiento, tiempo real o conversión activos, y viceversa; cancelación y cierre ordenado
  sin procesos huérfanos.
- **Pruebas nuevas:** unitarias Rust de validación/manifiesto/integridad, frontend de estados de UI, Python de
  filtros/mezcla/pistas, integración real de los 6 escenarios de audio (formatos, mono/estéreo, 2/4/6 pistas,
  intensidad 0/40/100 y SNR) y E2E de la app release.

### Cambiado / Optimizado

- **Runtime más ligero:** retirado `opencv-python-headless` (no utilizado, −108 MB en el runtime); el paquete
  portable excluye además `pip`/`wheel`, baterías de tests de terceros y cachés (~144 MB menos antes de añadir
  modelos); tamaño final del ZIP similar al de beta.3 pese a incluir Demucs + RNNoise.
- **Interfaz:** nuevas páginas cargadas bajo demanda con `React.lazy` (bundle inicial −28 KB; sin aviso de tamaño);
  nuevas entradas en la navegación «Audio», filtros de origen en Grabaciones y etiquetas de categoría «Audio».
- **Dependencias Python:** añadidas `demucs==4.1.0`, `sphn==0.2.2`, `julius==0.2.8`, `lameenc==1.9.0` (MIT,
  comparten PyTorch CPU); sin dependencias nuevas de Node/Rust.

### Limitaciones (NO VERIFICADO)

- GPU CUDA/DirectML física y VB-CABLE: **NO VERIFICADO**; Demucs se ejecuta en CPU.
- Escucha auditiva humana de los resultados: pendiente de revisión del usuario (se aportan métricas objetivas).
- La separación en CPU lenta es costosa (~30 s por audio corto de 4 s en calidad Rápida en i5-6200U).

## [1.0.0-beta.3] – 2026-12-28

Versión de corrección y optimización sobre `1.0.0-beta.2` (que se conserva junto con `1.0.0` y
`v1.0.0-beta.1`). Incluye la rama `fix/tts-realtime-audio-optimization`. Detalle técnico en
[docs/TTS_TIEMPO_REAL.md](docs/TTS_TIEMPO_REAL.md).

### Corregido

- **TTS «El TTS seleccionado no existe»:** recuperación de ids de borrador huérfanos creando un
  elemento nuevo (autosave y generación), validación real de motor/voz contra el catálogo,
  reconciliación reactiva de motor/voz/idioma con avisos visibles, limpieza del `currentId`
  inexistente al cargar historial, refresco real de voces SAPI (invalida caché) y recuperación
  de elementos `generating` colgados al cerrar. Estados de motor claros: listo, no instalado,
  sin voces/modelos, dependencias incompletas, error.
- **Tiempo real — desbordamientos y latencia acumulada:** el relay ya no bloquea en red; máximo
  un bloque en vuelo en el worker con slot de último-gana para el audio capturado (los bloques
  obsoletos se descartan y contabilizan); hilo escritor único con condvar; ring de salida de
  6 s con descarte por bloque completo y margen de 4000 ms; underruns contados como episodios.
- **Tiempo real — repetición de fragmentos:** secuencias lógicas (`seq u64`) en el nuevo
  protocolo 4/5 (retrocompatible con 2/3); el worker ignora secuencias repetidas/antiguas y
  Rust rechaza salidas duplicadas o que no correspondan al bloque en vuelo.
- **Latencia:** se mide de extremo a extremo (bloque capturado + edad hasta salida del worker +
  cola de reproducción) y se muestra media y pico; la latencia algorítmica de bloque + SOLA se
  informa aparte.

### Añadido

- **Configuración automática de tiempo real** con modo Automático/Manual explícito: elección
  inicial por dispositivo (CPU 1200/500 ms, CUDA 250/750, DirectML 400/500), adaptación con
  histéresis/cooldown, subida si >85 %, bajada solo con margen amplio, nunca vuelve a un bloque
  fallido, aviso de `hardware_insufficient` con motivo y feedback de cortes. El modo Manual
  conserva y respeta siempre los controles del usuario; ambos se persisten.
- **VAD por energía** (−55 dBFS) que omite la inferencia en silencio y drena la cola de
  crossfade una sola vez; **crossfade SOLA + vocoder de fase** con fallback temporal,
  reasignación en caliente preservando contexto y precalentamiento forzado (conceptos adaptados
  de Applio, MIT, atribuidos en `engines/worker/THIRD_PARTY_NOTICES.md`).
- **Pitch automático opcional**, separado del algoritmo F0 y del pitch manual: recomendación
  estable bloqueada una vez por sesión a partir de la F0 mediana de entrada (referencia 155 Hz,
  límite ±12 st); el control manual −24…+24 se conserva. Único algoritmo F0 disponible:
  AstraF0 (RMVPE/FCPE no incluidos en el runtime y no simulados).
- **Diagnóstico agregado** en la UI: configuración usada, RTF, p50/p95, desglose
  HuBERT/índice/pitch/prep/modelo/remuestreo, bloques, silencio omitido, descartes de
  entrada/salida, duplicados rechazados, cola y avisos honestos de hardware insuficiente.
- **Pruebas nuevas:** unitarias Rust de colas/secuencias/duplicados/buffers/latencia/persistencia
  auto-manual, TTS (Rust+frontend), frontend de modo automático/manual, Python de política
  automática/pitch, integración real del protocolo 4/5 y E2E focalizadas de TTS, sesiones
  reales de tiempo real y compatibilidad de conversión.

### Limitaciones conocidas (NO VERIFICADO)

- En CPU i5-6200U sin GPU la inferencia tarda 2,5–3,9× el bloque: no se alcanza tiempo real; el
  sistema lo avisa y descarta audio obsoleto sin acumular latencia ni duplicar.
- GPU CUDA/DirectML física, VB-CABLE y evaluación auditiva humana: **NO VERIFICADO** en este
  entorno.

## [1.0.0-beta.2] – 2026-12-28

Versión de corrección sobre `1.0.0` (la etiqueta `v1.0.0` y su release se conservan intactos; `v1.0.0-beta.1` queda como referencia del commit original).

### Añadido

- **Administración local discreta:** panel privado accesible con `Ctrl+Alt+Shift+A` o triple clic en la versión/Acerca de. No aparece en la navegación. Incluye inicialización local del administrador (primera vez), inicio/cierre de sesión, cambio de contraseña, lista de procesos secundarios y estado de activación.
- **Seguridad de credenciales:** contraseña del administrador almacenada solo como hash **Argon2id** (64 MiB, t=3, p=1) con sal aleatoria, dentro de un archivo cifrado con **DPAPI** de Windows; sesiones en memoria con caducidad de 30 minutos; bloqueo de 300 s tras 5 intentos fallidos. Las credenciales iniciales no se incluyen en código, documentación, logs ni artefactos: se introducen en la inicialización local.
- **Activación temporal offline:** activar, renovar y desactivar por días (7, 15, 30, 60, 90, 180, 365 o entero personalizado 1–3650); fechas de inicio/vencimiento y tiempo restante; estado `unactivated | active | expired | inactive | corrupt | clock_rollback`; ancla de tiempo con revisión monotónica; detección de restauración de archivos antiguos y de retroceso de reloj; recuperación solo por el administrador. Al vencer o desactivarse se bloquea la aplicación con una pantalla específica y **se conservan todos los datos del usuario**; los comandos protegidos del backend también rechazan operaciones.
- **Crédito oficial:** «Desarrollado por: andrespar2» en la barra lateral, pantalla de activación y Acerca de.
- **Progreso real de entrenamiento:** `engines/rvc/train/train.py` emite eventos estructurados `PAR2_PROGRESS` (inicio/fin de época, batches con pérdidas reales, checkpoint, reanudación, ya entrenado, fin). El worker los traduce, Rust los agrega por etapas y persiste **fases** (`phases_json`, migración SQLite v5) que la interfaz muestra por separado. El ETA solo se calcula con avance real. El 100 % no se muestra mientras el trabajo sigue activo.
- **Pruebas nuevas:** unitarias Rust de procesos (timeout, captura, árbol), seguridad (login/bloqueo, vencimiento/renovación, corrupción/rollback, reglas) y migración v5; E2E sin GitHub con alta de administrador desde la UI, cambio de contraseña, activación, vencimiento, desactivación, renovación y bloqueo de backend; `TEST_REPORT.md` y `CONTEXT.md`.

### Corregido

- **Progreso congelado en 0 % durante la época:** antes solo se reconocía el fin de época; ahora se usa telemetría real del motor en cada batch y los checkpoints.
- **Cancelación con `taskkill.exe`:** eliminado de Rust, del worker Python y del tiempo real. La cancelación usa Job Objects/WinAPI en el worker y terminación de árbol con `sysinfo` en Rust, con respaldo acotado si el worker no responde. Se corrigió además la cancelación que podía seguir hacia las etapas de exportación/índice.
- **Deadlock del entrenamiento al arrancar desde la app:** el hilo lector de `sys.stdin` en Windows retenía el GIL mientras esperaba en la tubería de entrada y bloqueaba la importación de PyTorch, dejando el trabajo en «Iniciando motor» indefinidamente. Ahora el worker sondea la entrada con `PeekNamedPipe` (no bloqueante) y solo lee cuando hay datos.
- **Porcentaje al cancelar y cierre del worker:** al cancelar, el evento `cancelled` reescribía el progreso con la base de la etapa (retroceso de 54 % a 36 %). Ahora se conserva el último progreso real y las fases canceladas mantienen su avance; además, 400 ms después del evento de cancelación Rust termina proactivamente el árbol del worker si sigue vivo, dejando 0 procesos Python en ~1,2 s.
- **Protección del administrador:** un `admin.dat` existente pero dañado ya no permite re-inicializar silenciosamente la contraseña; exige recuperación manual local.
- **Reanudación tras completar épocas:** se conserva el respaldo que reconstruye el modelo de inferencia desde el último checkpoint si RVC responde «Already trained»; el estado y las fases se informan correctamente.
- **Procesos sin control ni tiempos máximos:** nuevo gestor central (`process.rs`) con registro (id, nombre, función, PID, estado, fechas, código de salida, error), captura de stdout/stderr, `CREATE_NO_WINDOW`, timeouts y limpieza al cerrar la aplicación. Integrado en sonda, inspección de modelos, `ffmpeg`/`ffprobe`, conversión RVC, TTS (SAPI/Piper), tiempo real, entrenamiento y `nvidia-smi`.
- **PowerShell sin límites:** solo se usa para SAPI, con `-NoProfile -NonInteractive`, timeout (30 s voces / 120 s síntesis) y caché de voces para no lanzarlo en cada carga de la página TTS.
- **Sonda inicial lenta:** la sonda ya no inicializa DirectML en el arranque (era experimental y podía tardar decenas de segundos); DirectML solo se sondea al actualizar manualmente la sonda o en modo GPU explícito.
- **Hilos de tiempo real:** el worker queda registrado, se termina su árbol al detener o fallar, y los bucles de espera tienen límites y condiciones de salida.
- **Funciones auxiliares y dependencias:** retiradas `reqwest`, `sha1`, `keyring` y `urlencoding` del binario; el uploader de releases es ahora un crate separado (`tools/uploader`). La sincronización GitHub (panel, cola, tokens, worker automático) se eliminó por completo de la aplicación.

### Cambios

- **Sin GitHub dentro de la app:** desaparecen la página homónima, icono, tipos, API, comandos, tablas en uso y textos asociados. GitHub se usa solo para el repositorio y los releases. Las tablas `sync_queue`/`sync_history` de bases existentes se conservan sin uso para no romper bases de datos anteriores; no se borran datos.
- **Base de datos:** migración v5 añade `phases_json` a `training_jobs`; el resto de datos de usuario (personajes, modelos, datasets, grabaciones, TTS, entrenamientos) se conserva.
- **Documentación:** README, arquitectura, uso, instalación, pruebas, solución de problemas, estado del proyecto y contexto técnico actualizados; se retira `docs/GITHUB_SYNC.md`.

### Compatibilidad y limitaciones conocidas

- Compatible con almacenes y modelos de `1.0.0` (migración automática al abrir).
- Sin GPU NVIDIA/CUDA en el entorno de pruebas: **CUDA y DirectML físico quedan NO VERIFICADOS**.
- Sin cable virtual VB-CABLE: **enrutado a micrófono virtual físico NO VERIFICADO**.
- La protección offline (DPAPI + ancla + revisiones) eleva el coste de manipulación casual, pero **no es inviolable** frente a control del ejecutable, del reloj o de la cuenta de Windows.
- En CPU el entrenamiento es lento; el progreso y los tiempos mostrados son reales.

## [1.0.0] — 2026-12-27

Primera versión funcional de Par2 RVC: estudio de voces con IA para Windows x64.

### Añadido

- **Aplicación de escritorio Tauri 2** con backend Rust y frontend React 19 + TypeScript + Vite, interfaz oscura profesional completamente en español y diez secciones: Inicio, Entrenamiento, Biblioteca, Tiempo real, Conversión, Texto a voz, Grabaciones, Historial, GitHub y Configuración.
- **Motor de IA híbrido aislado** (`engines/`): RVC WebUI (commit `918fd76`, MIT), Python 3.12 standalone, PyTorch 2.4.1 CPU + DirectML experimental, torchaudio, transformers, FAISS, librosa, AstraF0, HuBERT, pesos preentrenados v2 40k/48k, ffmpeg/ffprobe y Piper 1.9 con voces locales es_ES, es_MX y en_US.
- **Entrenamiento RVC real**: importación y normalización de audios (WAV, MP3, FLAC, M4A, OGG, OPUS, AAC, WMA…), datasets con rechazos motivados, confirmación de derechos, configuración de épocas (1–1200 validadas por el motor, sin límite en la interfaz), batch, 40/48 kHz, CPU/GPU CUDA, checkpoints, pausa/reanudación/cancelación, recuperación de trabajos interrumpidos, registro en vivo, pérdidas, ETA, exportación validada de `.pth`, índice FAISS, checkpoints y metadatos.
- **Biblioteca de voces**: personajes con avatar, etiquetas, descripción, versiones de modelo, activación, duplicado con copia física, importación validada con PyTorch/FAISS, verificación de integridad SHA-256, exportación ZIP de modelo o personaje y eliminación con confirmación.
- **Conversión en tiempo real**: captura CPAL con ring buffers lock-free, remuestreo Rubato, worker RVC streaming por TCP local (HuBERT, AstraF0, índice, sintetizador, SOLA, protección de consonantes), salida a altavoces o dispositivo virtual, grabación WAV, medidores, latencia estimada, tiempo de inferencia, contadores de underruns/overruns/descartes y manejo de errores de dispositivo.
- **Conversión de archivos**: arrastrar y soltar o selección de archivos/carpetas, salida WAV/MP3/FLAC con metadatos de IA, comparación original/convertido con ondas, exportación, apertura de carpeta, sin sobrescrituras ni modificación del original.
- **Texto a voz en dos etapas**: Windows SAPI y Piper 1.9, autoguardado de borradores, historial de textos, voz base y audio convertido con RVC, exportación y metadatos de IA.
- **Grabaciones e historial**: biblioteca de audios con filtros, reproducción con onda, renombrado, exportación y borrado; historial de actividades filtrable con niveles y categorías.
- **Sincronización con GitHub**: cola persistente y secuencial, deduplicación, verificación SHA-256, API de contenidos para archivos pequeños, GitHub Releases para archivos grandes, manifiesto remoto, reintentos con espera progresiva, clasificación de errores, historial, prueba de conexión y token en el Administrador de credenciales de Windows (nunca en SQLite).
- **Persistencia**: SQLite WAL con migraciones v1→v3, escritura atómica, copias de seguridad al iniciar, recuperación de trabajos interrumpidos, integridad SHA-256 de modelos e índices y migración de la carpeta de almacenamiento.
- **Empaquetado y publicación**: `scripts/setup_engine.ps1`, `download_engine_assets.ps1`, `build_portable.ps1`, `publish_release.ps1`; paquete portable ZIP con SHA-256 y release en GitHub.
- **Pruebas**: unitarias Rust (almacenamiento, SQLite, sincronización), frontend (`node --test`), workers Python (`unittest`), E2E sobre la aplicación real con WebView2/CDP y pruebas reales de entrenamiento, conversión, TTS, tiempo real y sincronización.

### Decisiones y limitaciones conocidas

- DirectML se incluye como alternativa experimental. En la prueba con Intel HD 520 falló en una convolución del sintetizador; por ello el modo Automático usa CUDA si existe y, si no, CPU, y DirectML solo se usa al forzar GPU.
- El paquete portable no incluye bibliotecas CUDA por tamaño; para entrenar con NVIDIA hay que instalar la variante CUDA de PyTorch (documentado).
- El micrófono virtual real requiere un controlador externo (VB-CABLE, VoiceMeeter…); Par2 RVC no instala controladores.
- La sincronización no propaga eliminaciones ni resuelve conflictos de escritura concurrente.
- Los archivos mayores de 2 GiB no caben como recurso individual de GitHub Releases.
- En CPU el entrenamiento y el tiempo real son lentos; la interfaz muestra tiempos reales, cortes y avisos en lugar de ocultarlos.
