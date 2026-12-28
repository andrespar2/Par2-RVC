# Registro de cambios

Todas las fechas en UTC. El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa versionado semántico.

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
