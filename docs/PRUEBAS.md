# Pruebas — Par2 RVC 1.1.0-beta.1

**Desarrollado por: andrespar2**

Este documento describe cómo se prueba la aplicación. Los resultados concretos de la versión beta.2 (fecha, entorno, evidencias y limitaciones) están en [`TEST_REPORT.md`](../TEST_REPORT.md); los de la rama `fix/tts-realtime-audio-optimization` están en `TEST_REPORT.md` §9 y [TTS_TIEMPO_REAL.md](TTS_TIEMPO_REAL.md). Lo que no se haya ejecutado realmente se marca como **NO VERIFICADO**.

## Pruebas añadidas en la rama `fix/tts-realtime-audio-optimization`

```powershell
# Unitarias (desde la raíz del repo)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo test --manifest-path src-tauri\Cargo.toml --lib -- --test-threads=1
npm test
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -p "test_*.py" -v

# Integración real del worker (modelo CPU; el protocolo legacy 2/3 sigue soportado)
engines\runtime\python\python.exe -s -u tests\integration\realtime_worker_smoke.py --model engines\rvc\assets\weights\par2_smoke_v1.pth --index engines\rvc\assets\indices\par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index --input <wav16k> --blocks 2 --device cpu
engines\runtime\python\python.exe -s -u tests\integration\realtime_worker_protocol.py --model engines\rvc\assets\weights\par2_smoke_v1.pth --index engines\rvc\assets\indices\par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index --input <wav16k>
```

E2E focalizadas (app release con `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`):

- **Aislamiento obligatorio:** `PAR2RVC_SECURITY_DIR` apuntando a una carpeta temporal vacía y `%APPDATA%\Par2RVC\bootstrap.json` en UTF-8 **sin BOM** con la clave exacta `{"storage_root": "C:\\...\\store"}`. Verificar con `get_settings` que `storageRoot` es el temporal antes de ejecutar; una clave incorrecta (p. ej. `storageRoot`) hace que la app use el almacén real.
- `node tests/e2e/tts-realtime-fix.mjs`: catálogo TTS real, SAPI/Piper corto/largo/cambio de voz/MP3, errores claros, id huérfano, reconciliación y aviso en UI, persistencia tras recargar y controles de tiempo real.
- `node tests/e2e/realtime-session-fix.mjs`: sesiones reales de tiempo real en modo Automático (CPU, VAD, pitch automático, grabación WAV) y Manual (respeta bloque/contexto/crossfade/pitch sin cambios automáticos); comprueba cero duplicados, métricas y parada limpia.
- `node tests/e2e/compat-fix.mjs`: importar modelo y dataset, y conversión real WAV→MP3.
- `tests/e2e/ui-smoke.mjs` se adaptó al selector Automático/Manual (bloque manual fijado tras pulsar «Manual»); su ejecución completa de 20 pasos queda pendiente en un equipo con GPU/tiempo suficiente.

## Pruebas añadidas en la rama `feat/audio-engines-and-optimization` (1.1.0-beta.1)

```powershell
# Modelos de audio (Demucs + RNNoise) con verificacion SHA-256
powershell -ExecutionPolicy Bypass -File scripts\download_audio_models.ps1
# Unitarias
cargo test --manifest-path src-tauri\Cargo.toml --lib -- --test-threads=1
npm test
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -p "test_*.py" -v
# Integracion real de motores (separa 2/4/6 pistas y reduce ruido con SNR)
engines\runtime\python\python.exe -s -u tests\integration\audio_tools_real.py --input <wav_con_voz> --out test-output\audio-tools-results.json
# E2E de la app release/portable con almacen y seguridad temporales
node tests\e2e\audio-tools-fix.mjs
```

El E2E de audio requiere `PAR2RVC_EXPECT_STORE` opcional con parte de la ruta temporal para comprobar el aislamiento; usa `audio://progress`/invocaciones reales y verifica las pistas y el audio procesado en disco y en Grabaciones. Resultados en `TEST_REPORT.md` §10 y detalle de motores en [MOTORES_AUDIO.md](MOTORES_AUDIO.md).

## 1. Entorno de referencia

- Windows 10 Pro 19045 x64, Intel Core i5-6200U (2 núcleos/4 hilos), 7,9 GB RAM, Intel HD Graphics 520.
- **Sin GPU NVIDIA/CUDA** y **sin VB-CABLE**: CUDA, DirectML físico y micrófono virtual físico quedan **NO VERIFICADOS**.
- Rust 1.100, Node 24.21, npm 11.19, PowerShell 5.1, motor en `engines/` con Python 3.12, PyTorch 2.4.1+cpu, ffmpeg/ffprobe y Piper.

## 2. Pruebas unitarias

```powershell
cargo test --release --lib --features custom-protocol --manifest-path src-tauri\Cargo.toml
npm test
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v
```

- **Rust:** incluye `process.rs` (captura de salida y registro; timeout que mata y marca error), `security.rs` (alta/login/bloqueo persistente, ciclo activar/vencer/renovar/desactivar, corrupción y rollback de revisión, reglas de validación), `db.rs` (migraciones hasta v5 y columna `phases_json`), `storage.rs` (escritura atómica, SHA-256, nombres).
- **Frontend (`node --test`):** utilidades de formato, etiquetas de estado, categorías (incluida Administración) y etapas (incluida Exportación).
- **Python:** pruebas de workers existentes. Las pruebas específicas de progreso/cancelación se cubren en la prueba real de entrenamiento.

## 3. Verificación estática y compilación

```powershell
npm run build
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml
```

El binario queda en `src-tauri\target\release\par2-rvc.exe` con `dist/` embebido.

## 4. Pruebas E2E de interfaz real (WebView2 + CDP)

**Aislamiento obligatorio:** para no tocar datos ni seguridad reales del equipo, lanzar la app con:

- Almacén temporal: escribir `%APPDATA%\Par2RVC\bootstrap.json` **sin BOM** apuntando a una carpeta temporal (p. ej. `%LOCALAPPDATA%\Temp\opencode\par2-e2e-data`).
- Seguridad temporal vacía: variable `PAR2RVC_SECURITY_DIR=%LOCALAPPDATA%\Temp\opencode\par2-sec-e2e` (borrar antes de cada ejecución).
- `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`.
- La prueba genera credenciales efímeras aleatorias para el administrador de la carpeta temporal y nunca las imprime ni guarda. Al terminar, eliminar `bootstrap.json` para devolver la app al almacén real.

```powershell
node tests\e2e\ui-smoke.mjs              # E2E completo (TTS+RVC y tiempo real reales, ~3 min)
node tests\e2e\ui-smoke.mjs --skip-realtime
```

Pasos cubiertos por `ui-smoke.mjs`:

1. **Activación:** pantalla de producto no activado; el backend rechaza comandos protegidos (`save_settings`) sin activación.
2. **Administración desde la UI:** atajo `Ctrl+Alt+Shift+A`; alta local del administrador; activación de 15 días; cambio de contraseña; cierre de sesión; contraseña antigua rechazada; nueva contraseña aceptada; lista de procesos visible.
3. **Inicio:** interfaz en español, sonda del motor finalizada, navegación sin GitHub y crédito visible.
4. **Biblioteca:** importación de modelo RVC real y visibilidad en la interfaz.
5. **Dataset/Entrenamiento:** dataset listado y formulario funcional.
6. **Secciones:** tiempo real, conversión, grabaciones, historial y configuración.
7. **TTS+RVC real:** voz Piper convertida con modelo demo; comprobación de archivos base y convertido.
8. **Conversión offline real:** WAV → MP3 con RVC y visibilidad en Grabaciones.
9. **Tiempo real real:** sesión con monitorización y grabación; detención limpia y resumen (sin VB-CABLE, salida a dispositivo real).
10. **Ciclo de activación:** vencimiento real con duración fraccionaria mínima (~1,7 s) usada solo por invoke de prueba; pantalla «La activación ha vencido»; TTS bloqueado en backend; personajes conservados; desactivación → pantalla «Activación desactivada»; renovación 30 días → vuelve el shell; logout.
11. **Historial e inicio final** con contadores actualizados.

La prueba escribe evidencias en `test-output/e2e-results.json` y capturas en `docs/capturas/`. En la ejecución beta.2 el resultado fue **20/20 pasos correctos, 0 fallidos, 0 errores de consola** (ver `TEST_REPORT.md` §4).

## 5. Prueba real de progreso de entrenamiento

Script: `test-output/train-progress-test.mjs` (prueba de integración ejecutada sobre la app real con CDP). Flujo:

1. Dataset con 2 clips de 3,4 s + silencios mute del motor; 3 épocas, batch 4, 40 kHz, CPU, checkpoint cada época.
2. Se registra cada cambio de estado/etapa/época/progreso/fase y se comprueba que el progreso activo nunca alcanza 100 %.
3. Al iniciar la época 2 (checkpoint de la época 1 guardado) se cancela: estado `cancelled`, sin procesos Python de entrenamiento huérfanos, con `G_*.pth`/`D_*.pth` en disco y líneas de checkpoint en `worker.log`.
4. Se reanuda el trabajo: debe cargar el checkpoint, continuar desde la época 2, completar las 3 épocas, dejar todas las fases en `done`, generar modelo + índice, aparecer en la biblioteca y no dejar procesos Python.
5. Se contrastan épocas/porcentajes/pérdidas con los eventos y el log del motor.

Evidencias: `test-output/train-progress-results.json` y `test-output/train-progress.log`.

## 6. Verificación de procesos y ausencia de huérfanos

Durante/después de las pruebas se comprueba en Windows que no quedan `par2-rvc.exe`, `python.exe` de workers/entrenamiento/tiempo real, ni procesos `cmd.exe`/`powershell.exe` de la aplicación. El código de la app no usa `taskkill.exe` ni `cmd /c`; PowerShell solo aparece mientras dura una llamada SAPI (con timeout) o el script de voz.

```powershell
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match 'training_worker|realtime_worker|offline_convert|train\.train|sapi_tts|list_sapi_voices' } | Select-Object ProcessId,Name,CommandLine
```

## 7. Paquete portable

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 -Version 1.1.0-beta.1 -SkipBuild -CompressionLevel 1
```

- Extraer el ZIP a una carpeta temporal, lanzar `Par2-RVC.exe` con `PAR2RVC_SECURITY_DIR` temporal vacío y CDP 9222.
- Los datos deben quedar en el almacén temporal (bootstrap sin BOM) y no en el real.
- Ejecutar `node tests\e2e\portable-check.mjs`: activa la app portable en la carpeta de seguridad temporal, comprueba interfaz embebida sin GitHub, motor dentro de la carpeta portable, TTS Piper y conversión RVC real con modelo real.
- Verificar SHA-256 del ZIP contra `release\SHA256SUMS.txt`.

## 8. Pruebas de publicación (GitHub)

- Etiquetas previas conservadas (`v1.0.0`, `v1.0.0-beta.1`) y nueva etiqueta anotada de beta.2.
- Commits en español con cambios lógicos; sin credenciales ni datos personales en el historial ni en los artefactos.
- Release `v1.0.0-beta.2` como **prerelease** con ZIP portable + `SHA256SUMS.txt`; API de GitHub: `draft=false`, `prerelease=true`, recursos en estado `uploaded` y digest SHA-256 coincidente.
- Release `v1.0.0-beta.3` (id `501659233`) como **prerelease** con ZIP `Par2-RVC-Portable-1.0.0-beta.3.zip` (1 277 917 762 bytes, digest `sha256:dd40860663015b84c8173f85db171ef933fed223bf1dd16b497ac4bc3acac11e`) y `SHA256SUMS.txt`, ambos `uploaded`; `v1.0.0`, `v1.0.0-beta.1` y `v1.0.0-beta.2` intactos. Portable verificado 5/5 (`test-output/portable-results.json`).
- Release `v1.1.0-beta.1` (id `504683812`, publicado 2026-12-31T00:03:39Z, tag → `b04101d`) como **prerelease** con el portable distribuido en 5 partes `.zip.001`–`.005` (269 694 673 B cada una), `SHA256SUMS.txt` y `Unir_Y_Extraer_Par2RVC.ps1` para reconstruir y verificar el ZIP completo (1 348 473 365 B, SHA-256 `3ada1054…8c6`); los 7 recursos en estado `uploaded` con digest API coincidente. Portable verificado en aislamiento 5/5 + E2E de Separación/Reducción de ruido. `v1.0.0` y beta.1–beta.3 intactos.

## 9. Rastreo de secretos antes de publicar

```powershell
# Busca credenciales reales (introduce el patron solo en la consola local, nunca en archivos)
git grep -n -I -E "andrespar2_admin" ; git log --all -S "andrespar2_admin"
# Revisar que no exista ningun archivo de seguridad dentro del repo/artefactos
Get-ChildItem -Recurse -File -Include admin.dat,activation.dat,anchor.dat
```

El resultado debe ser vacío de contraseñas en código, documentación, logs, configuración y artefactos. Las credenciales reales del administrador solo existen en la carpeta de seguridad local del equipo del propietario (hash + DPAPI; nunca texto plano).

## 10. Limitaciones de validación

- **NO VERIFICADO:** CUDA (sin GPU NVIDIA), DirectML físico (solo se documenta el resultado fallido previo con Intel HD 520), enrutado a VB-CABLE/micrófono virtual físico, y teclados/regiones distintos de es-ES.
- La protección offline no puede verificarse contra un atacante con control total del equipo; solo se prueba la detección de corrupción, cambios de revisión y retroceso de reloj.
- Las pruebas de vencimiento usan una duración fraccionaria mínima por invoke; la UI solo admite días enteros 1–3650.
