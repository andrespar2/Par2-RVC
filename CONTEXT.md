# CONTEXT.md — Memoria técnica de Par2 RVC

> **Documento vivo.** Actualizar tras cada modificación relevante. El código es la fuente
> principal de verdad; si este documento y el código difieren, corregir este documento y
> registrarlo en la sección Q.

## A. Instrucciones para futuras IAs

1. Lee este archivo antes de tocar código; empieza por **B (resumen)** y **P (continuación)**.
2. Identifica la última tarea, los archivos afectados y el siguiente paso pendiente.
3. Revisa solo los archivos relacionados con la tarea (usa `grep` y lectura por rangos).
4. Consulta `AUDITORIA_INICIAL.md`, `PROJECT_STATUS.md`, `TEST_REPORT.md`, `CHANGELOG.md`,
   `README.md` y `docs/` cuando aporten contexto.
5. Respeta la arquitectura y decisiones de la sección I. **No reconstruyas el proyecto desde
   cero** ni sustituyas componentes funcionales (RVC, SQLite, audio, TTS, UI) sin ventaja
   técnica demostrada.
6. No repitas auditorías completas si este documento está actualizado; si hay incoherencias,
   investígalas y actualiza el contexto.
7. Verifica el código real y ejecuta las pruebas relacionadas antes de declarar éxito.
8. No publiques releases ni subas cambios sin pruebas verificadas. Marca lo no probado como
   **NO VERIFICADO**.
9. Nunca escribas credenciales, contraseñas, tokens ni secretos en el repositorio,
   documentación, logs, argumentos de línea de comandos ni artefactos. Las pruebas E2E usan
   credenciales aleatorias efímeras en una carpeta de seguridad temporal.
10. Antes de terminar la sesión: actualiza secciones afectadas, el punto P y añade entrada en Q.

Commits: mensajes en español, pequeños, un cambio lógico por commit, sin fuerza-push, sin
sobrescribir trabajo ajeno.

## B. Resumen rápido

- **Nombre:** Par2 RVC (`par2-rvc`, Tauri `com.par2rvc.app`). **Crédito:** Desarrollado por: andrespar2.
- **Descripción:** app de escritorio Windows para entrenar y usar modelos de voz RVC:
  biblioteca, entrenamiento real, conversión, tiempo real, TTS (SAPI/Piper), grabaciones,
  historial, administración local con activación temporal 100 % offline.
- **Tecnologías:** Rust (Tauri 2), React 19 + TypeScript 5.9 + Vite 8, SQLite WAL, Python 3.12
  aislado (RVC WebUI `918fd76` MIT, PyTorch 2.4.1+cpu, AstraF0, HuBERT, FAISS, Piper 1.9),
  CPAL/Rubato, `sysinfo`, Argon2id + DPAPI, ffmpeg.
- **Estado:** **`1.1.0-beta.1` publicada y verificada como prerelease** (tag anotado
  `v1.1.0-beta.1` → `b04101d`, merge de `feat/audio-engines-and-optimization` en `main`; release
  id `504683812`, publicado 2026-12-31T00:03:39Z). Se conservan intactas las versiones publicadas
  `1.0.0`, `1.0.0-beta.1`, `1.0.0-beta.2` y `1.0.0-beta.3` (tag `v1.0.0-beta.3` → `8474fcd`,
  release id `501659233`).
- **Última actualización:** 2026-12-30 local / 2026-12-31 UTC.
- **Último commit relevante:** merge `b04101d` (etiquetado `v1.1.0-beta.1`) y commit final de
  documentación; rama `feat/audio-engines-and-optimization` con motores Demucs/RNNoise, nuevas
  secciones de audio y optimización de peso (ver sección T).
- **Tarea en curso:** ninguna pendiente de la entrega 1.1.0-beta.1; ver sección T y
  `docs/MOTORES_AUDIO.md`. Pendientes NO VERIFICADOS: escucha humana, GPU física y VB-CABLE.

## C. Descripción general

Par2 RVC resuelve entrenamiento y conversión de voz con IA en local, sin servidores externos:
datasets con consentimiento, entrenamiento RVC real con checkpoints y reanudación, conversión
por lotes, tiempo real por micrófono, TTS local con RVC opcional, biblioteca por personajes,
grabaciones e historial. En beta.2 se añade administración local discreta y activación temporal
offline, y se retira GitHub de la aplicación.

**Funcionalidades existentes:** biblioteca (importar/validar/exportar/integridad), datasets,
entrenamiento RVC real con fases y progreso real, conversión offline, tiempo real con grabación,
TTS SAPI/Piper (±RVC), grabaciones, historial, configuración (motor, almacenamiento, defaults),
administración local (setup/login/bloqueo/cambio de contraseña/procesos), activación offline
(activar/renovar/desactivar por días, vencimiento, corrupción/rollback), gate de activación.

**Limitaciones:** CUDA/DirectML físico y VB-CABLE **NO VERIFICADOS** (hardware ausente); la
protección offline no es inviolable; CPU lento; un equipo sin admin inicializado puede ser
inicializado por quien tenga acceso local (el propietario debe hacerlo antes de distribuir).

## D. Arquitectura y funcionamiento

```mermaid
flowchart LR
    UI[React 19 + Vite] -->|invoke| CMD[commands/*.rs]
    UI -->|eventos| EV[Tauri events]
    CMD --> STATE[AppState]
    STATE --> SVC[training/tts/convert/realtime/audio/engine]
    STATE --> SEC[security.rs Argon2id+DPAPI]
    SVC --> PM[process.rs ProcessManager]
    SVC --> DB[(SQLite WAL v5)]
    SVC --> FS[Almacén local]
    PM -->|spawn/timeout/kill-tree| PY[Workers Python + RVC + Piper + ffmpeg]
    PY -->|PAR2_EVENT / PAR2_PROGRESS| SVC
    SVC --> EV
    SEC --> SF[%LOCALAPPDATA%/Par2RVC/security]
```

- **Backend Rust (`src-tauri/src`):** `lib.rs` (setup, comandos, `RunEvent::Exit` →
  `shutdown_background_work`), `state.rs` (`AppState` con `security: Arc<SecurityService>`),
  `process.rs`, `security.rs`, `training.rs`, `realtime.rs`, `tts.rs`, `convert.rs`, `audio.rs`,
  `engine.rs`, `storage.rs`, `db.rs` (v5), `rows.rs`, `models.rs`, `commands/` (incluye
  `admin.rs`; `sync.rs` eliminado).
- **Frontend (`src/`):** `App.tsx` (gate, panel admin global, atajo `Ctrl+Alt+Shift+A`, toasts
  globales), `state/AppContext.tsx` (activation polling 8 s, adminOpen), `api.ts`, `types.ts`,
  `activation.ts`, `components/ActivationGate.tsx`, `components/AdminPanel.tsx`,
  `pages/TrainingPage.tsx` (fases), `pages/SettingsPage.tsx` (Acerca de + créditos), resto de
  páginas sin cambios funcionales. `SyncPage.tsx` y `GitHubIcon.tsx` eliminados.
- **Procesos:** todo proceso externo pasa por `process::manager()` (`run_command` con timeout y
  captura stdout/stderr; `spawn_child` para larga duración). `kill_tree` usa `sysinfo`, mata
  hijos→padre, nunca `taskkill.exe`. PowerShell solo SAPI (`-NoProfile -NonInteractive`, caché
  de voces, timeouts). `CREATE_NO_WINDOW`.
- **Entrenamiento:** `training_worker.py` orquesta etapas RVC; `train/train.py` emite
  `PAR2_PROGRESS {event,...}` por stdout (resume, already_trained, epoch_start, batch,
  epoch_end, checkpoint, complete). El worker lo traduce a eventos `progress` con fracción real
  `((época-1)+batch/total_batches)/épocas`, ETA solo con avance real y checkpoints. Rust aplica
  pesos (`preprocess` 0–5 %, `pitch` 5–16 %, `hubert` 16–34 %, `prepare` 34–36 %, `train`
  36–90 %, `export` 90–92 %, `index` 92–97 %, `verify` 97–99 %), limita a 0.99 mientras está
  activo, persiste `phases_json` y solo pone 1.0 al exportar/validar. La UI usa `floor` y tope
  99 % en activo. Cancelación: stdin `cancel` → `TerminateJobObject` (Job Object con
  `KILL_ON_JOB_CLOSE`); si no responde, hilo acotado de Rust llama a `kill_tree` (~11 s).
  Pausa: `NtSuspendProcess`/`NtResumeProcess`. Reanudación: `resume=true`, RVC carga último
  checkpoint; si ya estaba completo, `export_inference_from_checkpoint` reconstruye el `.pth`.
  **Nota crítica:** el lector de stdin del worker en Windows usa `PeekNamedPipe` + `ReadFile`
  solo cuando hay datos; iterar `sys.stdin`/`os.read` en un hilo bloqueaba el GIL e impedía
  importar PyTorch (deadlock real detectado y corregido).
- **Seguridad/activación:** archivos DPAPI en `%LOCALAPPDATA%\Par2RVC\security`
  (`admin.dat`, `activation.dat`, `anchor.dat`; override `PAR2RVC_SECURITY_DIR` solo pruebas).
  Argon2id 64 MiB/t=3/p=1, sal aleatoria; sesiones 30 min; bloqueo 5 fallos/300 s persistido;
  `admin.dat` corrupto bloquea `setup_admin` (no re-inicializa). Activación con revisión y
  ancla `max_seen_utc` (escritura ≤60 s), tolerancia rollback 300 s, estados `unactivated`,
  `active`, `expired`, `inactive`, `corrupt`, `clock_rollback`; reparación solo admin.
  `activate(days)` admite fracciones mínimas para pruebas internas; UI solo enteros 1–3650.
- **Frontend gate:** Shell solo si `activation.usable`; si no, `ActivationGate` a pantalla
  completa con enlace discreto de admin; `AdminPanel` modal siempre accesible por atajo/triple
  clic; polling 8 s. Backend protegido con `require_active()` en import/export modelos, import
  datasets, start/resume training, convert, realtime_start, tts_generate, save_settings y
  change_storage_root.
- **Almacenamiento:** `%LOCALAPPDATA%\Par2RVC\data` (bootstrap `%APPDATA%\Par2RVC\bootstrap.json`,
  sin BOM al escribirlo), SQLite WAL v5 (`phases_json` en `training_jobs`), backups (5), escritura
  atómica. Tablas `sync_queue`/`sync_history` conservadas sin uso.

## E. Estructura de archivos y directorios

| Ruta | Propósito / notas |
|---|---|
| `src-tauri/src/process.rs` | Gestor de procesos, timeouts, captura, kill-tree, `shutdown_all`. |
| `src-tauri/src/security.rs` | Admin Argon2id/DPAPI/sesiones/bloqueo + activación/ancla. |
| `src-tauri/src/commands/admin.rs` | Comandos Tauri admin/activación; nunca registra contraseñas. |
| `src-tauri/src/training.rs` | Control de trabajos, parser de eventos, fases, cancelación. |
| `src-tauri/src/lib.rs` | Setup, comandos registrados, limpieza al salir. |
| `src-tauri/src/state.rs` | `AppState` con `security`; sin `SyncManager`. |
| `src-tauri/src/db.rs`, `rows.rs`, `models.rs` | Esquema v5, DTOs; sin tipos Sync. |
| `src-tauri/src/engine.rs`, `audio.rs`, `convert.rs`, `tts.rs`, `realtime.rs` | Migrados a `process::manager()` con timeouts; TTS con caché SAPI y `-NonInteractive`; sonda DirectML diferida. |
| `src/App.tsx`, `state/AppContext.tsx`, `api.ts`, `types.ts`, `activation.ts` | Gate, admin global, polling activación, API admin. |
| `src/components/ActivationGate.tsx`, `AdminPanel.tsx` | Pantalla de activación/vencimiento y panel modal discreto. |
| `src/pages/TrainingPage.tsx` | Muestra fases, progreso real y tope 99 % activo. |
| `src/pages/SettingsPage.tsx` | Acerca de, crédito andrespar2, sin GitHub, triple clic versión → admin. |
| `engines/rvc/train/train.py` | Parche mínimo `PAR2_PROGRESS` + flush antes de `os._exit(0)`. |
| `engines/worker/training_worker.py` | Job Objects, `PeekNamedPipe`, parser de eventos, cancelación sin `taskkill`. |
| `engines/worker/probe.py` | DirectML solo con `PAR2RVC_PROBE_DIRECTML=1`. |
| `tools/uploader/` | Crate Rust separado para subir assets de release (`par2-upload-asset.exe`). |
| `scripts/publish_release.ps1` | Compila/usar `tools/uploader`; publica ZIP + SHA256SUMS. |
| `scripts/build_portable.ps1` | Default `1.0.0-beta.3`; LEEME con activación/admin y crédito. |
| `tests/e2e/ui-smoke.mjs` | E2E 20 pasos con admin/activación, sin GitHub. |
| `tests/e2e/portable-check.mjs` | Verificación portable; activa seguridad temporal propia. |
| `AUDITORIA_INICIAL.md`, `PROJECT_STATUS.md`, `TEST_REPORT.md`, `CHANGELOG.md`, `README.md`, `CONTEXT.md` | Documentación viva. |
| `docs/` | ARQUITECTURA, INSTALACION, USO, PRUEBAS, SOLUCION_PROBLEMAS, MICROFONO_VIRTUAL, capturas 01–14 (sin 09-github). `GITHUB_SYNC.md` eliminado. |

## F. Tecnologías y dependencias

- Rust: `tauri 2` (`protocol-asset`), plugins dialog/opener, serde, tokio, rusqlite 0.32
  (bundled), uuid, chrono, anyhow, thiserror, parking_lot, sha2, hex, base64, cpal, rubato,
  hound, **argon2 0.5 + rand_core 0.6 (getrandom)**, zip, walkdir, dirs, sysinfo 0.33,
  once_cell, regex, rtrb. **Retirados del binario:** reqwest, sha1, keyring, urlencoding.
- Frontend: React 19, TypeScript 5.9, Vite 8, lucide-react; `node --test` para utilidades.
- Motor: Python 3.12 standalone, PyTorch 2.4.1+cpu, torchvision/audio, transformers 4.49,
  FAISS CPU, librosa, AstraF0, HuBERT, Piper 1.9.2, ffmpeg/ffprobe en `engines/runtime`.
- Publicación: `tools/uploader` (reqwest, rustls, tokio, serde_json) — fuera de la app.
- Versiones: Cargo `1.0.0-beta.3`; package.json/lock `1.0.0-beta.3`; tauri.conf `1.0.0-beta.3`.

## G. Instalación, compilación y pruebas

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1
npm run build
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml
cargo test --release --lib --features custom-protocol --manifest-path src-tauri\Cargo.toml
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
npm test
engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v
powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 -Version 1.0.0-beta.3
powershell -ExecutionPolicy Bypass -File scripts\publish_release.ps1 -Version 1.0.0-beta.3 -NotesFile release\RELEASE_NOTES.md -Prerelease
```

E2E requiere app abierta con `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
y aislamiento: `bootstrap.json` **sin BOM** apuntando a almacén temporal + `PAR2RVC_SECURITY_DIR`
temporal vacío; la prueba genera credenciales aleatorias efímeras. Tras las pruebas, eliminar
`bootstrap.json` para restaurar el almacén real. Scripts de prueba de integración en
`test-output/` (gitignored): `train-progress-test.mjs`, `admin-persist-test.mjs`.

## H. Funcionalidades (implementación y pruebas)

- **Biblioteca/datasets/conversión/TTS/tiempo real:** sin cambios de arquitectura; procesos
  migrados a timeouts y registro; verificado por E2E (ver TEST_REPORT).
- **Entrenamiento:** ver D; verificado por prueba real corta (2 clips + mute, 3 épocas, batch 4,
  cancelación en época 2 y reanudación) — resultados en TEST_REPORT §5.
- **Administración/activación:** unitarias Rust + E2E UI (alta, activación 15 días, cambio de
  contraseña, logout, contraseña antigua rechazada, nueva aceptada; vencimiento real, gate,
  bloqueo backend, desactivación, renovación, datos intactos) + prueba de reinicio/persistencia
  y bloqueo por 5 intentos (TEST_REPORT §6).
- **Procesos:** unitarias `process.rs` (captura y timeout); E2E tiempo real/entrenamiento; sin
  huérfanos comprobado en pruebas.

## I. Decisiones técnicas

- Conservar RVC/workers/SQLite/UI; auto = CUDA si no CPU; DirectML experimental solo modo GPU y
  sonda manual.
- Gestor central de procesos con `sysinfo`; sin `taskkill` ni `cmd /c`; PowerShell solo SAPI.
- Entrenamiento con eventos estructurados reales; sin temporizadores; tope 99 % activo; fases
  persistentes; cancelación con Job Objects + respaldo Rust acotado.
- Worker Python: `PeekNamedPipe` para stdin (no bloqueo del GIL con PyTorch).
- Seguridad: Argon2id + DPAPI, sesiones memoria, bloqueo persistido, admin corrupto no
  re-inicializable; activación offline con revisión/ancla/rollback/corrupción; limitación
  documentada.
- Sin GitHub en la app; uploader en crate separado; tablas históricas intactas sin uso.
- Identidad: «Desarrollado por: andrespar2»; defaults neutrales; admin inicial
  `andrespar2_admin` (contraseña solo introducida localmente en el equipo).
- Español en UI/mensajes/docs; commits en español; release solo tras verificar.

## J. Estado actual

| Componente | Estado |
|---|---|
| Backend Rust (procesos, seguridad, admin, training, tts, realtime…) | Implementado, compilado; unitarias **12/12** |
| Frontend (gate, admin, fases, sin GitHub) | Implementado; build OK; **E2E 20/20** sobre binario definitivo |
| Workers/RVC (progreso, cancelación, deadlock stdin) | Implementado y verificado en real: 3 épocas, checkpoint, cancelación (49,5 % conservado), reanudación, modelo v2 validado; cancelación rápida con 0 Python en 1,2 s |
| Persistencia admin/activación tras reinicio + lockout | **Verificado en real**: activo 15 días tras reiniciar, login persistente, bloqueo 5 intentos/299 s |
| Admin real del equipo | **Inicializado localmente** con `andrespar2_admin` mediante formulario; activo 365 días; `admin.dat`/`activation.dat`/`anchor.dat` fuera del repo y cifrados |
| Documentación beta.2 | Actualizada (`TEST_REPORT.md` con resultados reales) |
| Paquete portable | **5/5 verificado** sobre el binario final; ZIP final con docs actualizadas y `.exe` idéntico al binario compilado |
| Release `v1.0.0-beta.2` | **Publicado y verificado**: prerelease id `501324575`, ZIP id `960282129` SHA-256 `78b147ed…1f1ff` (1 277 789 927 bytes) y `SHA256SUMS.txt` estado `uploaded` |
| CUDA / DirectML físico / VB-CABLE | **NO VERIFICADO** |

## K. Pruebas (resumen; detalle en TEST_REPORT.md)

- Rust **12/12**; frontend **6/6**; Python **7/7**; `npm run build` y build release **OK**.
- E2E UI real **20/20** (0 fallidos, 0 errores de consola) sobre el binario definitivo.
- Entrenamiento real: 3 épocas, 2 batches/época; cancelación en época 2 en 4,2 s sin huérfanos;
  reanudación desde checkpoint de época 1; modelo v2 40 kHz + índice validados por
  `inspect_model`; pérdidas reales; fases 8/8 `done`; 1,0 solo al completar.
- Re-verificación real de cancelación: progreso 49,5 % → 49,5 % (sin retroceso); con el cierre
  proactivo del worker, 0 procesos Python remanentes a los 1,23 s.
- Persistencia admin/activación tras reinicio + bloqueo por 5 intentos: **OK**.
- Portable extraído: **5/5** (motor, interfaz sin GitHub, Piper, conversión RVC).
- Limitaciones: CUDA, DirectML físico y VB-CABLE **NO VERIFICADOS**. La protección offline no
  es inviolable.

## L. Seguridad y datos sensibles

- Credenciales reales solo en `%LOCALAPPDATA%\Par2RVC\security` (hash Argon2id + DPAPI); nunca en
  repo/docs/logs/artefactos. `git grep` y escaneo selectivo sin contraseña.
- Pruebas usan credenciales aleatorias efímeras y `PAR2RVC_SECURITY_DIR` temporal; no se
  escriben en disco ni en resultados.
- `admin.dat` dañado no permite re-setup; `activation.dat`/`anchor.dat` dañados → `corrupt`,
  reparación solo con sesión admin y revisión nueva.
- `PAR2RVC_SECURITY_DIR` es solo para pruebas; en producción ruta por defecto.

## M. Integraciones externas

- GitHub solo repositorio/releases; app sin red (no reqwest/tokens/workers GitHub).
- Sin APIs de licencias; activación 100 % offline.
- Windows SAPI (voces locales), DPAPI/Win32, ffmpeg/ffprobe, Piper ONNX local.
- Tiempo real: TCP 127.0.0.1 con puerto efímero; worker local.

## N. Control de versiones

- Repo `https://github.com/andrespar2/Par2-RVC.git`, rama principal `main`. Rama actual
  `fix/auditoria-beta2` desde `main` (`3e644c8`).
- Tags previos intactos: `v1.0.0` → `88e4406` → `f0219da` (release `v1.0.0` id `500337489`,
  activo `Par2-RVC-Portable-1.0.0.zip` SHA-256 `c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099`);
  `v1.0.0-beta.1` → `46eaf58` → `f0219da`.
- Reglas: commits en español, sin secretos, sin subir modelos/datasets/runtime; no force-push.

## O. Problemas conocidos y tareas pendientes

- Completar/verificar prueba real de entrenamiento (en ejecución al escribir esta versión).
- Ejecutar prueba de persistencia admin tras reinicio y lockout (`test-output/admin-persist-test.mjs`).
- Recompilar binario final tras últimos cambios (safeguard `admin.dat`, fmt) y repetir pruebas.
- Construir ZIP portable beta.2, probarlo extraído y publicar prerelease + verificar API/digest.
- Inicializar administrador real en el equipo del propietario mediante formulario local seguro.
- Limitaciones NO VERIFICADAS: CUDA, DirectML físico, VB-CABLE.

## P. Punto exacto de continuación

**Estado de entrega: beta.3 verificada y publicada.** No hay tareas bloqueantes pendientes de esta misión.

1. **Última modificación:** publicación del release `v1.0.0-beta.3` (id `501659233`, prerelease,
   `published_at` 2026-12-29T00:21:49Z), tag anotado `v1.0.0-beta.3` → `8474fcd`, con ZIP id
   `961736180` (1 277 917 762 bytes, SHA-256 `dd40860663015b84c8173f85db171ef933fed223bf1dd16b497ac4bc3acac11e`)
   y `SHA256SUMS.txt` id `961768971`, ambos `uploaded` y digest API coincidente; portable 5/5;
   `v1.0.0-beta.2` (id `501324575`) y `v1.0.0` (id `500337489`) intactos; commit final de
   documentación en `main`.
2. **Objetivo cumplido:** reparación TTS (catálogo/validación/recuperación y reconciliación),
   optimización de tiempo real (secuencias, control de flujo, búferes, latencia medida, VAD,
   vocoder de fase, modos Automático/Manual y pitch automático/F0), pruebas reales, portable y
   release beta.3. Se conserva todo lo de beta.2 (administración, activación, procesos, progreso).
3. **Archivos tocados:** ver historial Git (`04b7717`, `92c3ea9`, `8d891cd`, `2981e2b`, `947526d`,
   `ed8420e`, merge `5ca9a7c`, `2f5e009`, `8474fcd` y commit final de docs).
4. **Conseguido:** Rust 19/19 serial; frontend 21/21; Python 21/21; build release OK; integración
   legacy y protocolo 4/5 OK; E2E TTS/UI 11/11; sesiones reales tiempo real auto/manual OK (0
   duplicados, latencia medida, grabación verificada, sin huérfanos); compatibilidad conversión
   WAV→MP3 OK; portable 5/5; release publicado y verificado.
5. **Qué queda pendiente:** nada crítico. Opcional/futuro:
   - Verificar CUDA/DirectML físico y VB-CABLE en hardware adecuado (siguen **NO VERIFICADOS**).
   - Escucha humana subjetiva de las grabaciones reales (pendiente de revisión del usuario;
     `test-output/realtime-session-recording.wav`).
   - `ui-smoke.mjs` completo y sesión larga con GPU compatible.
6. **Errores abiertos conocidos:** solo limitaciones de hardware no disponible, RTF > 1 en CPU
   lenta y la naturaleza no inviolable de la protección offline.
7. **Pruebas realizadas:** todas las de TEST_REPORT §§2–9.
8. **Pruebas no ejecutadas:** escucha humana, CUDA, DirectML físico, VB-CABLE, `ui-smoke` completo.
9. **Qué hacer si se continúa:** leer este CONTEXT y `TEST_REPORT.md`; mantener `process.rs`,
   `security.rs`, cierre proactivo del worker, `PeekNamedPipe`, eventos `PAR2_PROGRESS`, y el
   control de flujo/secuencias/autoconfig de tiempo real; actualizar documentación y subir versión
   si se publica.
10. **Archivos clave a revisar primero:** `TEST_REPORT.md`, `docs/TTS_TIEMPO_REAL.md`,
    `src-tauri/src/realtime.rs`, `src-tauri/src/tts.rs`, `engines/worker/realtime_worker.py`,
    `engines/worker/realtime_config.py`, `src-tauri/src/process.rs`, `src-tauri/src/security.rs`,
    `src-tauri/src/training.rs`, `scripts/publish_release.ps1`.
11. **Decisiones a respetar:** sección I; no tocar `v1.0.0`, `v1.0.0-beta.1` ni `v1.0.0-beta.2`;
    no credenciales en repo/docs/logs/artefactos; no publicar sin verificar; no `taskkill` ni
    PowerShell innecesario; no romper el sondeo no bloqueante de stdin; bootstrap de pruebas con
    clave `storage_root` (snake_case) sin BOM.

## Q. Historial de actualizaciones

### 2026-12-28 — Integración beta.2 (rama `fix/auditoria-beta2`, sin commits finales aún)

- **Resumen:** auditoría (`AUDITORIA_INICIAL.md`), tag `v1.0.0-beta.1`; nuevo `process.rs`,
  `security.rs`, `commands/admin.rs`; retirada total de GitHub (backend/frontend/dependencias y
  worker); migración SQLite v5 (`phases_json`); instrumentación `PAR2_PROGRESS` en
  `train/train.py`; worker con Job Objects, `PeekNamedPipe`, fases y cancelación fiable;
  probe DirectML diferido; `process::manager()` en todos los módulos con timeouts; TTS con
  caché SAPI y timeouts; frontend con gate de activación, panel admin discreto, créditos
  andrespar2, TrainingPage con fases y sin GitHub; uploader Rust separado y scripts de
  publicación/portable actualizados; docs reescritas (README, ARQUITECTURA, USO, INSTALACION,
  PRUEBAS, SOLUCION_PROBLEMAS, PROJECT_STATUS, CHANGELOG, TEST_REPORT, CONTEXT; eliminado
  GITHUB_SYNC.md); E2E actualizado (20 pasos).
- **Archivos afectados:** ver `git status`; principales: `src-tauri/src/{process,security,lib,
  state,training,realtime,tts,convert,audio,engine,db,rows,models}.rs`, `commands/*`,
  `src/App.tsx`, `src/state/AppContext.tsx`, `src/components/{ActivationGate,AdminPanel}.tsx`,
  `src/activation.ts`, `src/{api,types,utils}.ts`, `src/pages/*`, `engines/rvc/train/train.py`,
  `engines/worker/{training_worker,probe}.py`, `tools/uploader/*`, `scripts/*`,
  `tests/e2e/*`, `tests/frontend/*`, documentación.
- **Problemas solucionados:** C-01, C-02 (respaldo verificado en prueba real), C-03, C-04,
  I-01…I-08, deadlock de stdin/PyTorch al arrancar entrenamiento, re-init de admin dañado.
- **Problemas pendientes:** ver sección O.
- **Pruebas realizadas:** Rust 11/11, frontend 6/6, Python 7/7, build release OK, E2E 20/20;
  entrenamiento real/persistencia/portable en curso al redactar.

### 2026-12-28 — Cierre de verificación beta.2 (rama `fix/auditoria-beta2`)

- **Resumen:** verificación real completa y correcciones finales:
  - Entrenamiento real de 3 épocas (2 clips + mute, batch 4, CPU): 3/3 épocas, checkpoints
    G/D + pesos e1/e2/e3/final, cancelación en época 2 en 4 192 ms sin huérfanos, reanudación
    desde checkpoint de época 1, modelo v2 40 kHz + índice válidos (`inspect_model`), 8/8 fases
    `done`, pérdidas reales; evidencia verificada desde SQLite/log/checkpoint (el monitor Node
    se interrumpió por reinicio del servidor tras entrar en época 3).
  - Corrección del retroceso de porcentaje al cancelar (`stage_progress_for` conserva último
    progreso; fases canceladas conservan avance) + test unitario `progress_keeps_value_on_error_or_cancel_and_caps_running`.
  - Re-verificación real: 49,5 % → 49,5 % al cancelar; se detectó que el worker tardaba ~11 s
    en terminar; se añadió cierre proactivo del árbol (`kill_tree(worker_pid)` 400 ms después
    del evento `stage cancelled`). Prueba rápida con binario final: `cancelled` en 228 ms y
    0 procesos Python a los 1 229 ms.
  - Persistencia admin/activación tras reinicio y bloqueo 5 intentos: OK (`admin-persist-results.json`).
  - E2E final sobre binario definitivo: 20/20, 0 errores de consola.
  - Portable extraído: 5/5 (`portable-results.json`).
  - Inicialización real del administrador en el equipo del propietario mediante formulario
    (entrada local segura), activación 365 días; archivos `admin.dat`/`activation.dat`/`anchor.dat`
    en `%LOCALAPPDATA%\Par2RVC\security`; comprobado que no contienen usuario ni contraseña en
    claro; datos reales del usuario (Pardo) intactos.
  - Rust 12/12; frontend 6/6; Python 7/7; build release final OK.
- **Archivos afectados:** `src-tauri/src/security.rs`, `src-tauri/src/training.rs`,
  `src/components/AdminPanel.tsx`, `CONTEXT.md`, `TEST_REPORT.md`, `PROJECT_STATUS.md`,
  `CHANGELOG.md`, `docs/PRUEBAS.md`, `docs/capturas/*` (capturas E2E final),
  `.gitignore` (target de `tools/uploader`), `release/RELEASE_NOTES.md` (no versionado).
- **Problemas solucionados:** retroceso de progreso al cancelar, cierre lento del worker tras
  cancelar (proactivo), protección ante `admin.dat` dañado, deadlock de stdin en Windows.
- **Problemas pendientes:** publicación y verificación del release `v1.0.0-beta.2`.
- **Pruebas realizadas:** ver TEST_REPORT §§2–7; todas OK en el binario final.

### 2026-12-28 — Publicación y verificación del release `v1.0.0-beta.2`

- **Resumen:** merge `--no-ff` de `fix/auditoria-beta2` a `main` (`a00ac84`) y push; tag anotado
  `v1.0.0-beta.2`; `scripts/publish_release.ps1 -Version 1.0.0-beta.2 -NotesFile release/RELEASE_NOTES.md -Prerelease`
  creó el release id `501324575` (prerelease, draft=false, publicado 2026-12-28T18:53:57Z) y subió
  `Par2-RVC-Portable-1.0.0-beta.2.zip` (1 277 789 927 bytes, id `960282129`, digest
  `sha256:78b147ed79c050eade5eb6be7b2d806d6f4a3a2a76694fb4d3ac519dcb81f1ff`) y `SHA256SUMS.txt`
  (102 bytes, id `960375285`).
- **Archivos afectados:** `TEST_REPORT.md`, `PROJECT_STATUS.md`, `CONTEXT.md`; artefactos locales
  `release/Par2-RVC-Portable-1.0.0-beta.2.zip` y `release/SHA256SUMS.txt` (gitignored).
- **Verificación posterior:** API GitHub confirma prerelease=true, draft=false, assets en estado
  `uploaded`, tamaños y digest coincidentes con `SHA256SUMS.txt`; release `v1.0.0` y su digest
  originales intactos; ZIP contiene el `.exe` final idéntico, `LEEME.txt` con activación,
  `PROJECT_STATUS.md` actualizado y sin `GITHUB_SYNC.md`; prueba portable 5/5 sobre el binario
  final; escaneo sin secretos.
- **Problemas pendientes:** ninguno de la misión; siguen **NO VERIFICADOS** CUDA, DirectML físico
  y VB-CABLE por falta de hardware.
- **Pruebas realizadas:** verificación API del release, comprobación de contenido del ZIP y
  portable-check final 5/5.
- **Nota de seguridad (revisión final):** se detectó que un ejemplo de búsqueda en una versión
  previa de `TEST_REPORT.md` contenía fragmentos literales de la contraseña inicial del
  administrador. Se eliminó el ejemplo del informe (commit de limpieza posterior al release) y se
  rotó la contraseña del administrador local real mediante `admin_change_password`
  (contraseña antigua rechazada, nueva aceptada, activación de 365 días intacta). La nueva
  contraseña no se guarda en el repositorio, documentación, logs ni artefactos. El ZIP publicado
  no incluye `TEST_REPORT.md`; aun así, la credencial expuesta en el historial de Git quedó
  invalidada por la rotación.

## R. Rama `fix/tts-realtime-audio-optimization` (2026-12-28, sin integrar ni publicar)

Detalle completo, diagnóstico, arquitectura y evidencias en **`docs/TTS_TIEMPO_REAL.md`**.
`main` permanece intacta en `9d47227`; no se ha integrado ni publicado nada.

- **Estado inicial:** `main` limpia en `9d47227` (beta.2); rama nueva creada desde ahí.
- **TTS — causa raíz:** el id `par2rvc.tts.currentId.v2` persistido en `localStorage` podía
  apuntar a un borrador inexistente (error «no existe»); la normalización motor/voz/idioma se
  ejecutaba una sola vez; la caché SAPI no se invalidaba; el backend no validaba motor/voz.
- **TTS — solución:** `tts::catalog(refresh)` con estados/motivos por motor; validación
  `validate_engine_and_voice` antes de generar (sin cambio silencioso); recuperación de id
  huérfano creando borrador nuevo; `reconcileTtsSelection` + aviso visible y sincronización de
  `currentId`; `recover_interrupted_jobs` marca `generating` como `error`; botón «Actualizar
  voces» invalida caché SAPI. Motores: SAPI y Piper.
- **Tiempo real — causa raíz:** el relay escribía TCP sincrónicamente y el worker síncrono no
  leía el siguiente bloque mientras infería (contrapresión → `overruns` y audio obsoleto); sin
  secuencias; ring de salida de 2 s con descarte por muestra; latencia estimada; sin VAD; sin
  reconfiguración en caliente; en CPU i5-6200U la inferencia tarda 2,5–3,9× el bloque.
- **Tiempo real — solución:** protocolo retrocompatible 2/3 + nuevo 4/5 con `seq u64`;
  `FlowControl` con máximo 1 bloque en vuelo + slot último-gana (descarta obsoletos
  contabilizados); hilo escritor único con condvar; salida aceptada solo si coincide con la
  secuencia en vuelo y es creciente (duplicados rechazados); ring de salida de 6 s con descarte
  por bloque completo y margen de 4000 ms; underruns como episodios; latencia medida real
  (bloque + edad + cola); VAD por energía (−55 dBFS) que omite inferencia y drena la cola;
  SOLA + vocoder de fase con fallback temporal; precalentamiento forzado; `realloc` en
  caliente preservando contexto; estadísticas agregadas con percentiles y desglose; feedback
  de cortes al worker.
- **Automático/Manual:** `autoConfig` (por defecto activo) elige bloque/contexto inicial por
  dispositivo (CPU 1200/500, CUDA 250/750, DirectML 400/500), sube con >85 % sostenido (4
  muestras, 6 s), baja solo con <40 % tras 8 muestras/12 s y sin volver a un tamaño fallido;
  al máximo marca `hardware_insufficient`/`stable=false` con motivo. En Manual el worker no
  modifica nada y Rust valida rangos; ambos modos y los valores manuales se persisten en
  `RealtimeSettings` (compatible con JSON antiguo).
- **Pitch/F0:** AstraF0 es el único algoritmo F0 del runtime (RMVPE/FCPE no están incluidos y
  no se simulan). `pitchAuto` (desactivado por defecto) acumula F0 mediana de entrada (≥1 s
  sonoro, ≥3 bloques), recomienda `round(12·log2(155/f0))` limitado a ±12 st y bloquea la
  recomendación una vez por sesión; el semitono manual −24…+24 se conserva siempre.
- **Applio:** conceptos adaptados (MIT, © 2026 AI Hispano): `phase_vocoder`, drenaje de cola,
  bloque automático y umbral 155 Hz; aviso completo en `engines/worker/THIRD_PARTY_NOTICES.md`.
- **Dependencias:** ninguna añadida, eliminada ni actualizada.
- **Pruebas reales (2026-12-28):** Rust serial 19/19; frontend 21/21; build OK; Python 21/21;
  integración legacy OK; integración protocolo 4/5 OK (auto 1200→1600 ms, duplicado ignorado,
  silencio 0,0 s, pitch bloqueado, exit 0); E2E TTS/UI 11/11; E2E sesiones reales tiempo real
  automático y manual OK (0 duplicados, 8–9 descartes de entrada obsoleta, latencia medida,
  grabación WAV verificada, sin huérfanos, almacén real intacto); E2E compatibilidad
  importación/conversión WAV→MP3 OK (58 s CPU). Evaluación auditiva humana, GPU y VB-CABLE:
  **NO VERIFICADO**.
- **Incidente de aislamiento en pruebas:** el primer intento E2E usó `bootstrap.json` con
  `storageRoot` en vez de `storage_root` y la app usó el almacén real. Se restauró el estado
  exacto previo desde la copia de seguridad creada al arrancar (base de datos, ajustes y
  archivos; solo los datos originales) y se repitieron las E2E con `{"storage_root":"..."}`
  sin BOM verificando `storageRoot` temporal dentro de la app; el almacén real quedó intacto.
  Para futuras E2E: usar siempre la clave `storage_root` (snake_case).
- **Commits:** `04b7717` TTS, `92c3ea9` worker/config, `8d891cd` Rust tiempo real,
  `2981e2b` UI tiempo real, `947526d` pruebas, más commit de documentación.
- **Integración y release:** rama integrada en `main` con merge `5ca9a7c`; versión `1.0.0-beta.3`
  en commit `2f5e009`; avisos de terceros incluidos en portable en commit `8474fcd` (etiquetado
  `v1.0.0-beta.3`). Release `v1.0.0-beta.3` id `501659233` publicado como prerelease
  (`published_at` 2026-12-29T00:21:49Z) con ZIP `Par2-RVC-Portable-1.0.0-beta.3.zip`
  (1 277 917 762 bytes, id `961736180`, digest SHA-256
  `dd40860663015b84c8173f85db171ef933fed223bf1dd16b497ac4bc3acac11e`) y `SHA256SUMS.txt`
  (102 bytes, id `961768971`), ambos en estado `uploaded`; descarga HTTP verificada. Portable
  extraído/copiado probado **5/5** (activación temporal, interfaz embebida, motor dentro del
  portable, TTS Piper y conversión RVC real); almacén real intacto tras las pruebas. `v1.0.0`,
  `v1.0.0-beta.1` y `v1.0.0-beta.2` (ids `500337489` y `501324575`) siguen intactos.
- **Pendiente / continuación:** escucha humana de `test-output/realtime-session-recording.wav`;
  sesión larga y `ui-smoke` completo en equipo con GPU.

## T. Rama `feat/audio-engines-and-optimization` — versión `1.1.0-beta.1` (2026-12-30)

Detalle completo en **`docs/MOTORES_AUDIO.md`**; resultados en `TEST_REPORT.md` §10.

- **Estado inicial:** `main` limpia en `474ca87` (beta.3, release `501659233`), rama nueva creada
  desde ahí. No se tocaron versiones publicadas.
- **Investigación y selección:**
  - Tiempo real: se mantiene el motor **RVC-Project WebUI + AstraF0** ya integrado y distribuido
    en el runtime privado (MIT, commit `918fd76`). Applio (MIT) sigue como referencia atribuida;
    w-okada/voice-changer se descartó (`NOASSERTION`, dependencias pesadas). No hay un segundo
    motor de tiempo real para evitar conflictos de audio/GPU y peso.
  - Separación: **Demucs 4.1.0 (MIT, Meta/Facebook Research)** frente a UVR/BS-RoFormer. Solo
    4 paquetes pequeños, comparte PyTorch CPU y modelos oficiales `htdemucs` (84,1 MB, 4 fuentes) y
    `htdemucs_6s` (55,0 MB, 6 fuentes con guitarra/piano).
  - Ruido: **RNNoise (BSD-3)** vía filtro `arnndn` del ffmpeg 4.3.2 ya incluido + modelo `bd.rnnn`
    (299 693 B, rnnoise-models, sin copyright). DeepFilterNet (dual MIT/Apache) se descartó porque
    `deepfilternet` exige `deepfilterlib==0.5.6` sin rueda Windows cp312 y su CLI requiere un
    modelo `.tar.gz` no publicado en el release.
- **Modelos y distribución:** `engines/audio_models/{demucs,rnnoise,LICENSES}` + `manifest.json`
  + README; pesos `*.th`/`*.rnnn` ignorados por Git y descargados con SHA-256 por
  `scripts/download_audio_models.ps1` (llamado desde `scripts/setup_engine.ps1`).
  `scripts/build_portable.ps1` valida y copia `engines/audio_models` al paquete portable: todo
  funciona sin conexión y sin instalar Python.
- **Arquitectura:** Rust `audio_tools.rs` + `commands/audio_tools.rs` (`get_audio_tools_info`,
  `separate_audio`, `denoise_audio`, `cancel_audio_tool`), `AudioToolsManager` en `AppState`,
  `audio_tools_worker.py` (Demucs `Separator` con callback de bloques para progreso real; RNNoise
  por ffmpeg con `-progress pipe:1`, grafo por canal a 48 kHz, retardo de 479 muestras compensado,
  mezcla seco/húmedo por intensidad y recorte a duración exacta). Eventos `audio://progress`,
  proceso registrado en `process.rs`, cancelación y `shutdown` al salir, temporales en
  `storage/tmp/audio-<uuid>` borrados siempre. Registro en Grabaciones (`source=separation|denoise`).
  Recurso compartido: una tarea pesada a la vez; `audio_tools::ensure_resources_free` rechaza si
  hay entrenamiento/tiempo real/conversión y esas tareas rechazan si hay una tarea de audio activa.
- **UI:** nuevas secciones **Separación de pistas** (`SeparationPage.tsx`) y **Reducción de ruido**
  (`DenoisePage.tsx`) bajo grupo «Audio», con selector de archivo/modelo/modos soportados/calidad/
  formato/carpeta, progreso real, cancelación, reproductores de resultados/comparación y apertura
  de carpeta. Cargadas con `React.lazy`/`Suspense`; Grabaciones añade filtros y etiquetas de origen.
- **Dependencias:** Python `demucs==4.1.0`, `sphn==0.2.2`, `julius==0.2.8`, `lameenc==1.9.0`
  (MIT); retirada `opencv-python-headless` (no importada en `engines/rvc` ni `engines/worker`).
  Sin dependencias nuevas en Cargo ni npm. Licencias en `engines/audio_models/LICENSES/`.
- **Optimización de peso/rendimiento:** runtime 2 542,6 → 2 434,9 MB (−107,7 MB); empaquetado
  excluye además `pip`/`wheel` (10,1 MB) y `tests` de terceros (48,7 MB); bundle JS inicial
  519,76 → 491,81 KB (−28 KB); ZIP portable añade 139,4 MB de modelos pero queda ≈ al de beta.3
  (ver `TEST_REPORT.md` §10.5 para cifra final); ejecutable 15,47 → 15,81 MB. Recursos medidos:
  separación 4 s/2 pistas Rápida = 27,9 s pared, 43,6 s CPU, pico WS 1 014 MB; RNNoise 10 s =
  1,13 s pared, 0,36 s CPU, pico WS 33 MB.
- **Pruebas reales:** Rust 23/23 serial; frontend 25/25; Python 27/27; `audio_tools_real.py` 6/6
  escenarios OK (separación MP3→WAV 2 pistas 31,7 s; 6s mono 16k→FLAC 6 pistas 31,1 s; 4 pistas
  WAV→MP3 30,5 s; RNNoise 48k estéreo SNR 0,94→6,90 dB en 1,63 s; MP3 intensidad 40 % en 1,72 s;
  intensidad 0 % FLAC correlación 1,0); E2E app release `audio-tools-fix.mjs` OK (separación UI 57 s,
  ruido UI 2 s, frecuencia/canales/duración exactos, 0 errores de consola, almacén real intacto).
  Portable verificado en aislamiento: `portable-check.mjs` **5/5** y E2E de audio sobre el portable OK
  (separación 51 s, ruido 3 s, duración exacta); ZIP 1 348 473 365 bytes, SHA-256
  `3ada10549cc4ab7a82dd212acb04cac58f6e4f25d52f4d3fd15b711105f388c6`; instalación extraída 2 244 043 414 B
  (−24 978 636 B frente a beta.3, −1,1 %) y ZIP +70 555 603 B (+5,52 %) por pesos poco comprimibles.
  **Publicada y verificada:** release `v1.1.0-beta.1` id `504683812` (prerelease, publicado
  2026-12-31T00:03:39Z), tag `v1.1.0-beta.1` → merge `b04101d`; 7 recursos `uploaded` verificados
  por API con digest coincidente: 5 partes del ZIP `.001`–`.005` (269 694 673 B cada una, ids
  `975354208`, `975408614`, `975463199`, `975524634`, `975579666`), `SHA256SUMS.txt` (719 B, id
  `975328512`) y `Unir_Y_Extraer_Par2RVC.ps1` (1 482 B, id `975328607`). El script de unión se probó
  y reconstruyó el ZIP con SHA-256 `3ada…8c6` exacto. Se distribuyó en 5 partes porque la red de
  subida estaba limitada (~0,33 MB/s) y GitHub cortaba conexiones a los ~30 min; el cuerpo del
  release explica cómo unirlas. `v1.0.0` y beta.1–beta.3 siguen intactos.
- **Pendientes / NO VERIFICADO:** escucha auditiva humana; GPU CUDA/DirectML física; VB-CABLE;
  audios muy largos (>30 min) no probados; Demucs se ejecuta en CPU.
- **Continuación:** tras publicar `v1.1.0-beta.1`, no tocar versiones anteriores; para añadir
  modelos, actualizar `engines/audio_models/manifest.json`, el script de descarga y
  `audio_tools.rs`/`audio_tools_worker.py` manteniendo los SHA-256; si se dispone de GPU, evaluar
  CUDA para Demucs sin romper el modo CPU.
