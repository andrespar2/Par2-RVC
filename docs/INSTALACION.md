# Instalación y compilación

Par2 RVC se distribuye de dos formas:

1. **Paquete portable (`Par2-RVC-Portable-1.0.0.zip`)**: contiene el ejecutable, el motor RVC con su runtime Python, los pesos, ffmpeg/ffprobe y las voces TTS. No requiere instalar Rust, Node.js ni Python en el equipo destino.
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
#    o bien: npm run build; cargo run --manifest-path src-tauri\Cargo.toml
```

`setup_engine.ps1`:

- Localiza `uv` (PATH, `%APPDATA%\Python\Python3xx\Scripts` o `%USERPROFILE%\.local\bin`). Si no existe: `pip install uv` o el instalador oficial de Astral.
- Instala Python 3.12 standalone y lo copia a `engines/runtime/python` (relocalizable).
- Instala `engines/requirements-engine.txt` con `uv pip install --index-strategy unsafe-best-match`: PyTorch 2.4.1 CPU, torch-directml, torchaudio, torchvision, transformers 4.49, FAISS CPU, librosa, AstraF0 (código en RVC), piper-tts 1.9.2, etc.
- Descarga con `scripts/download_engine_assets.ps1` los pesos oficiales: HuBERT (`hubert_base`), `pretrained_v2/f0G40k.pth`, `f0D40k.pth`, `f0G48k.pth`, `f0D48k.pth`, `astraf0.pt`, `mute.zip` (muestras de silencio), `ffmpeg.exe`, `ffprobe.exe` y voces Piper (`es_ES-davefx-medium`, `es_MX-claude-high`, `en_US-amy-medium`).
- Crea `engines/rvc/assets/weights`, `assets/indices` y `logs`.

El código de RVC WebUI está fijado en `engines/rvc` (commit `918fd76`, 27/12/2026) y los workers propios en `engines/worker`.

### Estructura del repositorio

```
Par2-RVC/
├─ src/                     Interfaz React + TypeScript (páginas, componentes, estado, estilos)
├─ src-tauri/               Backend Rust (Tauri 2)
│  └─ src/
│     ├─ audio.rs           Dispositivos CPAL, ffprobe/ffmpeg, ondas, codificación con metadatos IA
│     ├─ realtime.rs        Captura/reproducción sin bloqueos, rubato, worker TCP, grabación
│     ├─ training.rs        Trabajos, control (pausa/reanudar/cancelar), eventos, exportación
│     ├─ convert.rs         Conversión offline por lotes con el CLI oficial de RVC
│     ├─ tts.rs             Voces SAPI/Piper, generación y conversión RVC en dos etapas
│     ├─ sync.rs            Cliente GitHub, cola secuencial persistente, reintentos, releases
│     ├─ engine.rs          Descubrimiento del motor, sonda de capacidades, validación de modelos
│     ├─ storage.rs         Escritura atómica, SHA-256, carpetas, bootstrap
│     ├─ db.rs / rows.rs    SQLite (WAL), migraciones v1→v4, consultas
│     ├─ state.rs           Estado compartido, ajustes, copias de seguridad
│     └─ commands/          Comandos Tauri por dominio
├─ engines/
│  ├─ rvc/                  RVC WebUI (MIT) + assets descargados (no versionados)
│  ├─ worker/               Workers Python propios y scripts SAPI
│  ├─ runtime/              Python, dependencias, binarios y voces (no versionado)
│  └─ requirements-engine.txt
├─ scripts/                 setup_engine.ps1, download_engine_assets.ps1, build_portable.ps1, publicar_release
├─ docs/                    Documentación en español y capturas
├─ tests/                   Pruebas de frontend y de integración
├─ PROJECT_STATUS.md        Estado verificado, pendientes y pruebas
└─ CHANGELOG.md
```

## 3. Compilación Release

```powershell
npm run build                                   # TypeScript + Vite -> dist/
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml
# Resultado: src-tauri\target\release\par2-rvc.exe (recursos del frontend embebidos)
```

El ejecutable release se llama `par2-rvc.exe`; el paquete portable lo renombra a `Par2-RVC.exe` junto a `engines/` y la documentación.

Para generar el ZIP portable:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1
# Resultado: release\Par2-RVC-Portable-1.0.0.zip + SHA256SUMS.txt
```

`build_portable.ps1` copia el ejecutable, el motor (sin experimentos de entrenamiento ni cachés), los pesos imprescindibles, el runtime Python con sus paquetes, ffmpeg/ffprobe, voces Piper, documentación y avisos de terceros; después comprime con `zipfile` (deflate) y calcula SHA-256.

## 4. Dónde se guardan los datos

- Configuración de arranque: `%APPDATA%\Par2RVC\bootstrap.json` (solo apunta a la carpeta de almacenamiento).
- Almacenamiento por defecto: `%LOCALAPPDATA%\Par2RVC\data` (se puede cambiar desde Configuración; la migración copia todo y conserva la carpeta anterior).
- Subcarpetas: `par2rvc.db`, `models/`, `datasets/`, `recordings/`, `outputs/`, `tts/`, `training/`, `avatars/`, `sync/`, `backups/`, `logs/`, `tmp/`.
- Copias de seguridad de la base de datos: `backups/par2rvc-AAAAMMDD-HHMMSS.db` (se conservan las 5 últimas; se hace una al iniciar).

## 5. GPU y CUDA

El motor del paquete portable incorpora:

- **PyTorch 2.4.1 CPU + torch-directml 0.2.5**: el paquete incluye DirectML, pero es **experimental**. En las pruebas reales con una GPU integrada Intel HD 520, DirectML pasó una sonda básica pero falló en una convolución del sintetizador RVC (`RuntimeError: unknown error`). Por eso el modo **Automático** usa CUDA si existe y, si no, **CPU**; DirectML solo se usa al elegir explícitamente **Forzar GPU** (y puede fallar según la GPU). El entrenamiento con este motor se ejecuta en CPU.
- **Detección de NVIDIA/CUDA**: la sonda (`probe.py`) comprueba `torch.cuda.is_available()`, número de GPUs, memoria y nombre. Si el motor expone CUDA, la interfaz lo muestra y el entrenamiento puede usar `-g 0` (GPU) con precisión fp16/fp32 según la regla de RVC (≥4 GiB y SM ≥5.3; Pascal/GTX16 en fp32).
- **Para entrenar con NVIDIA CUDA** hay que instalar en `engines/runtime/python` una variante CUDA de PyTorch compatible (por ejemplo `torch==2.7.1+cu128 torchaudio==2.7.1+cu128` desde el índice de PyTorch, como documenta RVC en `requirments_cu128_py312.txt`) y contar con un driver NVIDIA actual. El paquete CPU/DirectML no incluye las bibliotecas CUDA por tamaño. La aplicación nunca simula GPU: si CUDA no está disponible, entrena en CPU y lo indica.
- Modo de dispositivo en Configuración: `auto` (CUDA si existe; si no, CPU), `cpu` (fuerza CPU ocultando CUDA y DirectML) o `gpu` (fuerza CUDA o, si no hay, DirectML experimental; error claro si ninguno está disponible).

## 6. Verificación de la instalación

```powershell
engines\runtime\python\python.exe -s -u engines\worker\probe.py
# Debe imprimir una línea PAR2_JSON {...} con "ok": true y "missing_assets": []

cargo test --manifest-path src-tauri\Cargo.toml
npm test
npm run build
```
