# Par2 RVC — Estudio de voces con IA para Windows

**Desarrollado por: andrespar2**

**Par2 RVC** es una aplicación de escritorio portable para Windows 10/11 x64 que reúne entrenamiento de modelos **RVC (Retrieval-based Voice Conversion)**, conversión de voz **en tiempo real** desde el micrófono, conversión de grabaciones por lotes, **texto a voz** en dos etapas (TTS local + RVC), biblioteca de personajes/modelos, grabaciones, historial, **administración local con activación temporal 100 % offline** y configuración del almacenamiento y del motor.

- **Interfaz:** React 19 + TypeScript + Vite, tema oscuro de estudio de audio, completamente en español.
- **Núcleo:** Rust (Tauri 2), SQLite WAL, CPAL, Rubato, `sysinfo`, Argon2id + DPAPI de Windows, ffmpeg.
- **Motor de IA:** RVC WebUI real (commit `918fd76`, MIT) + AstraF0 + HuBERT + FAISS en un runtime Python 3.12 aislado; TTS con Windows SAPI y Piper 1.9 (ONNX local); separación de pistas con **Demucs 4.1.0** (MIT) y reducción de ruido con **RNNoise** (BSD-3) sobre FFmpeg. Los modelos de Demucs y RNNoise se distribuyen dentro del paquete portable (funciona sin conexión). Nada de entrenamientos, separaciones ni conversiones simuladas.
- **Estado:** versión **1.1.0-beta.1** (correcciones y nuevas funciones sobre la versión publicada **1.0.0**, que se conserva como referencia).
- **Distribución:** paquete portable `Par2-RVC-Portable-1.1.0-beta.1.zip` en [GitHub Releases](https://github.com/andrespar2/Par2-RVC/releases). No requiere instalar Rust, Node.js ni Python.

![Inicio de Par2 RVC](docs/capturas/01-inicio.png)

## Funciones

| Módulo | Qué hace |
|---|---|
| **Inicio** | Estado del motor y del hardware (CPU, RAM, GPU), checklist de componentes, accesos rápidos y actividad reciente. |
| **Entrenamiento** | Importación de WAV/MP3/FLAC/M4A/OGG…, normalización, dataset con rechazos motivados, épocas (1–1200 en el motor), batch, 40/48 kHz, CPU/GPU CUDA, checkpoints, pausa/reanudación/cancelación, recuperación de trabajos interrumpidos, **progreso real por épocas, batches, pérdidas y fases** (preparación del dataset, pitch, características, entrenamiento, índice, verificación), ETA calculado solo con avance real y exportación validada de modelo + índice FAISS + checkpoints. |
| **Biblioteca** | Personajes con avatar, descripción, etiquetas y versiones de modelo; importar `.pth` (+ `.index`) validados con PyTorch/FAISS; activar, duplicar, eliminar con confirmación, verificar integridad SHA-256 y exportar ZIP. |
| **Tiempo real** | Captura CPAL sin bloqueos, remuestreo Rubato, worker RVC streaming por TCP local con **secuencias lógicas** (sin duplicados), control de flujo de un bloque en vuelo con descarte controlado de audio obsoleto, **modo Automático/Manual** (calibración y adaptación con histéresis; Manual respeta los controles), VAD por energía, crossfade SOLA + vocoder de fase, reasignación en caliente, **pitch automático opcional** (F0 AstraF0, recomendación estable bloqueada) y pitch manual, protección de consonantes, índice, volumen, monitor de niveles, **latencia medida real**, diagnóstico agregado (RTF, percentiles, desglose, colas, descartes, duplicados), aviso honesto de hardware insuficiente, grabación a WAV y salida a dispositivo virtual (VB-CABLE, VoiceMeeter…). |
| **Conversión** | Arrastrar y soltar o seleccionar archivos/carpetas, modelo y parámetros, WAV/MP3/FLAC, progreso por archivo, comparación original/convertido con ondas, exportación y apertura de carpeta. El original nunca se modifica. |
| **Texto a voz** | Editor con autoguardado, motores SAPI y Piper con **catálogo real, estados y motivo** por motor, refresco de voces SAPI, validación de motor/voz en backend, reconciliación con aviso visible si una selección deja de estar disponible (nunca cambio silencioso), recuperación de borradores con id huérfano, voces por idioma, velocidad, formato de salida, conversión RVC opcional, reproducción de voz base y convertida, exportación e historial. |
| **Separación de pistas** | **Demucs 4.1.0 (MIT)** integrado con sus pesos en la aplicación: modelos HTDemucs (4 pistas) y HTDemucs 6 fuentes (voz, batería, bajo, otros, guitarra y piano). Modos de 2 pistas (voz + instrumental), 4 y 6 pistas, calidad Rápida/Estándar/Alta, salida WAV/FLAC/MP3, progreso real por bloques, comparación/reproducción de cada pista, carpeta de salida seleccionable y registro en Grabaciones. | 
| **Reducción de ruido** | **RNNoise (BSD-3)** mediante el filtro `arnndn` del FFmpeg incluido y el modelo `bd.rnnn` de rnnoise-models: conserva frecuencia y canales (mono/estéreo) y duración exacta, intensidad ajustable 0–100 % con mezcla seco/húmedo compensada en retardo (10 ms), progreso real por tiempo procesado, comparación original/procesado, formatos WAV/FLAC/MP3 y salida a carpeta elegida o Grabaciones. |
| **Grabaciones** | Audios de micrófono, conversiones y TTS con filtros, búsqueda, reproductor con onda, renombrado, exportación, borrado confirmado y marca **IA**. |
| **Historial** | Registro cronológico filtrable por categoría y nivel; limpieza con confirmación. |
| **Configuración** | Migración de la carpeta de almacenamiento, modo de motor (auto/CPU/GPU), diagnóstico del motor (sonda con tiempos máximos; DirectML solo bajo demanda), valores predeterminados de entrenamiento y TTS, backups, créditos y avisos de uso responsable. |
| **Administración local (discreta)** | Acceso con `Ctrl+Alt+Shift+A` o triple clic en la versión/Acerca de. Login independiente con Argon2id + DPAPI y bloqueo tras 5 intentos fallidos. Activar/renovar/desactivar por días (7, 15, 30, 60, 90, 180, 365 o cantidad personalizada 1–3650), ver inicio/vencimiento/restante, cambiar contraseña y ver los procesos secundarios registrados. |
| **Activación temporal offline** | Estado local cifrado con DPAPI, revisión monotónica y ancla de tiempo. Al vencer o desactivarse se muestra una pantalla de activación/vencimiento que bloquea las funciones principales y conserva intactos los datos del usuario. La recuperación de datos dañados o de un reloj alterado requiere al administrador. **No es una protección inviolable** frente a control del ejecutable, del reloj o de la cuenta de Windows. |

**GitHub se usa únicamente para el repositorio y las publicaciones.** La aplicación **no** incluye panel de GitHub, ni subida automática de modelos/audios, ni tokens, ni procesos en segundo plano de sincronización. Todo funciona en local y sin conexión.

## Capturas

| Entrenamiento | Biblioteca |
|---|---|
| ![Entrenamiento](docs/capturas/02-entrenamiento.png) | ![Biblioteca](docs/capturas/03-biblioteca.png) |

| Tiempo real | Texto a voz |
|---|---|
| ![Tiempo real](docs/capturas/04-tiempo-real.png) | ![Texto a voz](docs/capturas/06-texto-a-voz.png) |

| Activación local | Panel de administración |
|---|---|
| ![Activación](docs/capturas/12-activacion.png) | ![Administración](docs/capturas/13-admin.png) |

Las capturas se generan ejecutando la aplicación real y automatizando la interfaz; están en `docs/capturas/`.

## Inicio rápido (usuario final)

1. Descarga desde [Releases](https://github.com/andrespar2/Par2-RVC/releases). En `v1.1.0-beta.1` el portable se publica en 5 partes `Par2-RVC-Portable-1.1.0-beta.1.zip.001`…`.005` junto con `Unir_Y_Extraer_Par2RVC.ps1` y `SHA256SUMS.txt`: colócalos en la misma carpeta y ejecuta `powershell -ExecutionPolicy Bypass -File .\Unir_Y_Extraer_Par2RVC.ps1 -Extraer` para reconstruir y verificar el ZIP completo. La versión anterior **1.0.0** sigue disponible como referencia.
2. Verifica el SHA-256 (PowerShell): `Get-FileHash .\Par2-RVC-Portable-1.1.0-beta.1.zip -Algorithm SHA256`.
3. Descomprime **todo** el ZIP en una carpeta local (por ejemplo `C:\Par2RVC`). No ejecutes desde dentro del ZIP.
4. Ejecuta `Par2-RVC.exe`. La carpeta `engines\` debe permanecer junto al ejecutable.
5. **Primer uso del administrador:** en un equipo nuevo el producto aparece sin activar. Abre el panel de administración con `Ctrl+Alt+Shift+A` (o triple clic en la versión/Acerca de), inicializa el administrador local con las credenciales del propietario y activa el periodo de días deseado. Las credenciales iniciales **no** se incluyen en el código, la documentación ni los artefactos: se introducen localmente en el formulario y se guardan solo como hash Argon2id protegido con DPAPI. La contraseña puede cambiarse desde el panel. El administrador debe inicializar el equipo antes de distribuirlo.
6. Sin GPU NVIDIA: el modo Automático usa CPU para inferir y entrenar (lento). DirectML se incluye como opción experimental de GPU (en algunas GPU integradas falla en el sintetizador) y solo se sondea al actualizar manualmente la sonda o forzar GPU. Con NVIDIA/CUDA se puede habilitar la inferencia y el entrenamiento en GPU instalando la variante CUDA de PyTorch (ver [docs/INSTALACION.md](docs/INSTALACION.md)).
7. Micrófono virtual: Par2 RVC **no instala controladores**. Para enviar la voz a Discord, OBS o juegos, instala manualmente VB-CABLE y selecciona `CABLE Input` como salida y `CABLE Output` como micrófono en la otra aplicación (ver [docs/MICROFONO_VIRTUAL.md](docs/MICROFONO_VIRTUAL.md)).

## Desarrollo

Requisitos: Windows 10/11 x64, Rust estable MSVC, Build Tools de Visual Studio con Windows SDK, Node.js 20+, `uv` y Git. Probado con Rust 1.100, Node 24.21, Python 3.12.15, Tauri 2.

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1   # motor Python + pesos + ffmpeg + voces
npm run tauri dev                                                   # desarrollo
npm run build                                                       # frontend -> dist/
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml  # ejecutable release con dist/ embebido
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 # ZIP portable + SHA256SUMS (usar -Version 1.1.0-beta.1)
```

Pruebas:

```powershell
cargo test --release --lib --features custom-protocol --manifest-path src-tauri\Cargo.toml  # unitarias Rust (procesos, seguridad, SQLite, almacenamiento)
npm test                                             # lógica del frontend
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v
node tests\e2e\ui-smoke.mjs                          # E2E real con WebView2/CDP (ver docs/PRUEBAS.md)
node tests\e2e\portable-check.mjs                    # verificación del paquete portable extraído
```

La herramienta de publicación `tools\uploader` es un crate Rust separado del binario de la aplicación; `scripts\publish_release.ps1` la compila y usa para subir los recursos del release.

## Documentación

- [Instalación, compilación y GPU](docs/INSTALACION.md)
- [Arquitectura](docs/ARQUITECTURA.md)
- [Guía de uso](docs/USO.md)
- [Micrófono virtual (VB-CABLE y otros)](docs/MICROFONO_VIRTUAL.md)
- [Solución de problemas](docs/SOLUCION_PROBLEMAS.md)
- [Pruebas](docs/PRUEBAS.md)
- [Motores de audio open source (Demucs/RNNoise)](docs/MOTORES_AUDIO.md)
- [Auditoría inicial](AUDITORIA_INICIAL.md)
- [Estado del proyecto](PROJECT_STATUS.md)
- [Registro de cambios](CHANGELOG.md)
- [Informe de pruebas](TEST_REPORT.md)
- [Memoria técnica para desarrollo](CONTEXT.md)

## Licencia y créditos

MIT. RVC WebUI (MIT), Piper (MIT), ffmpeg (GPL/LGPL) y el resto de componentes mantienen sus licencias.

**Desarrollado por: andrespar2**
