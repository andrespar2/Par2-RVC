# Instalación y compilación — Par2 RVC 1.1.0-beta.1

**Desarrollado por: andrespar2**

Par2 RVC se distribuye de dos formas:

1. **Paquete portable (`Par2-RVC-Portable-1.1.0-beta.1.zip`)**: contiene el ejecutable, el motor RVC con su runtime Python, los pesos, ffmpeg/ffprobe, las voces TTS y los modelos de separación (Demucs) y reducción de ruido (RNNoise). No requiere instalar Rust, Node.js ni Python en el equipo destino. En la release `v1.1.0-beta.1` el ZIP se adjunta en 5 partes `.zip.001`…`.005` + `Unir_Y_Extraer_Par2RVC.ps1` + `SHA256SUMS.txt`: descárgalos en la misma carpeta y ejecuta `powershell -ExecutionPolicy Bypass -File .\Unir_Y_Extraer_Par2RVC.ps1 -Extraer` para reconstruir, verificar SHA-256 y extraer la aplicación. La versión anterior `1.0.0` sigue disponible como referencia.
2. **Código fuente**: para desarrollar, auditar o compilar.

## 1. Requisitos en Windows 10/11 x64

| Componente | Portable | Desarrollo |
|---|---|---|
| Windows 10 19045+ / Windows 11 x64 | Sí | Sí |
| WebView2 Runtime de Microsoft Edge | Sí (incluido en Windows 10/11 actualizados) | Sí |
| Rust estable (`x86_64-pc-windows-msvc`) | No | Sí (probado con 1.100) |
| Build Tools de Visual Studio (MSVC + Windows SDK) | No | Sí |
| Node.js 20+ y npm | No | Sí (probado con 24.21) |
| Python 3.12 (gestionado por `uv`) | Incluido en `engines/runtime/python` | Sí, para preparar el motor |
| `uv` | No | Sí |
| GPU NVIDIA + CUDA | Opcional (ver más abajo) | Opcional |
| VB-CABLE u otro cable virtual | Opcional, instalación manual | Opcional |

> El paquete portable **no es un único .exe aislado**: necesita la carpeta `engines/` que viaja dentro del ZIP. No muevas el ejecutable fuera de esa carpeta. El micrófono virtual real requiere un controlador de audio externo (VB-CABLE, VoiceMeeter…); Par2 RVC no instala controladores.

## 2. Desarrollo desde el código fuente

```powershell
# 1) Dependencias del frontend
npm install

# 2) Motor de IA (Python 3.12 standalone + PyTorch + RVC + pesos + ffmpeg + voces Piper)
powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1

# 3) Desarrollo con recarga
npm run tauri dev
#    o bien: npm run build; cargo run --features custom-protocol --manifest-path src-tauri\Cargo.toml
```

`setup_engine.ps1`:

- Localiza `uv` (PATH, `%APPDATA%\Python\Python3xx\Scripts` o `%USERPROFILE%\.local\bin`). Si no existe: `pip install uv` o el instalador oficial de Astral.
- Instala Python 3.12 standalone y lo copia a `engines/runtime/python` (relocalizable).
- Instala `engines/requirements-engine.txt` con `uv pip install --index-strategy unsafe-best-match`: PyTorch 2.4.1 CPU, torch-directml, torchaudio, torchvision, transformers 4.49, FAISS CPU, librosa, AstraF0 (código en RVC), piper-tts 1.9.2, etc.
- Descarga con `scripts/download_engine_assets.ps1` los pesos oficiales: HuBERT (`hubert_base`), `pretrained_v2/f0G40k.pth`, `f0D40k.pth`, `f0G48k.pth`, `f0D48k.pth`, `astraf0.pt`, `mute.zip`, `ffmpeg.exe`, `ffprobe.exe` y voces Piper (`es_ES-davefx-medium`, `es_MX-claude-high`, `en_US-amy-medium`).
- Crea `engines/rvc/assets/weights`, `assets/indices` y `logs`.

El código de RVC WebUI está fijado en `engines/rvc` (commit `918fd76`, 27/12/2026) con el parche mínimo de telemetría `PAR2_PROGRESS` en `train/train.py`; los workers propios están en `engines/worker`.

### Estructura del repositorio (resumen)

```
Par2-RVC/
├─ src/                     Interfaz React + TypeScript (páginas, componentes, estado, estilos)
├─ src-tauri/               Backend Rust (Tauri 2)
│  ├─ src/
│  │  ├─ process.rs         Gestor central de procesos, timeouts, kill-tree sysinfo
│  │  ├─ security.rs        Administrador local (Argon2id + DPAPI) y activación offline
│  │  ├─ training.rs        Trabajos, control pausa/reanudar/cancelar, eventos y fases
│  │  ├─ convert.rs         Conversión offline por lotes con el CLI oficial de RVC
│  │  ├─ realtime.rs        Captura/reproducción CPAL, rubato, worker TCP, grabación
│  │  ├─ tts.rs             Voces SAPI/Piper, generación y conversión RVC en dos etapas
│  │  ├─ audio.rs           Dispositivos CPAL, ffprobe/ffmpeg, ondas, codificación
│  │  ├─ engine.rs          Descubrimiento del motor, sonda de capacidades, validación
│  │  ├─ storage.rs         Escritura atómica, SHA-256, carpetas, bootstrap
│  │  ├─ db.rs / rows.rs    SQLite (WAL), migraciones v1→v5, consultas
│  │  ├─ state.rs           Estado compartido, ajustes, copias de seguridad
│  │  └─ commands/          Comandos Tauri por dominio (incluye admin.rs)
│  └─ tauri.conf.json
├─ engines/
│  ├─ rvc/                  RVC WebUI (MIT) + assets descargados (no versionados)
│  ├─ worker/               Workers Python propios y scripts SAPI
│  ├─ runtime/              Python, dependencias, binarios y voces (no versionado)
│  └─ requirements-engine.txt
├─ tools/uploader/          Herramienta Rust de publicación (crate separado de la app)
├─ scripts/                 setup_engine.ps1, download_engine_assets.ps1, build_portable.ps1, publish_release.ps1
├─ docs/                    Documentación en español y capturas
├─ tests/                   Pruebas de frontend, integración y E2E
├─ AUDITORIA_INICIAL.md · CONTEXT.md · TEST_REPORT.md · PROJECT_STATUS.md · CHANGELOG.md
```

## 3. Compilación Release

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
npm run build                                   # TypeScript + Vite -> dist/
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml
# Resultado: src-tauri\target\release\par2-rvc.exe (frontend embebido)
```

Para generar el ZIP portable:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 -Version 1.1.0-beta.1
# Resultado: release\Par2-RVC-Portable-1.1.0-beta.1.zip + SHA256SUMS.txt
```

`build_portable.ps1` copia el ejecutable, el motor (sin experimentos de entrenamiento ni cachés), los pesos imprescindibles, el runtime Python con sus paquetes, ffmpeg/ffprobe, voces Piper, documentación y avisos de terceros; después comprime con `zipfile` (deflate) y calcula SHA-256.

Publicación (desde el entorno de desarrollo, nunca desde la app):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\publish_release.ps1 -Version 1.1.0-beta.1 `
  -NotesFile release\RELEASE_NOTES.md -Prerelease
```

El script usa el token del entorno (`PAR2RVC_RELEASE_TOKEN`/`PAR2RVC_SYNC_TOKEN`) o Git Credential Manager, compila `tools\uploader` (crate Rust separado) y sube el ZIP y `SHA256SUMS.txt` sin incluirlos en el binario de la aplicación.

## 4. Dónde se guardan los datos

- Configuración de arranque: `%APPDATA%\Par2RVC\bootstrap.json` (solo apunta a la carpeta de almacenamiento; se escribe al migrar).
- Almacenamiento por defecto: `%LOCALAPPDATA%\Par2RVC\data` (se puede cambiar desde Configuración; la migración copia todo y conserva la carpeta anterior).
- Subcarpetas: `par2rvc.db`, `models/`, `datasets/`, `recordings/`, `outputs/`, `tts/`, `training/`, `avatars/`, `backups/`, `logs/`, `tmp/`, `exports/`.
- Copias de seguridad de la base de datos: `backups/par2rvc-AAAAMMDD-HHMMSS.db` (se conservan las 5 últimas; se hace una al iniciar).
- **Seguridad local (fuera del almacén y del repositorio):** `%LOCALAPPDATA%\Par2RVC\security\admin.dat`, `activation.dat` y `anchor.dat`, cifrados con DPAPI del usuario de Windows. No se copian en el ZIP ni en el repositorio. `PAR2RVC_SECURITY_DIR` permite redirigirlos solo para pruebas.

## 5. Activación y administración

Al abrir por primera vez en un equipo sin activación, la app muestra la pantalla de activación. El propietario abre el panel oculto con `Ctrl+Alt+Shift+A` (o triple clic en la versión/Acerca de), inicializa el administrador local con sus credenciales (se guardan como hash Argon2id + DPAPI; nunca en texto plano ni en el repositorio) y activa los días deseados. El panel permite renovar, desactivar y cambiar la contraseña. La protección es offline y no inviolable; ver `ARQUITECTURA.md`.

## 6. GPU y CUDA

El motor del paquete portable incorpora **PyTorch 2.4.1 CPU + torch-directml 0.2.5** (experimental). En pruebas reales con Intel HD 520, DirectML pasó una sonda básica pero falló en una convolución del sintetizador RVC; por eso el modo **Automático** usa CUDA si existe y, si no, **CPU**. DirectML solo se usa al elegir explícitamente **Forzar GPU** y la sonda inicial no lo inicializa (se sondea al pulsar *Reanalizar motor*).

- **Detección de NVIDIA/CUDA:** `probe.py` comprueba `torch.cuda.is_available()`, número de GPUs, memoria y nombre. Si el motor expone CUDA, la interfaz lo muestra y el entrenamiento puede usar `-g 0` (precisión fp16/fp32 según la regla de RVC).
- **Para entrenar con NVIDIA CUDA** hay que instalar en `engines/runtime/python` una variante CUDA de PyTorch compatible (por ejemplo `torch==2.7.1+cu128 torchaudio==2.7.1+cu128` desde el índice de PyTorch) y contar con un driver NVIDIA actual. El paquete CPU/DirectML no incluye las bibliotecas CUDA por tamaño. La aplicación nunca simula GPU.
- Modo de dispositivo en Configuración: `auto` (CUDA si existe; si no, CPU), `cpu` (fuerza CPU) o `gpu` (fuerza CUDA o DirectML experimental; error claro si ninguno está disponible).

## 7. Verificación de la instalación

```powershell
engines\runtime\python\python.exe -s -u engines\worker\probe.py
# Debe imprimir una línea PAR2_JSON {...} con "ok": true y "missing_assets": []

cargo test --release --lib --features custom-protocol --manifest-path src-tauri\Cargo.toml
npm test
npm run build
```
