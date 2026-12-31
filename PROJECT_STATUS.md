# Estado del proyecto Par2 RVC

**Última actualización:** 2026-12-28 (UTC).

**Versión publicada (prerelease):** `1.1.0-beta.1` (tag `v1.1.0-beta.1` → `b04101d`; merge de `feat/audio-engines-and-optimization` en `main`; release id `504683812`, publicado 2026-12-31T00:03:39Z).

**Versiones publicadas previas:** `1.0.0-beta.3` (tag `v1.0.0-beta.3` → `8474fcd`; release id `501659233`), `1.0.0-beta.2` (`501324575`), `1.0.0-beta.1` y versión estable `1.0.0` (`500337489`), todas conservadas.

**Versión publicada de referencia:** `1.0.0` (etiqueta/release conservados; etiqueta `v1.0.0-beta.1` → `f0219da`).

**Entorno validado:** Windows 10 Pro 19045 x64 · Intel Core i5-6200U (2 núcleos / 4 hilos) · 7,9 GB RAM · Intel HD Graphics 520 · **sin GPU NVIDIA/CUDA** · **sin VB-CABLE**.

> Este documento distingue lo **implementado**, lo **verificado realmente** y lo **NO VERIFICADO** por limitaciones del entorno. El detalle de pruebas está en [TEST_REPORT.md](TEST_REPORT.md) y [docs/PRUEBAS.md](docs/PRUEBAS.md).

## 1. Resumen de implementación (beta.2)

| Módulo | Implementado | Verificado | Notas |
|---|---|---|---|
| Interfaz Tauri 2 + React/TS en español (9 secciones) | Sí | **Sí** | E2E real sobre WebView2; 0 errores de consola; sin GitHub en la navegación. |
| Eliminación de GitHub dentro de la app | Sí | **Sí** | Sin panel, tipos, API, comandos, dependencias ni worker en segundo plano; tablas históricas sin uso conservadas. |
| Gestor central de procesos (`process.rs`) | Sí | **Sí** | Registro, estados, PID, fechas, salida/error, captura de stdout/stderr, timeouts, kill-tree con `sysinfo` (sin `taskkill`), `shutdown_all` al salir. Unitarias 2/2. |
| Entrenamiento RVC real con progreso estructurado | Sí | **Sí** | Eventos `PAR2_PROGRESS` en `train.py`; fases persistidas (`phases_json`, migración v5); prueba real 3 épocas: épocas, pérdidas, checkpoint, cancelación en 4,2 s sin huérfanos, reanudación y modelo v2 validado (TEST_REPORT §5). |
| TTS (SAPI + Piper) y TTS+RVC | Sí | **Sí** | Caché de voces SAPI, PowerShell `-NonInteractive` con timeouts, Piper por stdin con timeout; E2E TTS+RVC real. |
| Conversión offline RVC | Sí | **Sí** | Timeout 1800 s; E2E WAV→MP3 real; metadatos IA. |
| Tiempo real (CPAL + worker TCP) | Sí | **Parcial** | E2E real con sesión, grabación y parada limpia; sin VB-CABLE el enrutado a micrófono virtual físico queda **NO VERIFICADO**. |
| Biblioteca de personajes/modelos | Sí | **Sí** | Importación validada, integridad SHA-256, exportación ZIP; E2E. |
| Datasets | Sí | **Sí** | Importación con consentimiento, normalización ffmpeg con timeout, rechazos motivados; E2E. |
| Administración local discreta | Sí | **Sí** | `Ctrl+Alt+Shift+A` y triple clic en versión/Acerca; alta local, login, bloqueo, cambio de contraseña, procesos; E2E UI + unitarias + persistencia tras reinicio + bloqueo 5 intentos real. |
| Seguridad de credenciales | Sí | **Sí** | Argon2id (64 MiB, t=3, p=1) + DPAPI; sesiones 30 min; bloqueo 5 intentos/300 s; `admin.dat` dañado no re-inicializa; admin real inicializado localmente; sin credenciales en repo/docs/artefactos. |
| Activación temporal offline | Sí | **Sí** | Estados, fechas/restante, activar/renovar/desactivar, vencimiento real, corrupción/rollback, clock rollback, datos conservados; E2E + unitarias; activación real de 365 días en el equipo del propietario. |
| Gate de activación + bloqueo backend | Sí | **Sí** | Pantalla completa y `require_active()` en comandos protegidos; comprobado en E2E (save_settings y tts_generate bloqueados). |
| Créditos e identidad | Sí | **Sí** | «Desarrollado por: andrespar2» en barra lateral, gate, Acerca de y README. |
| Sonda del motor y DirectML diferido | Sí | **Sí** | Sonda inicial sin DirectML; refresco manual con DirectML; timeouts. |
| SQLite WAL, migraciones v1→v5, backups | Sí | **Sí** | Migración v5 verificada en unitarias y sobre base real v4 de prueba. |
| Empaquetado portable beta.2 | Sí | **Sí (5/5)** | ZIP + SHA256SUMS; prueba real extraída con motor, Piper y RVC (TEST_REPORT §7). |
| Publicación GitHub prerelease beta.2 | Sí | **Verificado** | `v1.0.0-beta.2` id `501324575`, prerelease, ZIP 1 277 789 927 bytes SHA-256 `78b147ed79c050eade5eb6be7b2d806d6f4a3a2a76694fb4d3ac519dcb81f1ff` y `SHA256SUMS.txt` en estado `uploaded`; v1.0.0 intacto. |
| CUDA / DirectML físico / VB-CABLE | Sí (código) | **NO VERIFICADO** | Sin hardware NVIDIA ni cable virtual en el entorno. |

## 2. Correcciones de la auditoría

Ver [AUDITORIA_INICIAL.md](AUDITORIA_INICIAL.md). Estado tras beta.2:

- **C-01 (progreso congelado):** corregido y verificado con entrenamiento real (eventos estructurados por batch/época/checkpoint y fases).
- **C-02 (reanudación sin exportación):** respaldo de exportación mantenido; verificado con cancelación + reanudación reales.
- **C-03 (GitHub dentro de la app):** eliminado de backend, frontend, dependencias y documentación.
- **C-04 (sin admin/activación):** implementado, probado en UI y unitarias.
- **I-01…I-08:** gestor de procesos, sin `taskkill`, timeouts, caché SAPI, sonda sin DirectML inicial, `require_active` en backend, créditos y documentación actualizados.
- **Hallazgo adicional durante pruebas (beta.2):** deadlock de importación de PyTorch al lanzar el worker de entrenamiento con stdin en tubería (el hilo lector retenía el GIL en Windows). Corregido con sondeo no bloqueante `PeekNamedPipe`; verificado con entrenamiento real.

## 3. Historial conservado

- **v1.0.0** (publicada): tag anotado `v1.0.0` → `88e4406` → commit `f0219da`; release `v1.0.0` id `500337489` publicado `2026-12-28T04:10:53Z`; recursos `Par2-RVC-Portable-1.0.0.zip` (1 278 597 380 bytes, SHA-256 `c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099`) y `SHA256SUMS.txt`. **No modificada.**
- **v1.0.0-beta.1**: tag anotado `46eaf58` → `f0219da`, referencia de la versión publicada. **No modificada.**

## 4. Limitaciones conocidas

- **CUDA / DirectML físico:** no verificables sin GPU NVIDIA/DirectML; DirectML falló antes en Intel HD 520 y sigue siendo experimental solo en modo GPU explícito.
- **VB-CABLE / micrófono virtual físico:** no verificado; no se instala ningún controlador.
- **Protección offline:** DPAPI + Argon2id + ancla de tiempo + revisiones disuaden manipulación casual, pero no son inviolables frente a control del ejecutable, del reloj o de la cuenta de Windows.
- **Administrador local:** el primer administrador se crea en el equipo; el propietario debe inicializar y activar antes de distribuir un equipo. Un `admin.dat` dañado no permite re-inicialización silenciosa.
- **Rendimiento CPU:** entrenamiento e inferencia en tiempo real son lentos en este hardware; la UI muestra tiempos reales, cortes y ETA solo cuando es calculable.
- **Dependencia de datos:** las tablas `sync_queue`/`sync_history` de bases v1.0.0 se conservan sin uso; no afectan al funcionamiento.

## 5. Evidencias y publicación

Ver [TEST_REPORT.md](TEST_REPORT.md) para comandos, fechas, resultados y evidencias (Rust, frontend, Python, E2E, entrenamiento real, persistencia de admin, portable y release).

## 6. Rama `fix/tts-realtime-audio-optimization` (integrada en `1.0.0-beta.3`)

**Estado:** integrada en `main` (merge `5ca9a7c`) y publicada como **prerelease `v1.0.0-beta.3`**
(id `501659233`, tag `v1.0.0-beta.3` → `8474fcd`). `v1.0.0`, `v1.0.0-beta.1` y `v1.0.0-beta.2`
siguen intactos. Detalle completo en [docs/TTS_TIEMPO_REAL.md](docs/TTS_TIEMPO_REAL.md).

| Área | Implementado | Verificado | Notas |
|---|---|---|---|
| Corrección TTS («no existe») | Sí | **Sí** | Catálogo con estados/motivo, validación real motor/voz, recuperación de id huérfano, reconciliación con aviso, refresco SAPI, `generating` recuperado. Rust + frontend + E2E real (SAPI/Piper corto/largo/cambio de voz/MP3/persistencia). |
| Tiempo real sin duplicados ni latencia acumulada | Sí | **Sí (CPU, sesión real)** | Secuencias 4/5 + control de flujo de 1 bloque en vuelo, slot último-gana, ring de 6 s con descarte por bloque completo, underruns por episodios, latencia medida. E2E: 0 duplicados, 8–9 descartes de entrada, grabación WAV válida, parada limpia. |
| Configuración automática + manual | Sí | **Sí** | Automático con calibración por dispositivo, histéresis, techo y aviso honesto; Manual respeta bloque/contexto/crossfade/pitch. Persistida y compatible con ajustes antiguos. Reloj de CPU: RTF 2,5–3,9 (no alcanza tiempo real; se informa). |
| Pitch automático + F0 | Sí | **Sí (AstraF0)** | Recomendación estable bloqueada (±12 st, referencia 155 Hz) separada del pitch manual; solo AstraF0 disponible (RMVPE/FCPE no incluidos). |
| Pruebas | Sí | **Sí** | Rust 19/19 serial, frontend 21/21, Python 21/21, build OK, integración legacy + protocolo 4/5, E2E TTS/UI 11/11, sesiones reales auto/manual, compatibilidad importación/conversión. |
| GPU CUDA/DirectML físico, VB-CABLE, escucha humana | — | **NO VERIFICADO** | Sin hardware NVIDIA ni cable virtual; sin revisión auditiva humana en este entorno. |
| Almacén real | — | **Intacto** | Restaurado desde la copia previa tras un incidente de bootstrap en pruebas; verificado con `integrity_check` y recuentos originales. |
| Paquete portable beta.3 | Sí | **5/5** | Activación temporal, interfaz embebida, motor dentro del portable, TTS Piper y conversión RVC real (`test-output/portable-results.json`). |
| Publicación GitHub prerelease beta.3 | Sí | **Verificado** | Release `v1.0.0-beta.3` id `501659233`, prerelease, `draft=false`, publicado 2026-12-29T00:21:49Z; ZIP 1 277 917 762 bytes id `961736180` digest `sha256:dd408606…acac11e` y `SHA256SUMS.txt` id `961768971`, ambos `uploaded`. |

## 7. Versión `1.1.0-beta.1` (rama `feat/audio-engines-and-optimization`, en publicación)

Detalle de motores, licencias y arquitectura en [docs/MOTORES_AUDIO.md](docs/MOTORES_AUDIO.md) y resultados en
[TEST_REPORT.md](TEST_REPORT.md) §10.

| Área | Implementado | Verificado | Notas |
|---|---|---|---|
| Conversión de voz en tiempo real distribuida | Sí | **Sí** | Motor RVC + AstraF0 del runtime privado integrado en la app sin instalar nada; conserva secuencias/control de flujo/auto-manual/pitch y pruebas previas; no se añade un segundo motor. |
| Separación de pistas (Demucs 4.1.0 MIT) | Sí | **Sí** | HTDemucs (4 fuentes) y HTDemucs 6 fuentes (añade guitarra/piano); 2/4/6 pistas según modelo, calidad Rápida/Estándar/Alta, WAV/FLAC/MP3, progreso real, cancelación, reproducción, carpeta elegida y registro en Grabaciones. Integración real 3 escenarios y E2E UI/backend. |
| Reducción de ruido (RNNoise BSD-3) | Sí | **Sí** | Filtro `arnndn` del FFmpeg del runtime + `bd.rnnn`; intensidad 0–100 % con retardo compensado; conserva frecuencia/canales/duración; progreso real por `ffmpeg -progress`; comparación original/procesado; E2E UI y SNR +5,96 dB. |
| Modelos y distribución offline | Sí | **Sí** | Pesos Demucs/RNNoise incluidos en portable; descarga verificada por SHA-256 en desarrollo; sin Python externo ni configuración manual. |
| Gestión de recursos compartida | Sí | **Sí** | Una tarea pesada a la vez; rechazo claro con entrenamiento/tiempo real/conversión activos; cancelación y cierre ordenado; E2E sin huérfanos. |
| Optimización de peso/rendimiento | Sí | **Sí** | OpenCV no usado retirado (−107,7 MB), exclusiones de empaquetado (−58,8 MB), páginas lazy (−28 KB bundle inicial), sin workers nuevos en segundo plano. Modelos añaden +139,4 MB. |
| Paquete portable `1.1.0-beta.1` | Sí | **Verificado (5/5 + audio)** | ZIP 1 348 473 365 bytes SHA-256 `3ada1054…8c6`; `portable-check.mjs` 5/5 y E2E de separación/ruido sobre el portable OK con almacén temporal; instalación extraída −25 MB frente a beta.3. |
| Publicación GitHub `v1.1.0-beta.1` | Sí | **Verificado** | Release id `504683812`, prerelease, `published_at=2026-12-31T00:03:39Z`, tag `v1.1.0-beta.1` → `b04101d`; ZIP completo 1 348 473 365 B SHA-256 `3ada1054…8c6`, distribuido en 5 partes `.001`–`.005` (269 694 673 B cada una, ids `975354208`, `975408614`, `975463199`, `975524634`, `975579666`) + `SHA256SUMS.txt` (id `975328512`) + `Unir_Y_Extraer_Par2RVC.ps1` (id `975328607`), los 7 `uploaded` con digest coincidente. Motivo de partes: red de subida limitada (~0,33 MB/s) y corte de GitHub a los ~30 min. |
| Escucha humana, GPU física, VB-CABLE | — | **NO VERIFICADO** | Sin revisión auditiva subjetiva ni hardware NVIDIA/VB-CABLE en este entorno. |
