# Informe de pruebas — Par2 RVC 1.1.0-beta.1

**Fecha:** 2026-12-30 (UTC).  
**Entorno:** Windows 10 Pro 19045 x64 · Intel Core i5-6200U (2 núcleos / 4 hilos) · 7,9 GB RAM · Intel HD Graphics 520 · **sin GPU NVIDIA/CUDA** · **sin VB-CABLE**.  
**Ramas:** `fix/auditoria-beta2` (beta.2, histórico §§1–8), `fix/tts-realtime-audio-optimization` (beta.3, §9) y `feat/audio-engines-and-optimization` (1.1.0-beta.1, §10). **Desarrollado por:** andrespar2.

> Solo se marca como verificado lo ejecutado realmente en este entorno. Lo que depende de hardware ausente se indica como **NO VERIFICADO**. Las credenciales reales del administrador no aparecen en este informe ni en ningún archivo del repositorio.

## 1. Resumen de resultados

| Prueba | Fecha (UTC) | Resultado | Evidencia |
|---|---|---|---|
| `cargo check --release --lib --features custom-protocol` | 2026-12-28 | **OK** (0 errores; avisos de código no usado) | salida de cargo |
| `cargo test --release --lib --features custom-protocol` | 2026-12-28 | **12/12** | salida de cargo (ver §2) |
| `npm test` (frontend) | 2026-12-28 | **6/6** | `node --test` |
| `python -m unittest discover -s engines\worker\tests -v` | 2026-12-28 | **7/7** | salida unittest |
| `npm run build` (tsc + Vite) | 2026-12-28 | **OK** | `dist/` |
| Build release con frontend embebido | 2026-12-28 | **OK** | `src-tauri\target\release\par2-rvc.exe` |
| E2E UI real (`tests/e2e/ui-smoke.mjs`) | 2026-12-28 | **20/20** (0 fallidos, 0 errores de consola) | `test-output/e2e-results.json` |
| Entrenamiento real con progreso, cancelación y reanudación | 2026-12-28 | **OK** (evidencia verificada; ver §5) | `test-output/train-progress-results.json`, `test-output/train-progress.log` |
| Re-verificación real de progreso y limpieza al cancelar | 2026-12-28 | **OK** (progreso 49,5 % conservado; limpieza final 1,2 s) | `test-output/cancel-progress-retest.json`, `test-output/cancel-debug-results.json`, `test-output/cancel-fast-results.json` |
| Persistencia admin/activación tras reinicio + bloqueo por intentos | 2026-12-28 | **OK** | `test-output/admin-persist-results.json` |
| Paquete portable extraído (`portable-check.mjs`) | 2026-12-28 | **5/5** | `test-output/portable-results.json` |
| Release GitHub `v1.0.0-beta.2` (prerelease) | 2026-12-28 | **Publicado y verificado vía API** | release id `501324575`; ZIP y `SHA256SUMS.txt` en estado `uploaded` con digest coincidente |
| CUDA / DirectML físico / VB-CABLE | — | **NO VERIFICADO** | hardware ausente |

## 2. Pruebas unitarias Rust (12/12)

Comando:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo test --release --lib --features custom-protocol --manifest-path src-tauri\Cargo.toml
```

Resultado final: `12 passed; 0 failed` (5,94 s):

- `process::tests::run_command_captures_output_and_registers_process` — captura stdout, registra proceso, estado `finished`, código 0.
- `process::tests::timeout_kills_process_and_marks_error` — PowerShell `Start-Sleep 30` con timeout 700 ms: se mata, `timed_out=true`, estado `error`, retorno rápido.
- `security::tests::admin_setup_login_and_lockout` — alta, rechazo de segunda alta, sesión, bloqueo tras 5 fallos, archivo sin texto claro, **archivo `admin.dat` dañado no permite re-inicializar**.
- `security::tests::activation_lifecycle_expiry_and_reactivation` — `unactivated` → activo → vence con duración fraccionaria real (~1,9 s) → renovación → desactivación → cambio de contraseña.
- `security::tests::activation_detects_corruption_and_revision_rollback` — corrupción de `activation.dat` → `corrupt`; reparación con admin; ancla manipulada con revisión mayor → `corrupt`; reparación con nueva revisión.
- `security::tests::validation_rules` — usuario, contraseña y días válidos/ inválidos.
- `db::tests::migrations_create_latest_schema_and_persist_settings` — esquema v5 con `phases_json`, persistencia y reapertura.
- `storage::tests::*` (4) — escritura atómica + SHA-256, limpieza de rutas Windows, nombres seguros, slugify.
- `training::tests::progress_keeps_value_on_error_or_cancel_and_caps_running` — el progreso no retrocede en `error`/`cancelled`, nunca llega a 100 % en ejecución, las fases empiezan pendientes y terminan completadas.

## 3. Frontend y workers Python

- `npm test`: 6/6 (formatos, bytes, RMS, rutas/texto, etiquetas y tonos; incluye `stageLabel("export")` y `categoryLabel("admin")`).
- `python -m unittest discover -s engines\worker\tests -v`: 7/7 (protocolo `PAR2_EVENT`, compilación de workers, sonda, directorios de entrenamiento, etc.).
- `npm run build`: OK (TypeScript sin errores y Vite genera `dist/`).

## 4. E2E de interfaz real (20/20)

Ejecución real sobre `par2-rvc.exe` (WebView2 + CDP 9222) con **almacén temporal** (`bootstrap.json` sin BOM) y **seguridad temporal vacía** (`PAR2RVC_SECURITY_DIR`), credenciales de administrador aleatorias efímeras generadas por la prueba (no escritas en disco ni en resultados). Evidencia: `test-output/e2e-results.json`, capturas en `docs/capturas/`.

Pasos superados (0 fallidos, 0 opcionales fallidos, 0 errores de consola):

1. `activacion: pantalla de producto no activado y backend bloqueado` — gate visible; `save_settings` rechazado por backend sin activación.
2. `admin UI: atajo Ctrl+Alt+Shift+A, alta local, activacion y cambio de contrasena` — panel abierto con el atajo; inicialización local desde la UI; activación de 15 días; cambio de contraseña; cierre de sesión; contraseña antigua rechazada; nueva aceptada; procesos visibles.
3. `inicio: interfaz cargada en espanol y sin GitHub en la navegacion` — sin GitHub/sincronización; crédito visible.
4. `inicio: sonda del motor completa`.
5. `backend: importar modelo RVC real en la biblioteca` (o reutilización idempotente).
6. `backend: importar dataset desde audios TTS reales` (o reutilización).
7. `biblioteca: personaje importado visible`.
8. `entrenamiento: dataset listado y formulario funcional`.
9. `tiempo real: pagina y dispositivos`.
10. `conversion: pagina lista`.
11. `historial y grabaciones: capturas`.
12. `configuracion: sonda y almacenamiento visibles`.
13. `ajustes: forzar motor CPU para las pruebas de inferencia`.
14. `TTS+RVC: generar voz con Piper y convertirla con el modelo demo` — 62,8 s; archivos base y convertido comprobados.
15. `conversion offline: archivo WAV -> MP3 con modelo RVC real` (reutilización idempotente de una conversión previa válida).
16. `grabaciones: conversion visible en la lista`.
17. `tiempo real: iniciar sesion, monitorizar y detener` — 57,4 s; sesión real con grabación y resumen; sin huérfanos.
18. `activacion: vencimiento, bloqueo de gate, desactivacion, renovacion y datos intactos` — 21,0 s: duración fraccionaria mínima (~1,7 s) → `expired`; gate «La activación ha vencido»; `tts_generate` rechazado; personajes conservados; `inactive` → gate «Activación desactivada»; renovación 30 días → vuelve el shell y se cierra sesión.
19. `historial final con actividad registrada`.
20. `inicio final con contadores actualizados`.

**Incidencia durante la puesta a punto (no es fallo de la app):** la primera ejecución E2E arrancó contra el almacén real porque el `bootstrap.json` temporal se escribió con BOM UTF-8 y `serde_json` lo rechazó; la prueba añadió un personaje/modelo de prueba al almacén real. Se detuvo la app, se eliminó **solo** ese personaje/modelo y sus entradas de actividad/backup creados por la prueba (el dataset y el personaje «Pardo» del usuario quedaron intactos) y se relanzó con bootstrap sin BOM. Tras corregir además una espera del test (`.hero-title` cuando tras renovar la app vuelve a la última página visitada), el E2E completo pasó 20/20.

## 5. Entrenamiento real (progreso, checkpoint, cancelación y reanudación)

**Diseño:** dataset «Progreso Beta2» con 2 clips de 3,4 s (6,80 s) + muestras de silencio oficiales del motor; 3 épocas, batch 4, 40 kHz, CPU, checkpoint cada época, `segmentSeconds=3.0`; 2 batches por época. Job `a4337921-b30c-45df-82bf-4da8fc3cf6ee`, experimento `prueba_progreso_beta2_a4337921`. Evidencia: `test-output/train-progress.log`, `test-output/train-progress-results.json`, SQLite del almacén temporal, `worker.log`, checkpoints y `inspect_model.py`.

**Cronología real (UTC):**

| Hora | Hecho verificado |
|---|---|
| 16:49:48 | Inicio del trabajo (estado `running`, etapa `starting`, 0 %). |
| 16:49:53–16:50:40 | Fases reales: preprocess (2,5 %), pitch (7,8 %), hubert (20,5 → 29,5 → 34 %). |
| 16:50:41 | Entra en `train` (36 %). |
| 16:51:06 | Motor: «Iniciando época 1 de 3 (2 batches)». |
| 16:55:50 | Batch 1/2 de época 1: 45 % (ETA 1801,8 s calculado con avance real). |
| 16:59:45 | Batch 2/2 de época 1: 54 % de progreso general; `worker.log`: «Epoca 1 de 3 completada en 520.53 s». |
| 17:00:28 | Checkpoint de época 1 (`G_2333333.pth`/`D_2333333.pth`, paso 2); progreso 54 %. |
| 17:00:41 | Se solicita **cancelar** al iniciar la época 2. |
| 17:00:47 | Estado **cancelled** en **4 192 ms**; sin procesos Python de entrenamiento (`[]`); checkpoints G/D en disco. |
| 17:00:57 | **Reanudar** desde el checkpoint. |
| 17:02:20 | `worker.log`: «Reanudando desde el ultimo checkpoint (epoca 1)»; inicia época 2. |
| 17:03:51 / 17:06:01 | Avance real por batches: 63 % → 72 %; época 2 completada en 220,86 s. |
| 17:07:08–17:10:45 | Época 3 en curso (81 %); completa en 225,04 s. |
| 17:11:15 | «Entrenamiento RVC completado: 3/3 epocas». |
| 17:12:29 | Índice FAISS construido (`added_IVF9_Flat_nprobe_1_..._v2.index`). |
| 17:13:24 | Trabajo **completed**, progreso **1,0**, época 3/3, modelo `b9a03ca9-…` creado y activo en Biblioteca. |

**Comprobaciones automáticas (`train-progress-results.json`, todas `true`):** trabajo completado con progreso 1,0; 3/3 épocas; 8 fases `done` al 100 % (preprocess, pitch, hubert, prepare, train, export, index, verify); pérdidas reales finales `{loss_gen: 4.0618, loss_disc: 4.6783, loss_fm: 5.7562, loss_mel: 17.7945, loss_kl: 3.6815}`; modelo e índice existen y `inspect_model.py` devuelve `ok=true`, `valid=true`, `version=v2`, `sample_rate=40000`, `f0=1`, `info="3epoch"`, `speaker_count=109`; modelo en la biblioteca; checkpoints `G_2333333.pth`/`D_2333333.pth` y pesos `e1/e2/e3` + final en disco; log con épocas 1/2/3, checkpoint, reanudación y final; progreso máximo registrado mientras estaba activo **81 % < 100 %**; cancelación observada y sin procesos Python huérfanos.

**Incidencia de la prueba (no del producto):** el script monitor Node que escribía el JSON fue interrumpido por un reinicio del servidor cuando el entrenamiento ya estaba en la época 3; el proceso de la app y el entrenamiento continuaron y terminaron correctamente. El JSON de resultados se reconstruyó y verificó después desde SQLite, `worker.log`, checkpoints y `inspect_model.py` (campo `reconstructedAfterHarnessRestart: true`).

**Hallazgo y corrección posterior:** en esa ejecución, al cancelar, el porcentaje pasó de 54 % a 36 % porque el evento `stage cancelled` reescribía el progreso con la base de la etapa. Se corrigió en `training.rs` (`stage_progress_for` devuelve `None` en `error`/`cancelled` y conserva el último progreso real) y las fases canceladas conservan su progreso; cubierto por la unitaria `progress_keeps_value_on_error_or_cancel_and_caps_running` (12/12) y re-verificado en real con el binario final (ver §5.1).

### 5.1 Re-verificación real del progreso y la limpieza al cancelar (binario final)

1. **Progreso conservado:** con el binario que ya incluía la corrección de `stage_progress_for`, se lanzó un entrenamiento real de 2 épocas (2 clips de 3,4 s, batch 4) y se canceló tras completar el primer batch. Resultado (`test-output/cancel-debug-results.json`): progreso antes de cancelar **49,5 %**, estado `cancelled`, progreso después **49,5 %** (no retrocede a 36 %). El árbol de entrenamiento (`train.train` + 4 workers del DataLoader) se terminó correctamente.
2. **Hallazgo de limpieza:** el proceso `training_worker.py` permanecía vivo ~11 s después de emitir «cancelado» (hasta que el respaldo de Rust lo mataba). Se añadió en `training.rs` un cierre proactivo: 400 ms después del evento `stage cancelled`, si el worker sigue activo para ese trabajo, se llama a `process::kill_tree(worker_pid)`.
3. **Re-verificación con el binario definitivo:** cancelación durante la etapa de preprocesado (`test-output/cancel-fast-results.json`): estado `cancelled` en **228 ms**; 3 procesos Python existían antes de cancelar (sonda/worker/hijo) y **0 procesos Python** quedaban a los **1 229 ms** (`cleanAfterMs=1229`, `ok=true`).
4. **E2E final:** el E2E completo se repitió sobre este binario definitivo: **20/20 correctos, 0 fallidos, 0 errores de consola**.

**Nota adicional (primer intento, 16:36 UTC):** el primer lanzamiento de entrenamiento desde la app quedó en «Iniciando motor» por el deadlock de `sys.stdin`/PyTorch descrito en §9. Se canceló con `training_control` (el respaldo de Rust terminó el árbol; sin Python restante) y, tras corregir el worker con `PeekNamedPipe`, se ejecutó el ciclo completo anterior.

## 6. Persistencia del administrador/activación y bloqueo por intentos

Script real `test-output/admin-persist-test.mjs` con app final, almacén temporal y seguridad temporal nueva (`PAR2RVC_SECURITY_DIR`), credenciales aleatorias efímeras nunca escritas a disco. Evidencia: `test-output/admin-persist-results.json`.

| Paso | Resultado real |
|---|---|
| 1ª ejecución: `admin_setup` + `admin_activate(15)` | **OK**; estado `active`, 15 días, vence `2027-01-12T17:18:24.842Z`. |
| Un intento con contraseña incorrecta + login correcto | **OK**; el fallo se rechaza, el contador se reinicia con el login correcto y no bloquea. |
| Comando protegido (`save_settings`) con activación | **OK**. |
| Cierre/reinicio de la aplicación y misma carpeta de seguridad | **OK**; al reabrir aparece el shell (no el gate), estado `active`, 15 días, `remainingText` «14 d 23 h», `adminInitialized=true`. |
| Persistencia del administrador: `admin_login` con las mismas credenciales + `admin_validate` | **OK**; sesión válida y `save_settings` protegido vuelve a funcionar. |
| 5 intentos fallidos consecutivos | El 6.º intento incluso con contraseña correcta es rechazado con «Demasiados intentos fallidos. Acceso bloqueado durante 299 s.» (**OK**). |

**Inicialización real del equipo del propietario:** se lanzó el binario final con el almacén real y la seguridad real (`%LOCALAPPDATA%\Par2RVC\security`) y se inicializó el administrador mediante el formulario de la aplicación (variables de entorno temporales solo en memoria, sin escribir la contraseña en archivos ni logs). Resultado: estado `active`, 365 días, vence `2027-12-28T17:54:16.111Z`, `adminInitialized=true`; se crearon `admin.dat` (486 B), `activation.dat` (406 B) y `anchor.dat` (358 B) solo dentro de esa carpeta cifrada. Comprobación binaria: ninguno contiene el usuario ni la contraseña en texto plano. El cierre ordenado mediante `WM_CLOSE` terminó la app sin dejar procesos; el almacén real conserva únicamente los datos previos del usuario (personaje/dataset «Pardo», 0 modelos) y la app no escribió ahí datos de prueba. Captura de la interfaz real: crédito «Desarrollado por: andrespar2» visible.

## 7. Paquete portable

- ZIP generado: `release\Par2-RVC-Portable-1.0.0-beta.2.zip`, 19 633 archivos, 1 218,6 MB; SHA-256 `141a236057720c2a8c1eff8eba3150c3fc684aee573802aeafeb5f95aa09b14e` (la versión final del ZIP tras actualizar documentación se recalcula en §8). El `SHA256SUMS.txt` contiene el hash del ZIP publicado.
- Extraído en `%LOCALAPPDATA%\Temp\opencode\par2-portable-test` y ejecutado `Par2-RVC.exe` con almacén temporal nuevo (`bootstrap.json` sin BOM) y `PAR2RVC_SECURITY_DIR` temporal vacía.
- `node tests\e2e\portable-check.mjs`: **5/5 correctos, 0 fallidos** (`test-output/portable-results.json`):
  1. Activación local del paquete portable en la seguridad temporal (2,7 s).
  2. La interfaz embebida carga y no muestra GitHub (6,7 s).
  3. El motor se descubre dentro de la carpeta portable (`engine_dir`/`python_executable` dentro de la carpeta; `engineReady=true`) (15,8 s).
  4. TTS Piper local genera audio desde el runtime portable (10,8 s).
  5. Importación de modelo RVC real + validación `inspect_model` + conversión real en CPU desde el paquete portable (173,2 s).
- Limpieza posterior: app portable cerrada, carpeta extraída y almacenes temporales eliminados.

## 8. Publicación GitHub (prerelease beta.2)

- **Tag:** `v1.0.0-beta.2` (anotado) → merge commit `a00ac84` en `main`; `fix/auditoria-beta2` empujada a origin.
- **Release:** `https://github.com/andrespar2/Par2-RVC/releases/tag/v1.0.0-beta.2`, id `501324575`, `draft=false`, `prerelease=true`, publicado `2026-12-28T18:53:57Z`, target `main`.
- **Recursos verificados vía API:**
  - `Par2-RVC-Portable-1.0.0-beta.2.zip`: 1 277 789 927 bytes, id `960282129`, estado `uploaded`, digest `sha256:78b147ed79c050eade5eb6be7b2d806d6f4a3a2a76694fb4d3ac519dcb81f1ff` — coincide con el archivo local y con `SHA256SUMS.txt`. Subida real con `tools/uploader` (Rust) en 1 155 s (1,06 MiB/s).
  - `SHA256SUMS.txt`: 102 bytes, id `960375285`, estado `uploaded`.
- **Descarga:** `scripts/publish_release.ps1` comprobó la URL de descarga del ZIP (respuesta HTTP 302 de GitHub hacia el recurso).
- **Contenido del ZIP comprobado:** `Par2-RVC.exe` idéntico byte a byte al binario final compilado; `LEEME.txt` incluye activación/administración; `PROJECT_STATUS.md` actualizado; sin `GITHUB_SYNC.md`; sin archivos de seguridad ni credenciales.
- **Versión anterior intacta:** release `v1.0.0` id `500337489` con 2 recursos; `Par2-RVC-Portable-1.0.0.zip` 1 278 597 380 bytes digest `sha256:c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099`; etiqueta `v1.0.0-beta.1` → `f0219da`.
- **Escaneo de secretos:** sin contraseña del administrador en el repositorio, commits, documentación, ZIP ni recursos del release; los archivos `admin.dat`/`activation.dat`/`anchor.dat` reales permanecen fuera del repo en `%LOCALAPPDATA%\Par2RVC\security`.
- **ZIP final recompilado** tras la última corrección de código y documentación; la prueba portable 5/5 se ejecutó sobre el mismo binario final y el contenido del paquete final se comprobó (hash del `.exe` dentro del ZIP = binario final).

## 9. Errores encontrados y corregidos durante la auditoría/pruebas

| Hallazgo | Causa | Corrección | Verificación |
|---|---|---|---|
| C-01 progreso congelado | Parser solo reconocía fin de época; RVC no logueaba avance en datasets pequeños | `PAR2_PROGRESS` en `train.py`, parser en worker, fases en Rust/UI | Entrenamiento real §5 |
| C-02 reanudación sin exportar | «Already trained» no ejecutaba `savee` | Respaldo `export_inference_from_checkpoint` + eventos | §5 |
| C-03 GitHub en la app | Funcionalidad fuera de alcance | Eliminados panel, cola, token, worker, dependencias y textos | E2E sin GitHub; `git grep` sin sync |
| C-04 sin admin/activación | No existía | `security.rs`, `commands/admin.rs`, panel y gate | Unitarias + E2E + §6 |
| I-01/I-02 procesos sin control/`taskkill` | Cada módulo lanzaba procesos; cancelación con `taskkill` | `process.rs` (sysinfo, timeouts, captura), Job Objects en worker | Unitarias procesos + §5 + ausencia de huérfanos |
| I-03/I-04 sin timeouts y voces SAPI sin caché | Llamadas bloqueantes y PowerShell por carga | Timeouts en todos los procesos; caché SAPI; PowerShell `-NonInteractive` | E2E TTS + revisión de código |
| I-05 sonda lenta | DirectML en sonda inicial | DirectML solo en refresco manual/modo GPU | E2E sonda rápida |
| Deadlock de PyTorch con stdin en tubería | Hilo lector de `sys.stdin` retenía el GIL en Windows y bloqueaba `import torch` | Sondeo no bloqueante con `PeekNamedPipe` | §5 (entrenamiento real desde la app) |
| Re-inicialización con `admin.dat` dañado | `setup_admin` solo comprobaba `Ok(Some)` | Se rechaza si el archivo existe pero está dañado | Unitaria seguridad |
| `admin.dat`/`activation.dat`/`anchor.dat` en repo | — | Viven en `%LOCALAPPDATA%\Par2RVC\security`; escaneo de secretos | §10 |

## 10. Escaneo de secretos

- Se revisaron árbol de trabajo, documentación, código, scripts, tests, `tools/` y artefactos del release para comprobar que la contraseña del administrador no está almacenada en archivos del proyecto. El patrón concreto de búsqueda no se documenta aquí por seguridad.
- **Incidencia detectada y corregida en la revisión final:** un ejemplo de búsqueda incluido en una versión anterior de este informe contenía fragmentos literales de la contraseña inicial. Se eliminó el ejemplo del informe y, como medida preventiva, se **rotó la contraseña del administrador local real** usando el cambio seguro de credenciales. La nueva contraseña no se guarda en ningún archivo, documento, log ni artefacto; el usuario administrador sigue siendo `andrespar2_admin`.
- El usuario administrador inicial solicitado es `andrespar2_admin`; su contraseña inicial se introdujo únicamente en la inicialización local del equipo mediante el formulario seguro. Los archivos de seguridad reales están fuera del repo (`%LOCALAPPDATA%\Par2RVC\security`), cifrados con DPAPI.

## 11. Limitaciones y pruebas NO VERIFICADAS

- **CUDA:** sin GPU NVIDIA en el entorno; no se ejecutó inferencia ni entrenamiento CUDA.
- **DirectML físico:** solo se mantiene como opción experimental; el fallo previo en Intel HD 520 no se ha revalidado como corrección.
- **VB-CABLE / micrófono virtual físico:** no instalado; la salida en tiempo real se probó contra un dispositivo real.
- **Protección offline:** no es inviolable frente a un atacante con control del ejecutable, del reloj o de la cuenta de Windows; se probaron corrupción, revisión y vencimiento.
- **Pruebas de entrenamiento:** la duración de las pruebas reales en CPU es alta; se usó un dataset mínimo para validar el flujo completo (ver §5).

## 12. Criterios de aceptación

- [x] **La versión anterior está conservada:** `v1.0.0` (tag anotado `88e4406` → `f0219da`) y su release `v1.0.0` con ISO/ZIP y SHA256SUMS no se modificaron; `v1.0.0-beta.1` → `f0219da` como referencia.
- [x] **Los módulos funcionales siguen funcionando:** E2E 20/20 (biblioteca, datasets, entrenamiento, conversión, TTS+RVC, tiempo real, grabaciones, historial, configuración) y portable 5/5.
- [x] **Procesos solo cuando corresponde:** sin worker de sincronización ni procesos residentes; al iniciar solo se lanza la sonda del motor (necesaria para el estado y con cierre propio), y los motores se inician bajo demanda.
- [x] **CMD/PowerShell innecesarios eliminados:** sin `cmd /c`; PowerShell solo SAPI con `-NonInteractive` y timeout; `taskkill` eliminado del código (solo se usó en scripts de prueba del harness para cerrar apps).
- [x] **Sin bucles ni procesos huérfanos:** bucles acotados/condiciones de salida; comprobado tras cancelar entrenamiento, detener tiempo real y cerrar la app (0 Python/par2-rvc restantes).
- [x] **Procesos se cierran correctamente:** cierre ordenado por `WM_CLOSE` sin procesos residuales; cancelación en 4,2 s; parada de tiempo real verificada.
- [x] **Sin duplicados innecesarios:** guardas de sonda en curso, entrenamiento único, sesión de tiempo real única y caché de voces SAPI.
- [x] **Entrenamiento inicia correctamente:** job real iniciado desde la app con el binario final.
- [x] **Progreso con información real:** eventos `PAR2_PROGRESS` por batch/época/checkpoint; ETA 1801,8 s / 1193,4 s calculado con avance real; sin temporizadores artificiales.
- [x] **Épocas coinciden con el motor:** log RVC/worker (época 1 completada 520,53 s, época 2 220,86 s, época 3 225,04 s) y 3/3 en SQLite.
- [x] **Checkpoints guardados:** `G_2333333.pth`, `D_2333333.pth` y pesos e1/e2/e3 + final; reanudación desde checkpoint de época 1.
- [x] **Modelos existentes compatibles:** modelo e índice de v1.0.0 importados y usados en conversión/TTS/tiempo real; base v4 migrada a v5.
- [~] **Rendimiento/recursos:** se eliminan dependencias y worker de sincronización y DirectML del arranque; no se realizó una medición formal comparativa de CPU/RAM (**métrica NO VERIFICADA**; sin empeoramiento observado en E2E/portable).
- [x] **Panel de administración funciona:** alta, login, cambio de contraseña, activación/renovación/desactivación, procesos y persistencia tras reinicio.
- [x] **Usuario administrador inicial `andrespar2_admin`:** inicializado localmente en el equipo del propietario mediante el formulario seguro.
- [x] **Contraseña inicial configurada mediante inicialización local segura:** introducida en el formulario (memoria), almacenada solo como hash Argon2id + DPAPI; sin texto plano en archivos.
- [x] **Credenciales fuera del código y de GitHub:** escaneo sin contraseña; archivos de seguridad fuera del repo; release sin secretos.
- [x] **Activación temporal offline:** estados, fechas, restante, activar/renovar/desactivar y ancla sin servidor.
- [x] **Vencimiento bloquea funciones protegidas:** E2E con vencimiento real, gate y backend rechazando `tts_generate`.
- [x] **Renovación funciona:** E2E (30 días tras vencimiento/desactivación) y 365 días reales.
- [x] **Datos del usuario se conservan al vencer:** personajes/datasets intactos comprobados en E2E y almacén real.
- [x] **Créditos «Desarrollado por: andrespar2»:** barra lateral, gate, Acerca de, README, docs y release notes.
- [x] **Nombres personales fuera de opciones predeterminadas:** sin `SyncConfig` con propietario personal; defaults neutrales; `Pardo` solo existe en los datos del usuario, no en código/configuración por defecto.
- [x] **Commits documentados en español:** 4 commits de código (workers, backend, frontend, tests), 1 de corrección final, commits de documentación y merge a `main`; todos con mensaje y cuerpo en español.
- [x] **Versión anterior etiquetada como beta de referencia:** `v1.0.0-beta.1` en `f0219da`.
- [x] **Nuevo release corregido:** `v1.0.0-beta.2` prerelease id `501324575` con ZIP y `SHA256SUMS.txt` verificados vía API (digest y tamaño coincidentes).
- [x] **Compilación portable funciona:** ZIP extraído y prueba portable 5/5.
- [x] **Pruebas reales ejecutadas:** unitarias Rust 12/12, frontend 6/6, Python 7/7, E2E 20/20, entrenamiento real, persistencia/lockout, cancelación re-verificada, portable 5/5.

## 9. Reparación TTS y tiempo real — rama `fix/tts-realtime-audio-optimization` (2026-12-28)

**Rama:** `fix/tts-realtime-audio-optimization` (desde `main` `9d47227`), sin integrar ni publicar.
**Entorno:** mismo equipo i5-6200U, 4 hilos, sin GPU NVIDIA ni VB-CABLE; micrófono y salida USB
Audio Device disponibles. Detalle técnico en [docs/TTS_TIEMPO_REAL.md](docs/TTS_TIEMPO_REAL.md).

### 9.1 Resultados

| Prueba | Resultado | Evidencia |
|---|---|---|
| `cargo test --lib -- --test-threads=1` | **19/19 OK** (12,65 s) | 5 pruebas nuevas de tiempo real + 2 de TTS + 12 previas |
| `cargo fmt -- --check` | **OK** | sin diferencias |
| `cargo build --release --features custom-protocol` | **OK** (8m 11s) | `src-tauri/target/release/par2-rvc.exe` |
| `npm test` | **21/21 OK** | 5 TTS + 8 tiempo real + 8 utilidades |
| `npm run build` | **OK** (14,09 s) | `dist/` |
| `python -m unittest discover -s engines\worker\tests -p test_*.py` | **21/21 OK** | 13 previas + 8 de política automática/pitch |
| `tests/integration/realtime_worker_smoke.py --device cpu --blocks 2` (protocolo legacy 2/3) | **OK** `PAR2_SMOKE_RESULT ok:true` | 2 bloques de 400 ms, 16000 muestras finitas, worker exit 0 |
| `tests/integration/realtime_worker_protocol.py` (protocolo 4/5 real) | **OK** | `test-output/realtime-proc.json`: auto 1200→1600 ms con `block_frame_16k` 25600, duplicado ignorado, silencio 0,0 s, pitch bloqueado 0 st (F0 153,25 Hz), RTF 3,12, exit 0 |
| Motores TTS directos | **OK** | SAPI es 3,208 s / 30,855 s; Piper es 2,426 s; Piper en 4,156 s → MP3 4,232 s |
| E2E `tests/e2e/tts-realtime-fix.mjs` (app release, temporal verificado) | **11/11 OK** | `test-output/tts-realtime-fix-results.json`: catálogo real con estados, SAPI corto/largo, Piper es/en/MP3, errores claros, id huérfano en autosave/generate, UI reconcilia selección inválida con aviso y sintetiza, persistencia tras recargar, controles auto/manual/VAD/pitch/AstraF0 |
| E2E `tests/e2e/realtime-session-fix.mjs` (app release, temporal verificado) | **OK** | `test-output/realtime-session-fix-results.json` y `test-output/realtime-session-recording.wav` |
| E2E `tests/e2e/compat-fix.mjs` (importar modelo/dataset + conversión real) | **OK** | `test-output/compat-fix-results.json`: 4 audios importados; WAV→MP3 9,09 s en 58 s CPU; registrado en Grabaciones |
| Portable extraído/copiado `portable-check.mjs` | **5/5 OK** | `test-output/portable-results.json`: activación temporal, interfaz embebida, motor dentro del portable, TTS Piper y conversión RVC real; almacén real intacto |
| Release GitHub `v1.0.0-beta.3` | **Publicado y verificado** | id `501659233`, prerelease, `draft=false`, publicado 2026-12-29T00:21:49Z; ZIP `1 277 917 762` bytes id `961736180` digest `sha256:dd40860663015b84c8173f85db171ef933fed223bf1dd16b497ac4bc3acac11e`; `SHA256SUMS.txt` id `961768971`; ambos `uploaded`; `v1.0.0` y `v1.0.0-beta.2` intactos |
| Escucha humana, GPU CUDA/DirectML física, VB-CABLE | **NO VERIFICADO** | hardware ausente / sin escucha subjetiva en este entorno |

### 9.2 Sesiones reales de tiempo real (E2E sobre el binario release)

- **Automático (CPU):** carga 20,3 s; bloque inicial 1200 ms, contexto 500 ms, crossfade 50 ms,
  F0 AstraF0, VAD y pitch automático activos. A los ~16 s: 4 bloques enviados, 3 entregados,
  **0 duplicados**, 8 descartes de entrada obsoleta, 0 descartes de reproducción, 0 overruns,
  3 episodios de underrun (CPU lenta), latencia medida 7176 ms (pico 7708 ms), inferencia media
  4363 ms (p50 4304, p95 4562), RTF 3,651, desglose HuBERT 742,9 / índice 6,6 / pitch 11,9 /
  prep 2,6 / modelo 3598,7 / resample 0,4 ms. Grabación WAV PCM16 48 kHz mono de 4,800 s
  (460 844 B) verificada con ffprobe; parada limpia; sin procesos huérfanos.
- **Manual:** bloque 600 ms, contexto 700 ms, crossfade 60 ms, pitch +3 st, `autoConfig=false`;
  0 cambios automáticos; 2 bloques entregados, **0 duplicados**, 9 descartes de entrada,
  latencia medida 4581 ms; parada limpia.
- **Almacén real:** verificado intacto tras las E2E (recuentos originales e `integrity_check ok`).

### 9.3 Comparativa antes/después (mismo modelo y CPU; ver docs/TTS_TIEMPO_REAL.md §5.1)

| Bloque/contexto | Antes (inferencia/wall) | Después (proceso medio) | RTF después |
|---|---|---|---|
| 400 / 1000 ms | 1449 / 1452 ms | 1562,7 ms | 3,91 |
| 600 / 500 ms | 1974 / 1980 ms | 1728,3 ms | 2,88 |
| 1200 / 500 ms | 3440 / 3442 ms | 3088,5 ms | 2,57 |
| 1200 / 1000 ms | 3401 / 3405 ms | 3121,1 ms | 2,60 |
| 1200 / 500 ms sin vocoder | — | 3042,9 ms | 2,54 |

Evidencias: `test-output/bench-realtime-t4.json` (antes) y `test-output/bench-after-t4.json`
(después). Conclusión honesta: en este CPU el RTF sigue siendo > 1 (2,5–3,9); no se alcanza
tiempo real. La mejora es de arquitectura (colas acotadas, descarte controlado de obsoletos,
cero duplicados, latencia medida y aviso de hardware insuficiente); el vocoder de fase añade
~15 ms/bloque medido. En GPU compatible el modo automático parte de 250 ms.

### 9.4 Incidencias y observaciones

- **Aislamiento de E2E:** el primer intento usó `bootstrap.json` con la clave `storageRoot` en
  lugar de `storage_root`; la app ignoró el bootstrap y escribió en el almacén real. Se detuvo
  la app, se restauró la base de datos y ajustes desde la copia de seguridad creada al arrancar
  (`par2rvc-20261228-181137.db`) y se eliminaron únicamente los archivos creados por las
  pruebas (modelo importado, 7 audios TTS, 1 grabación, logs de tiempo real y el backup del
  arranque de prueba). Verificado: `integrity_check ok`, personaje original único, 1 modelo,
  0 elementos TTS, 3 grabaciones originales, 4 copias previas. Las E2E se repitieron con
  `{"storage_root": "..."}` sin BOM y comprobando dentro de la app (`get_settings`) que el
  almacén activo era el temporal; al terminar, el almacén real siguió intacto.
- **Pruebas Rust en paralelo:** la ejecución completa no serial mostró 2 fallos intermitentes
  de pruebas previas no relacionadas (`security::activation_lifecycle_expiry_and_reactivation`
  por su ventana de 0,00002 días y `process::timeout_kills_process_and_marks_error` por un
  umbral de 8 s bajo carga); ambas pasaron aisladas y en la ejecución serial 19/19.
- **`ui-smoke.mjs` completo:** no se re-ejecutó entero en esta pasada; se actualizó el paso de
  tiempo real para pulsar «Manual» antes de fijar el bloque. Las E2E focalizadas cubren TTS,
  sesiones reales y compatibilidad de conversión/importación.
- **Integración y publicación (2026-12-28 local / 2026-12-29 UTC):** rama integrada en `main`
  con merge `5ca9a7c`; versión `1.0.0-beta.3` (`2f5e009`), avisos de terceros en el portable
  (`8474fcd`, tag anotado `v1.0.0-beta.3`); `git push origin main` y etiqueta publicados; release
  `v1.0.0-beta.3` id `501659233` como prerelease con ZIP y `SHA256SUMS.txt` en estado `uploaded`
  y digest API coincidente (ver tabla §9.1). `cargo test --lib` serial 19/19, `npm test` 21/21,
  Python 21/21 y `cargo fmt --check` OK repetidos tras subir la versión; ZIP portable contiene
  `THIRD_PARTY_NOTICES.md`, `docs/TTS_TIEMPO_REAL.md`, worker nuevo y `LEEME.txt` con beta.3, y
  pasó `portable-check.mjs` 5/5.
- **Pendiente:** escucha humana de `test-output/realtime-session-recording.wav`, sesión larga
  y `ui-smoke` completo en equipo con GPU.

## 10. Motores de audio open source y optimización — rama `feat/audio-engines-and-optimization` (1.1.0-beta.1)

Rama creada desde `main` `474ca87` (beta.3). Detalle de investigación, licencias y arquitectura en
[docs/MOTORES_AUDIO.md](docs/MOTORES_AUDIO.md). Motores integrados: **Demucs 4.1.0 (MIT)** para separación de
pistas y **RNNoise (BSD-3)** vía `arnndn` del FFmpeg del runtime para reducción de ruido; se mantiene el motor
RVC + AstraF0 existente para tiempo real.

### 10.1 Resultados automáticos

| Prueba | Resultado | Evidencia |
|---|---|---|
| `cargo test --lib -- --test-threads=1` | **23/23 OK** (14,09 s) | 19 previas + 4 de `audio_tools` (validación, modelos/modos, manifiesto, integridad SHA-256) |
| `cargo fmt -- --check` | **OK** | sin diferencias |
| `npm test` | **25/25 OK** | 21 previas + 4 de `audioToolsState` |
| `npm run build` | **OK** | bundle inicial 491,81 KB + páginas lazy 15,1/15,3 KB |
| `python -m unittest discover -s engines\worker\tests` | **27/27 OK** | 21 previas + 6 de `audio_tools_worker` (filtros, mezcla, pistas, nombres) |
| `scripts\download_audio_models.ps1` | **OK** | Descarga/reanudación y verificación de tamaño/SHA-256 de 2 pesos Demucs y `bd.rnnn` |

### 10.2 Integración real de motores (`audio_tools_real.py` → `test-output/audio-tools-results.json`)

| Escenario | Resultado | Datos medidos |
|---|---|---|
| Separación 2 pistas, entrada MP3 estéreo, salida WAV (`htdemucs`, Rápida) | **OK** | 31,7 s; 2 pistas (Voz/Instrumental) finitas con energía; progreso monotónico hasta 100 % |
| Separación 6 pistas, entrada WAV mono 16 kHz, salida FLAC (`htdemucs_6s`, Rápida) | **OK** | 31,1 s; 6 pistas a 44,1 kHz estéreo (voz, batería, bajo, otros, guitarra, piano) |
| Separación 4 pistas, entrada WAV estéreo, salida MP3 (`htdemucs`, Rápida) | **OK** | 30,5 s; 4 pistas MP3 válidas |
| Reducción ruido estéreo 48 kHz, intensidad 100 % (WAV) | **OK** | 1,63 s; duración exacta 479 539 muestras; SNR 0,94 → 6,90 dB (**+5,96 dB**) |
| Reducción ruido entrada MP3, intensidad 40 %, salida WAV estéreo 44,1 kHz | **OK** | 1,72 s; 440 576 muestras exactas |
| Reducción ruido intensidad 0 %, salida FLAC mono 44,1 kHz | **OK** | 0,75 s; correlación 1,00000 con el original |

### 10.3 E2E sobre la app release (`tests/e2e/audio-tools-fix.mjs` → `test-output/audio-tools-e2e-results.json`)

- Almacén y seguridad temporales verificados (`storageRoot` temporal); 0 errores de consola.
- **Motores/modelos:** `get_audio_tools_info` con Demucs 4.1.0 y RNNoise disponibles; `htdemucs` ofrece 2/4 pistas
  (no 6) y `htdemucs_6s` ofrece 2/4/6; la UI refleja los mismos modelos/modos.
- **Separación desde la UI:** `htdemucs`, 2 pistas, Rápida, WAV → **57 s**; tarjeta «Pistas separadas» con Voz e
  Instrumental, 2 pistas registradas en Grabaciones (`source=separation`, marca IA) y archivos existentes.
- **Reducción de ruido desde la UI:** archivo WAV 22 050 Hz mono → **2 s**; comparación original/procesado visible,
  registro `source=denoise`; frecuencia 22 050 Hz, 1 canal y duración con diferencia **0,000 s**.
- Tras terminar, `get_audio_tools_info.busy=false`; sin procesos worker huérfanos. Almacén real intacto
  (recuentos originales verificados).

### 10.4 Recursos y comparación de peso

- **Recursos medidos de los workers nuevos** (`test-output/audio-tools-resources.json`):
  - Separación `htdemucs` 4 s estéreo 2 pistas Rápida: 27,9 s pared, 43,6 s CPU, pico working set 1 014 MB
    (privado 1 345 MB).
  - RNNoise 10 s estéreo: 1,13 s pared, 0,36 s CPU, pico working set 33 MB (privado 120 MB).
- **Tamaño (medición real de ZIPs/etapas):** runtime del repo 2 542,6 → 2 434,9 MB (−107,7 MB por retirar
  `opencv-python-headless` no usado); exclusiones nuevas del portable: `pip`/`wheel` 10,1 MB + `tests` de terceros
  48,7 MB (−58,8 MB; el ZIP final tiene 0 entradas de `pip`/`cv2`/`tests`); modelos nuevos Demucs+RNNoise
  +139 437 931 B; ejecutable 15 469 568 → 15 810 560 B; bundle JS inicial 519,76 → 491,81 KB (−28 KB) y páginas
  nuevas bajo demanda. **Instalación extraída (contenido del ZIP):** 2 269 022 050 B / 19 638 archivos (beta.3) →
  2 244 043 414 B / 15 929 archivos (1.1.0-beta.1): **−24 978 636 B (−25,0 MB, −1,1 %) y −3 709 archivos**.
  **ZIP descargable:** 1 277 917 762 B → **1 348 473 365 B (+70 555 603 B, +5,52 %)** porque los pesos `.th` de
  Demucs (139,4 MB) comprimen poco (~129 MB); los archivos retirados sí comprimían. No se afirma reducción del ZIP.
- **Funcionamiento independiente:** los pesos y el código de ambos motores se copian al paquete portable
  (`engines/audio_models`, `engines/worker/audio_tools_worker.py`, runtime con `demucs`) y se usan sin conexión.
  No hay descargas en tiempo de ejecución para estas funciones.

### 10.5 Portable y publicación

- **ZIP portable generado:** `release/Par2-RVC-Portable-1.1.0-beta.1.zip`, **1 348 473 365 bytes** (1 286,0 MiB),
  SHA-256 `3ada10549cc4ab7a82dd212acb04cac58f6e4f25d52f4d3fd15b711105f388c6`; `SHA256SUMS.txt` coincide;
  `zipfile.testzip()` OK. Contiene `Par2-RVC.exe`, `LEEME.txt` versión 1.1.0-beta.1, `engines/audio_models`
  (2 pesos Demucs + `bd.rnnn` + `LICENSES` + manifiesto + README), `engines/worker/audio_tools_worker.py` y
  `docs/MOTORES_AUDIO.md`; sin `.part`, sin `pip`/`cv2`/`tests`.
- **Prueba del portable en entorno aislado** (carpeta portable + almacén/seguridad temporales verificados):
  - `tests/e2e/portable-check.mjs`: **5/5 OK** — activación temporal (0,9 s), interfaz embebida (4,6 s), motor
    dentro del portable (31,1 s), TTS Piper (12,8 s) y conversión RVC real (214,7 s). Evidencia:
    `test-output/portable-results.json`.
  - `tests/e2e/audio-tools-fix.mjs` sobre el portable: **OK** (`test-output/audio-tools-portable-results.json`):
    información de motores/modelos, separación UI `htdemucs` 2 pistas en **51 s** con 2 pistas registradas,
    reducción de ruido UI en **3 s** conservando 22 050 Hz, 1 canal y diferencia de duración 0,000 s; 0 errores de
    consola; `busy=false` al terminar; almacén real intacto (recuentos originales verificados).
- **Release GitHub `v1.1.0-beta.1`:** **publicado y verificado** (`id=504683812`, prerelease,
  `draft=false`, `published_at=2026-12-31T00:03:39Z`, tag anotado `v1.1.0-beta.1` → merge commit
  `b04101d` en `main`; URL
  <https://github.com/andrespar2/Par2-RVC/releases/tag/v1.1.0-beta.1>).
  - **Distribución en 5 partes:** la red de subida del entorno estaba limitada a ~0,33 MB/s y GitHub
    cortaba la conexión a los ~30 min (~600 MB), por lo que el ZIP completo (1 348 473 365 B) no podía
    subirse en una sola conexión. Se publicó en 5 partes `Par2-RVC-Portable-1.1.0-beta.1.zip.001`…`.005`
    de 269 694 673 B cada una (SHA-256 individuales en `SHA256SUMS.txt`), junto con
    `Unir_Y_Extraer_Par2RVC.ps1` y `SHA256SUMS.txt`. Todos los recursos están en estado `uploaded` y el
    digest API coincide con el SHA-256 local:
    - `.001`: id `975354208`, sha256 `1b22a60a336719d6ead74698fc1474a2f350a3c863dfb25b314939bc056a9392`
    - `.002`: id `975408614`, sha256 `c19e97009220a634f8960e7b5b2f585b2a4fe002a8aa229ff3f300abafc44f52`
    - `.003`: id `975463199`, sha256 `389c7fc7abaa53e5496477cf3c63a35b632968fbb1a459567490d5d1de09377b`
    - `.004`: id `975524634`, sha256 `d4532ae302a086f91d33df6ac34849d50568096bfa67b15bdba840077b3c8bf6`
    - `.005`: id `975579666`, sha256 `aa126886e8b41d58417fa26cd17512f08658ef604c6627edab76f5d3a386f7cb`
    - `Unir_Y_Extraer_Par2RVC.ps1`: id `975328607`, sha256 `c729addc01010f06fb7242ff248a88d052c37e808bfdfadfd682acc766c6dc27`
    - `SHA256SUMS.txt`: id `975328512`, sha256 `6d16e52759ca30feaf78ae8b6b2791a583f8ed0d2087925f8aff168221b7f287`
  - **Script de unión probado** sobre copia local de las 5 partes: reconstruyó el ZIP, verificó el
    SHA-256 completo `3ada10549cc4ab7a82dd212acb04cac58f6e4f25d52f4d3fd15b711105f388c6` y las partes
    coinciden bit a bit con el ZIP generado y probado en `portable-check`/E2E. El cuerpo del release
    explica la descarga de los 7 archivos y el comando `Unir_Y_Extraer_Par2RVC.ps1 -Extraer`.
  - **Versiones anteriores intactas:** `v1.0.0`, `v1.0.0-beta.1`, `v1.0.0-beta.2` y `v1.0.0-beta.3`
    conservan tags y releases sin cambios; auditoría de releases: títulos `Par2 RVC <semver>`,
    etiquetas ordenadas y coherentes con sus commits; no se renombró ni movió ninguna.

### 10.6 Limitaciones / NO VERIFICADO

- Escucha auditiva humana de separación y reducción de ruido: **NO VERIFICADO** (métricas objetivas sí).
- GPU CUDA/DirectML física y VB-CABLE: **NO VERIFICADO**; Demucs usa CPU.
- Audios muy largos (>30 min) no probados en este hardware (memoria proporcional a la duración; Demucs segmenta).
