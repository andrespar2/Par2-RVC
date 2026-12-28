# Reparación y optimización de TTS y audio en tiempo real

Rama: `fix/tts-realtime-audio-optimization` (creada desde `main` en `9d47227`; sin integrar ni publicar).
Fecha: 2026-12-28.

## 1. Diagnóstico inicial

### 1.1 TTS: «El TTS seleccionado no existe»

Causas reales encontradas:

1. **Identificador de borrador huérfano persistido.** La página guardaba `currentId` en
   `localStorage` (`par2rvc.tts.currentId.v2`). Si el almacenamiento cambiaba o el borrador se
   eliminaba, las acciones `tts_autosave` y `tts_generate` enviaban ese id y el backend
   respondía «El borrador/elemento TTS indicado no existe».
2. **Normalización única de motor/voz.** El efecto que corregía motor/voz solo se ejecutaba una
   vez (`normalizedRef`); tras refrescar el catálogo o reconciliar no se repetía, y la voz
   podía no pertenecer al motor/idioma visible.
3. **Caché SAPI sin invalidación.** `get_tts_voices` consultaba PowerShell una vez y cacheaba
   el resultado de forma permanente, sin forma de refrescar tras instalar/configurar voces.
4. **Sin validación en backend.** `generate_blocking` aceptaba cualquier nombre de motor/voz y
   fallaba tarde o con errores poco claros; un motor no disponible no tenía estado/motivo
   explícito. Además los elementos en estado `generating` podían quedar colgados al cerrar.
5. **Estados de motor pobres.** El catálogo no distinguía «no instalado», «sin voces»,
   «dependencias incompletas» o «error de inicialización».

### 1.2 Tiempo real: desbordamientos, cortes, repeticiones y latencia

Causas raíz en el pipeline anterior (`src-tauri/src/realtime.rs` +
`engines/worker/realtime_worker.py`):

1. **Contrapresión TCP en el hilo relay.** El relay remuestreaba y escribía cada bloque de
   captura directamente en el socket TCP. El worker sísmico procesa un bloque completo antes
   de leer el siguiente, por lo que al llenarse el buffer TCP el relay se bloqueaba; el ring de
   captura se saturaba y se producían `overruns`, bloques perdidos y audio atrasado. El worker
   síncrono no lee el siguiente bloque hasta terminar de inferir el actual, por lo que el
   bloqueo en red era inevitable con el diseño anterior.
2. **Sin secuencia lógica.** El protocolo solo tenía tipos 2/3 (audio sin identificación). No
   había defensa contra reenvíos, salidas antiguas o duplicadas, ni forma de saber qué bloque
   correspondía a cada salida.
3. **Ring de reproducción y descartes inadecuados.** El ring de salida tenía 2 s de capacidad
   (menor que bloques grandes con crossfade) y se insertaban muestras individuales: si no
   cabía una parte del bloque se reproducía medio bloque y el resto se perdía, generando
   cortes y chasquidos. Los underruns se contaban por muestra, no por episodio.
4. **Latencia estimada, no medida.** Se mostraba `latencia_hint + media_infer + cola_estimada`;
   no se medía el tiempo real desde la captura hasta la reproducción.
5. **Sin VAD ni reasignación en caliente.** Los silencios se inferían igual que voz; no se
   podía cambiar el tamaño de bloque/contexto sin reiniciar; el crossfade SOLA efectivo estaba
   limitado a `4 * zc` (40 ms) y no se aprovechaba vocoder de fase.
6. **CPU incapaz de tiempo real.** En el equipo i5-6200U, 2 núcleos/4 hilos, sin GPU, la
   inferencia tarda 2,5–3,9 veces la duración del bloque. Ningún tamaño de búfer puede hacer
   que la inferencia alcance tiempo real; la solución debe acotar colas, descartar audio
   obsoleto, no duplicar y avisar honestamente.

## 2. Solución TTS

Archivos: `src-tauri/src/tts.rs`, `src-tauri/src/commands/tts.rs`, `src-tauri/src/state.rs`,
`src/ttsState.ts`, `src/pages/TtsPage.tsx`, `src/types.ts`, `src/api.ts`.
Pruebas: `tests/frontend/tts.test.mjs`, unitarias Rust en `tts.rs`, E2E
`tests/e2e/tts-realtime-fix.mjs`.

- **Catálogo real con estados y motivo:** `tts::catalog(state, refresh)` devuelve voces y, por
  motor, `available`, `status` (`ready`, `not_installed`, `no_voices`, `incomplete`, `error`),
  `statusLabel`, `reason` y descripción. SAPI se consulta con PowerShell y se cachea; el botón
  «Actualizar voces» llama `get_tts_voices(refresh=true)` e invalida la caché. Piper se detecta
  por ejecutable y voces `.onnx` + `.onnx.json` válidas.
- **Validación previa en backend:** `validate_engine_and_voice` comprueba motor y voz contra el
  catálogo real antes de generar; si la selección es inválida devuelve un error claro con
  voces disponibles y nunca cambia de motor en silencio.
- **Recuperación de ids huérfanos:** `autosave_draft` y `generate_blocking` crean un borrador
  nuevo si el id recibido no existe, conservando texto y configuración; devuelven el id nuevo
  y el frontend lo sincroniza y persiste.
- **Reconciliación visible en UI:** `reconcileTtsSelection` (función pura en `src/ttsState.ts`)
  reconcilia motor/voz/idioma con el catálogo real y genera avisos (`ttsNotice` + banner de
  motores no disponibles). La voz mostrada es la que se ejecuta. Si el borrador persistido ya
  no existe en el historial se limpia y se avisa.
- **Recuperación al cerrar:** `recover_interrupted_jobs` marca `tts_items` en `generating` como
  `error` para que no queden colgados.
- **Motores mantenidos:** Windows SAPI (voces del sistema) y Piper (ONNX local). No se añadieron
  motores nuevos ni dependencias.

## 3. Solución de tiempo real

Archivos: `engines/worker/realtime_worker.py`, `engines/worker/realtime_config.py`,
`src-tauri/src/realtime.rs`, `src-tauri/src/models.rs`, `src/pages/RealtimePage.tsx`,
`src/realtimeState.ts`, `src/types.ts`. Atribución Applio (MIT, © 2026 AI Hispano) en
`engines/worker/THIRD_PARTY_NOTICES.md`.

### 3.1 Flujo y protocolo

- Protocolo TCP retrocompatible: tipos 1 JSON, 2/3 audio legacy sin secuencia (smoke test), y
  nuevos **4/5**: `[seq u64 LE][f32le mono]`. Cada bloque tiene secuencia lógica; el worker
  ignora (y cuenta) secuencias repetidas/antiguas de entrada y responde una sola vez por
  secuencia; Rust rechaza cualquier salida cuya secuencia no coincida con el único bloque en
  vuelo o no sea estrictamente creciente.
- **Control de flujo (Rust):** `FlowControl` mantiene como máximo **un bloque en vuelo** y un
  slot de **último-gana** para el último bloque capturado. Si llegan más bloques mientras el
  worker está ocupado, el pendiente anterior se sustituye y se contabiliza como descarte de
  entrada obsoleto (`dropped`, `droppedInput`). El relay nunca escribe en red directamente:
  entrega al slot y sigue capturando.
- **Hilo escritor único:** posee el extremo de escritura del socket (audio tipo 4, feedback y
  stop), evitando entrelazar tramas. Despierta por condición al liberarse el vuelo.
- **Feeder y reproducción:** remuestrea a la salida, aplica volumen y solo inserta un bloque
  completo si cabe y no supera `MAX_PLAYBACK_BUFFER_MS = 4000 ms`; si no, descarta el bloque
  entero (nunca medio bloque). Ring de 6 s de capacidad (admite bloques de hasta 2000 ms +
  crossfade). `underruns` se cuentan como episodios (racha de callback sin datos).
- **Latencia medida:** `edad del bloque (desde encolado hasta salida del worker) + duración
  del bloque capturado + cola de reproducción actual`; se guarda una media suavizada y el
  pico (`latencyMs`, `latencyPeakMs`, `processingMs`, `queuedMs`). La latencia algorítmica de
  bloque + SOLA se informa aparte (`latencyHintMs`), sin contar el contexto histórico extra.
- **Worker:** `StreamProcessor` con reasignación en caliente (`realloc`) preservando contexto y
  cola SOLA; precalentamiento forzado sin VAD; VAD por energía (umbral configurable −55 dBFS)
  que omite la inferencia y drena la cola de solapamiento con fundido una sola vez; crossfade
  SOLA + **vocoder de fase** con fallback temporal si falla; protección de consonantes y
  contexto. Estadísticas agregadas: `frames`, `blocks`, `silence_skipped`, inferencia media,
  p50/p95, procesado por bloque, RTF actual/medio/p50/p95, desglose
  HuBERT/índice/pitch/preparación/modelo/remuestreo, y tamaño de bloque/contexto vigente.

### 3.2 Configuración automática y manual

- **Automático** (`autoConfig=true`, por defecto): configuración inicial según dispositivo
  real: CPU 1200 ms / contexto 500 ms; CUDA 250/750; DirectML 400/500; crossfade 20–200 ms.
  `AdaptiveConfig` observa el tiempo de proceso real por bloque:
  - Sube de escalón (`100,160,250,400,600,800,1000,1200,1600,2000 ms`) si la media de 4
    muestras supera el 85 % del bloque, con pausa mínima de 6 s; reduce contexto a 500 ms.
  - Baja bloque solo con margen amplio (< 40 %), ventana de 8 muestras, pausa de 12 s y nunca
    vuelve a un tamaño que ya falló (`min_block_ms`).
  - Al llegar al máximo con procesamiento > 85 % declara `hardware_insufficient=true` y
    `stable=false` con motivo claro; el worker aplica el cambio en caliente y avisa con
    `reconfigured` (Rust actualiza `block_frame_16k` atómico para el relay).
  - Feedback de cortes desde Rust (delta de underruns/descartes) al llegar a 3 eventos con
    pausa de 8 s sube el bloque o marca inestable si ya está al máximo.
  - Los bloques omitidos por silencio no cuentan para la adaptación.
- **Manual** (`autoConfig=false`): el worker no modifica bloque, contexto, crossfade ni pitch;
  solo valida rangos en Rust (bloque 100–2000 ms, crossfade 10–500 ms, contexto 500–6000 ms,
  pitch ±24 semitonos, índice 0–1, protección 0–0.5, volumen 0–2). La UI deshabilita los
  controles manuales solo mientras está en Automático y conserva sus valores al volver a
  Manual. La adaptación automática activa y el modo manual se persisten en SQLite
  (`RealtimeSettings`) con compatibilidad con ajustes antiguos (`serde(default)`).

### 3.3 Pitch y F0

- **Separación clara:** el **algoritmo F0** extrae la frecuencia fundamental; el **pitch** es
  un desplazamiento en semitonos. En este motor solo está disponible **AstraF0**; RMVPE y FCPE
  no están en el runtime y no se simulan (la UI lo explica y Rust/worker rechazan otros).
- **Pitch automático** (`pitchAuto`, desactivado por defecto): `PitchAdvisor` acumula F0
  mediana de entrada (sin desplazamiento) hasta ≥ 1 s sonoro y ≥ 3 bloques; calcula
  `round(12 * log2(155 / f0_mediana))` limitado a ±12 semitonos (idea adaptada de
  `proposed_pitch` de Applio) y **bloquea** la recomendación una sola vez por sesión; no
  cambia los semitonos de forma continua. Si está desactivado, se usa el semitono manual y
  `applied_semitones` coincide con él.
- **Control manual:** el slider −24…+24 se conserva; al desactivar el pitch automático vuelve
  el valor manual guardado. No se borra al cambiar de modo.

### 3.4 Diagnóstico y UI

La página Tiempo real muestra: modo y configuración usada (bloque/contexto/crossfade),
latencia medida actual/máxima, inferencia media, cortes y descartes, duplicados rechazados,
estabilidad con motivo, pitch en uso/F0 mediana/recomendación bloqueada y un panel
`<details>` de diagnóstico con RTF, p50/p95, desglose de tiempos, bloques enviados/recibidos,
silencio omitido, descartes de entrada/salida, cola de reproducción, VAD/vocoder y F0
disponible. No se registra cada bloque en texto.

## 4. Dependencias y licencias

- **Sin dependencias nuevas ni eliminadas** en npm, Cargo o Python. Se reutilizan torch,
  numpy, torchaudio y ffmpeg/ffprobe existentes.
- **Applio** (MIT, Copyright © 2026 AI Hispano): conceptos adaptados de `phase_vocoder`,
  drenaje de cola en silencio, bloque automático con histéresis y umbral propuesto de F0.
  Aviso completo y licencia en `engines/worker/THIRD_PARTY_NOTICES.md` y en las cabeceras de
  `realtime_worker.py`/`realtime_config.py`.

## 5. Pruebas ejecutadas y resultados reales

Equipo: Windows x64, Intel Core i5-6200U (2 núcleos/4 hilos), 2,7 GB libres, sin GPU NVIDIA;
micrófono/salida USB Audio Device disponibles; VB-CABLE no instalado.

| Prueba | Resultado |
|---|---|
| Rust `cargo test --lib -- --test-threads=1` | **19/19 OK** (12,65 s): incluye 5 de tiempo real (colas, secuencias, duplicados, buffers/latencia, persistencia auto/manual) y 2 de TTS. |
| Frontend `npm test` | **21/21 OK**: 5 TTS, 8 tiempo real (normalización, conservación manual, persistencia, estabilidad, F0) y 8 utilidades previas. |
| Frontend `npm run build` | **OK** (tsc + vite, 14,09 s). |
| Python `unittest` worker | **21/21 OK**: 13 pruebas previas de workers + 8 de política automática/pitch. |
| Integración legacy `realtime_worker_smoke.py` (CPU) | **OK** (`PAR2_SMOKE_RESULT ok:true`): 2 bloques de 400 ms, salida finita 16000 muestras, worker exit 0. |
| Integración nuevo protocolo `realtime_worker_protocol.py` (CPU real) | **OK**: load 23,5 s; auto 1200 ms → reconfigure a 1600 ms (`block_frame_16k` 25600) tras 4 bloques lentos; seq duplicada ignorada (`seq_duplicates_ignored=1`); silencio omitido en 0,0 s con salida a ceros tras la cola; pitch automático bloqueado (F0 mediana 153,25 Hz → 0 st); RTF medio 3,12; desglose completo; exit 0. |
| Motores TTS directos | SAPI es: corto 3,208 s (141 532 B) y largo 30,855 s (1 360 762 B); Piper es 2,426 s; Piper en 4,156 s → MP3 4,232 s (34 597 B). |
| E2E focalizado app release (`tts-realtime-fix.mjs`, aislamiento temporal verificado) | **11/11 OK**: activación temporal, catálogo real con estados/motivos, SAPI corto/largo, Piper es/en/MP3, errores de motor/voz inexistentes, recuperación de id huérfano en autosave y generate, UI con selección inválida persistida → reconciliación, aviso visible y síntesis, persistencia tras recargar, controles automático/manual/VAD/pitch/AstraF0. |
| E2E sesiones reales tiempo real (`realtime-session-fix.mjs`, almacén/seguridad temporales) | **OK**. Automático: CPU 1200 ms/500 ms, F0 AstraF0, VAD/pitch auto activos, carga 20,3 s; a los ~16 s: 4 bloques enviados, 3 entregados, 0 duplicados, 8 descartes de entrada obsoleta, 0 descartes de reproducción, 0 overruns, 3 episodios de underrun (CPU lenta), latencia medida 7176 ms (pico 7708 ms), inferencia media 4363 ms, RTF 3,651, desglose HuBERT 742,9 / índice 6,6 / pitch 11,9 / prep 2,6 / modelo 3598,7 / resample 0,4 ms; grabación WAV PCM16 48 kHz mono 4,800 s (460 844 B) verificada con ffprobe. Manual: bloque 600 ms, contexto 700 ms, crossfade 60 ms, pitch +3 st, `autoConfig=false`, 0 cambios automáticos, 2 bloques entregados, 0 duplicados, 9 descartes de entrada, latencia medida 4581 ms; parada limpia y sin procesos huérfanos. Almacén real sin cambios (verificado). |
| E2E compatibilidad (`compat-fix.mjs`) | **OK**: importar modelo real, importar dataset (4 audios), convertir WAV→MP3 real con el modelo (9,09 s de audio, 58 s en CPU) y registro en Grabaciones. |
| Evaluación auditiva humana | **NO VERIFICADO**: no se realizó escucha subjetiva de las grabaciones en este entorno; pendiente de escucha del usuario sobre `test-output/realtime-session-recording.wav`. |
| GPU CUDA/DirectML real, VB-CABLE, entrenamiento re-ejecutado | **NO VERIFICADO** en este entorno (sin GPU NVIDIA ni cable virtual); entrenamiento/otras páginas no modificados salvo compilación y pruebas previas. |

### 5.1 Comparativa de rendimiento (mismo modelo `par2_smoke_v1`, CPU i5-6200U, 4 hilos)

Antes (`test-output/bench-realtime-t4.json`, pipeline anterior) y después
(`test-output/bench-after-t4.json`, `StreamProcessor` nuevo, 50 ms crossfade, VAD desactivado
para medir inferencia continua):

| Bloque / contexto | Antes (inferencia/wall medio) | Después (proceso medio) | Después RTF | Desglose después (ms): HuBERT/índice/pitch/prep/modelo/resample |
|---|---|---|---|---|
| 400 / 1000 ms | 1449 / 1452 ms | 1562,7 ms | 3,91 | 421,1 / 2,3 / 9,0 / 1,5 / 1114,8 / 0,5 |
| 600 / 500 ms | 1974 / 1980 ms | 1728,3 ms | 2,88 | 319,1 / 2,5 / 8,6 / 1,1 / 1381,6 / 0,3 |
| 1200 / 500 ms | 3440 / 3442 ms | 3088,5 ms | 2,57 | 477,1 / 4,7 / 9,1 / 1,7 / 2581,4 / 0,4 |
| 1200 / 1000 ms | 3401 / 3405 ms | 3121,1 ms | 2,60 | 573,6 / 4,9 / 10,7 / 1,7 / 2515,4 / 0,4 |
| 1200 / 500 ms sin vocoder | — | 3042,9 ms | 2,54 | — |

Lectura honesta: el coste de cómputo es del mismo orden (variación de ejecución entre
−13 % y +8 %); el vocoder de fase añade ~15 ms al proceso medido (~46 ms frente a la variante
sin vocoder, ~1,5 % de un bloque de 1200 ms). **En esta CPU el RTF sigue siendo 2,5–3,9**:
no se puede alcanzar tiempo real con este modelo; la mejora real es de arquitectura
(colas acotadas, cero duplicados, descarte controlado de obsoletos, latencia medida y aviso
de hardware insuficiente) y en GPU compatible el modo automático parte de 250 ms.

## 6. Problemas pendientes / no verificado

- GPU NVIDIA/CUDA/DirectML física y VB-CABLE: **NO VERIFICADO** (sin hardware en el entorno).
- Escucha humana subjetiva del audio convertido: **NO VERIFICADO** (pendiente de revisión del
  usuario; grabación de sesión en `test-output/realtime-session-recording.wav`).
- En CPU lenta (este equipo) el tiempo real no es alcanzable; la UI lo muestra como advertencia
  y, al llegar al bloque máximo, como hardware insuficiente. No se oculta ni se simula.
- RMVPE/FCPE no están incluidos en el runtime; solo AstraF0. Añadirlos requeriría pesos y
  dependencias nuevos, fuera del alcance de esta rama.
- La prueba completa `tests/e2e/ui-smoke.mjs` (20 pasos históricos) no se re-ejecutó entera en
  esta pasada; se ajustó el paso de tiempo real para el nuevo selector Manual. Las pruebas
  focalizadas E2E cubren TTS, tiempo real y compatibilidad de conversión/importación.
- Durante la primera ejecución E2E se detectó que el `bootstrap.json` de aislamiento usaba la
  clave incorrecta (`storageRoot` en vez de `storage_root`), por lo que la app usó el almacén
  real. Se restauró exactamente el estado previo desde la copia de seguridad creada al arrancar
  (base de datos, ajustes y archivos; solo quedaron los datos originales) y se repitieron las
  E2E con `{"storage_root": "..."}` sin BOM verificando dentro de la app que el almacén activo
  era el temporal. El almacén real quedó intacto después de la repetición.
- Las pruebas paralelas completas de Rust mostraron 2 fallos intermitentes previos
  (`security::activation_lifecycle_expiry_and_reactivation` por ventana de 0,00002 días y
  `process::timeout_kills_process_and_marks_error` por umbral de 8 s bajo carga). Ambas pasan
  aisladas y en la ejecución serial 19/19; no están relacionadas con estos cambios.

## 7. Punto de continuación

1. Revisar escucha real de `test-output/realtime-session-recording.wav` y de una sesión en
   equipo con GPU compatible para validar calidad y latencia reducida en tiempo real.
2. Si se dispone de GPU NVIDIA, ejecutar `tests/e2e/ui-smoke.mjs` completo y una sesión larga
   con el modo automático para verificar la bajada/subida de bloque con histéresis real.
3. No integrar en `main` ni publicar release sin autorización, escucha/validación en hardware
   adecuado y decisión del usuario.
