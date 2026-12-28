# Par2 RVC — Estudio de voces con IA para Windows

**Par2 RVC** es una aplicación de escritorio portable para Windows 10/11 x64 que reúne entrenamiento de modelos **RVC (Retrieval-based Voice Conversion)**, conversión de voz **en tiempo real** desde el micrófono, conversión de grabaciones por lotes, **texto a voz** en dos etapas (TTS local + RVC), biblioteca de personajes/modelos, grabaciones, historial, sincronización secuencial con GitHub y configuración del almacenamiento y del motor.

- **Interfaz:** React 19 + TypeScript + Vite, tema oscuro de estudio de audio, completamente en español.
- **Núcleo:** Rust (Tauri 2), SQLite, CPAL, Rubato, ffmpeg, keyring de Windows.
- **Motor de IA:** RVC WebUI real (commit `918fd76`, MIT) + AstraF0 + HuBERT + FAISS en un runtime Python 3.12 aislado; TTS con Windows SAPI y Piper 1.9 (ONNX local). Nada de entrenamientos ni conversiones simuladas.
- **Distribución:** paquete portable `Par2-RVC-Portable-1.0.0.zip` publicado en [GitHub Releases](https://github.com/andrespar2/Par2-RVC/releases). No requiere instalar Rust, Node.js ni Python.

![Inicio de Par2 RVC](docs/capturas/01-inicio.png)

## Funciones

| Módulo | Qué hace |
|---|---|
| **Inicio** | Estado del motor y del hardware (CPU, RAM, GPU), checklist de componentes, accesos rápidos y actividad reciente. |
| **Entrenamiento** | Importación de WAV/MP3/FLAC/M4A/OGG…, normalización, dataset con rechazos motivados, configuración de épocas (1–1200 en el motor, sin tope en la interfaz), batch, 40/48 kHz, CPU/GPU CUDA, checkpoints, pausa/reanudación/cancelación, recuperación de trabajos interrumpidos, registro en vivo, pérdidas, ETA y exportación validada de modelo + índice FAISS + checkpoints. |
| **Biblioteca** | Personajes con avatar, descripción, etiquetas y versiones de modelo; importar `.pth` (+ `.index`) validados con PyTorch/FAISS; activar, duplicar, eliminar con confirmación, verificar integridad SHA-256 y exportar ZIP (modelo/personaje con metadatos y checkpoints). |
| **Tiempo real** | Captura CPAL sin bloqueos, remuestreo Rubato, worker RVC streaming por TCP local, protección de consonantes, pitch, índice, volumen, bloques configurables, monitor de niveles, latencia e inferencia, contadores de cortes/desbordes, grabación a WAV y salida a dispositivo virtual (VB-CABLE, VoiceMeeter…). |
| **Conversión** | Arrastrar y soltar o seleccionar archivos/carpetas, modelo y parámetros, WAV/MP3/FLAC, progreso por archivo, comparación original/convertido con ondas, exportación y apertura de carpeta. El original nunca se modifica. |
| **Texto a voz** | Editor con autoguardado, motores SAPI y Piper, voces por idioma, velocidad, formato de salida, conversión RVC opcional (dos etapas), reproducción de voz base y convertida, exportación e historial de textos/audios. |
| **Grabaciones** | Audios de micrófono, conversiones y TTS con filtros, búsqueda, reproductor con onda, renombrado, exportación, borrado confirmado y marca **IA**. |
| **Historial** | Registro cronológico filtrable por categoría y nivel; limpieza con confirmación. |
| **GitHub** | Cola persistente y secuencial, detección de cambios, integridad SHA-256, API de contenidos para archivos pequeños, GitHub Releases para archivos grandes, manifiesto remoto, reintentos con espera progresiva, historial y prueba de conexión. Token en el Administrador de credenciales de Windows. |
| **Configuración** | Migración de la carpeta de almacenamiento, modo de motor (auto/CPU/GPU), diagnóstico del motor, valores predeterminados de entrenamiento y TTS, backups y avisos de uso responsable. |

## Capturas

| Entrenamiento | Biblioteca |
|---|---|
| ![Entrenamiento](docs/capturas/02-entrenamiento.png) | ![Biblioteca](docs/capturas/03-biblioteca.png) |

| Tiempo real | Texto a voz |
|---|---|
| ![Tiempo real](docs/capturas/04-tiempo-real.png) | ![Texto a voz](docs/capturas/06-texto-a-voz.png) |

| Conversión | Sincronización GitHub |
|---|---|
| ![Conversión](docs/capturas/05-conversion.png) | ![GitHub](docs/capturas/09-github.png) |

Las capturas se generan ejecutando la aplicación real y automatizando la interfaz; están en `docs/capturas/`.

## Inicio rápido (usuario final)

1. Descarga `Par2-RVC-Portable-1.0.0.zip` y `SHA256SUMS.txt` desde [Releases](https://github.com/andrespar2/Par2-RVC/releases).
2. Verifica el SHA-256 (PowerShell): `Get-FileHash .\Par2-RVC-Portable-1.0.0.zip -Algorithm SHA256`.
3. Descomprime **todo** el ZIP en una carpeta local (por ejemplo `C:\Par2RVC`). No ejecutes desde dentro del ZIP.
4. Ejecuta `Par2-RVC.exe`. La carpeta `engines\` debe permanecer junto al ejecutable.
5. Sin GPU NVIDIA: el modo Automático usa CPU para inferir y entrenar (lento). DirectML se incluye como opción experimental de GPU (en algunas GPUs integradas falla en el sintetizador). Con NVIDIA/CUDA se puede habilitar la inferencia y el entrenamiento en GPU instalando la variante CUDA de PyTorch (ver [docs/INSTALACION.md](docs/INSTALACION.md)).
6. Micrófono virtual: Par2 RVC **no instala controladores**. Para enviar la voz a Discord, OBS o juegos, instala manualmente VB-CABLE y selecciona `CABLE Input` como salida y `CABLE Output` como micrófono en la otra aplicación (ver [docs/MICROFONO_VIRTUAL.md](docs/MICROFONO_VIRTUAL.md)).

## Desarrollo

Requisitos: Windows 10/11 x64, Rust estable MSVC, Build Tools de Visual Studio con Windows SDK, Node.js 20+, `uv` y Git. Probado con Rust 1.100, Node 24.21, Python 3.12.15, Tauri 2.

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1   # motor Python + pesos + ffmpeg + voces
npm run tauri dev                                                   # desarrollo
npm run build                                                       # frontend -> dist/
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml  # ejecutable release con dist/ embebido
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 # ZIP portable + SHA256SUMS
```

Pruebas:

```powershell
cargo test --manifest-path src-tauri\Cargo.toml       # unitarias Rust (almacenamiento, SQLite, sync, audio)
npm test                                             # lógica del frontend
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v
node tests\e2e\ui-smoke.mjs                           # E2E sobre la app real (CDP/WebView2, ver docs/PRUEBAS.md)
```

## Documentación

- [Instalación, compilación y GPU](docs/INSTALACION.md)
- [Arquitectura](docs/ARQUITECTURA.md)
- [Guía de uso](docs/USO.md)
- [Micrófono virtual (VB-CABLE y otros)](docs/MICROFONO_VIRTUAL.md)
- [Sincronización con GitHub](docs/GITHUB_SYNC.md)
- [Solución de problemas](docs/SOLUCION_PROBLEMAS.md)
- [Pruebas y resultados](docs/PRUEBAS.md)
- [Estado del proyecto](PROJECT_STATUS.md) y [registro de cambios](CHANGELOG.md)

## Estado de verificación

Consulta [PROJECT_STATUS.md](PROJECT_STATUS.md) para el detalle exacto de qué se ejecutó y verificó en este entorno (Windows 10 x64, Intel i5-6200U de 2 núcleos, 8 GB RAM, sin GPU NVIDIA; inferencia en CPU y DirectML experimental). Allí se indican también las pruebas **no verificadas** por limitaciones del entorno, como el entrenamiento con GPU CUDA o el uso de un cable VB-CABLE físico.

## Uso responsable y licencia

Par2 RVC está pensado para creación de contenido, doblaje, accesibilidad y experimentación con voces autorizadas. No incluye funciones para suplantar identidad, engañar o cometer fraude. Confirma que tienes derechos y consentimiento sobre las voces que importas; los audios generados o modificados se marcan como **IA** en la interfaz, la base de datos y los metadatos del archivo.

Código propio bajo licencia MIT (ver [LICENSE](LICENSE)). Incluye o descarga componentes de terceros con sus propias licencias: RVC WebUI (MIT), AstraF0 (MIT), Piper (MIT), PyTorch, FFmpeg (LGPL/GPL según compilación), entre otros.
