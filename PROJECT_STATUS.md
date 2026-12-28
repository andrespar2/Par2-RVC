# Estado del proyecto Par2 RVC

**Última actualización:** 2026-12-27 (UTC) / 28/12/2026 madrugada local.
**Versión:** 1.0.0.
**Entorno validado:** Windows 10 Pro 19045 x64 · Intel Core i5-6200U (2 núcleos / 4 hilos) · 7,9 GB RAM · Intel HD Graphics 520 · **sin GPU NVIDIA/CUDA** · 685 GB libres.

> Este documento distingue entre lo **implementado**, lo **verificado realmente** y lo **no verificado** por limitaciones del entorno. Par2 RVC no se declara «completado» en los criterios que dependen de hardware ausente (GPU NVIDIA/CUDA, cable VB-CABLE físico) ni en los flujos que no se ejecutaron de principio a fin.

## 1. Resumen de implementación

| Módulo | Implementado | Verificado | Notas |
|---|---|---|---|
| Interfaz Tauri 2 + React/TS en español (10 secciones) | Sí | **Sí** | E2E real sobre WebView2; capturas en `docs/capturas/`; 0 errores de consola |
| Inicio (hardware, sonda, checklist, actividad) | Sí | **Sí** | Sonda real, CPU/RAM/GPU, contadores, actividad |
| Entrenamiento RVC real (dataset, motor, checkpoints, eventos) | Sí | **Parcial** | Worker real: 1 época efectiva en CPU, checkpoints, índice, modelo validado. Flujo completo pausar/reanudar/cancelar desde la UI no ejecutado; 2.ª época no completada |
| Biblioteca de personajes y modelos | Sí | **Sí** | Importación validada de `.pth` + `.index`, activación, detalle, avatar, exportación ZIP, integridad SHA-256, duplicado y borrado implementados; importación y detalle verificados en vivo |
| Conversión en tiempo real (CPAL + Rubato + worker TCP) | Sí | **Parcial** | Worker aislado: 3/3 bloques correctos. App real: sesión con 9 bloques y grabación WAV. En esta CPU la inferencia es ~7× más lenta que el tiempo real: cortes esperados y advertidos |
| Salida a dispositivo virtual (VB-CABLE…) | Sí | **No verificado** | No hay cable virtual instalado; se verificó la salida al dispositivo real; enrutado a VB-CABLE documentado y detectado por nombre |
| Conversión de grabaciones (lotes, WAV/MP3/FLAC, ondas) | Sí | **Sí** | WAV→MP3 real con modelo RVC (155 s para 12,5 s en CPU); resultado en Grabaciones; UI de comparación con ondas |
| Texto a voz (SAPI + Piper) en dos etapas con RVC | Sí | **Sí** | TTS+RVC real en la app (Piper + RVC); SAPI directo verificado; 2 voces SAPI y 3 Piper detectadas |
| Grabaciones (listar, reproducir, renombrar, exportar, borrar) | Sí | **Sí** | UI y reproducción con onda verificadas en E2E |
| Historial de actividades | Sí | **Sí** | Registro y filtros; capturas E2E |
| Sincronización GitHub secuencial | Sí | **Sí (manual)** | Prueba real: 8/8 trabajos, 55 MB por Releases, manifiesto y limpieza. Auto-sync y reintentos en vivo no ejercitados; cubiertos por unitarias/código |
| Configuración (motor, almacenamiento, defaults) | Sí | **Sí** | Sonda y ajustes verificados; migración de almacenamiento implementada, no ejecutada en vivo con datos grandes |
| Persistencia SQLite WAL, migraciones, backups, atómica | Sí | **Sí** | Unitarias v1→v4 + persistencia entre reinicios de la app (modelo, dataset, TTS, conversión reutilizados) |
| Motor de IA aislado y portable | Sí | **Sí** | RVC WebUI + runtime Python 3.12 + pesos + ffmpeg + Piper; empaquetado en ZIP portable |
| Empaquetado portable Windows x64 | Sí | **Sí** | Ver sección 5 |
| Publicación en GitHub Releases | Sí | **Sí** | Ver sección 5 |
| Documentación en español | Sí | **Sí** | README, docs/, PROJECT_STATUS, CHANGELOG |

## 2. Pruebas ejecutadas y resultados

| Prueba | Resultado |
|---|---|
| `cargo fmt --check` | OK |
| `cargo check` | OK (23 avisos, 0 errores) |
| `cargo test --release --lib --features custom-protocol` | **10/10** (segunda ejecución final tras correcciones de sync: ver `docs/PRUEBAS.md`) |
| `npm run build` (tsc + Vite) | OK |
| `npm test` | **6/6** |
| `python -m unittest discover -s engines\worker\tests` | **7/7** |
| Sonda del motor | OK; DirectML básico disponible, **falla en inferencia RVC real** (Intel HD 520) → modo Automático usa CPU |
| Entrenamiento real smoke (12 clips, CPU) | Época 1 completada (~30 min), checkpoints G/D, índice FAISS (1800 vectores), modelo v2 40 kHz validado. **1 época efectiva**; 2.ª época no completada |
| `inspect_model.py` | Modelo e índice **válidos** |
| Conversión offline CPU (13,8 s → WAV) | OK, 779,7 KB, 232,6 s con compilación en paralelo |
| Conversión offline Automático (3,2 s → WAV) | OK, 204,7 KB, 50,9 s; dispositivo CPU |
| Conversión app (12,5 s → MP3) | OK, 218.946 bytes, 155,0 s CPU; registrada |
| Worker tiempo real aislado | 3/3 bloques, 16.000 muestras, finitas y no silenciosas; ~2,8–3,1 s/bloque de 400 ms en CPU |
| App tiempo real (E2E) | Sesión real, 9 bloques, grabación WAV 1.036.844 bytes; underruns y avisos mostrados |
| TTS Piper directo | OK (113,5 KB) |
| TTS SAPI directo | OK (4 audios, 12–14 s) |
| TTS + RVC en la app | OK: `base.wav` 241 KB + `voz_demo_v2_40_khz.wav` 480,8 KB (5,58 s) |
| E2E navegación y capturas | 8/8 pasos, 0 errores de consola |
| E2E sincronización | **17/17 pasos**, 0 errores de consola (`test-output/e2e-results.json`) |
| GitHub real (rama/release de prueba) | 8/8 encolados y subidos, 0 fallidos, 50,2 s; manifiesto con 8 entradas; release con 2 recursos; limpieza verificada |
| Paquete portable | Ver sección 5 |
| Release GitHub v1.0.0 | Ver sección 5 |

## 3. Criterios de aceptación

| # | Criterio | Estado | Evidencia / motivo |
|---|---|---|---|
| 1 | La aplicación abre correctamente | **Cumplido** | `.exe` release con frontend embebido abierto y controlado por CDP |
| 2 | Interfaz funcional en español | **Cumplido** | E2E de las 10 secciones, capturas reales |
| 3 | Se pueden importar audios | **Cumplido** | 4 audios TTS reales importados y normalizados (WAV 44,1 kHz mono); selección nativa de archivos no automatizada, comando real usado por la UI sí |
| 4 | Se puede preparar un dataset | **Cumplido** | Dataset con 4 audios, duración, rechazos y consentimiento; visible en Entrenamiento |
| 5 | Se puede entrenar un modelo RVC real | **Parcial** | Entrenamiento real en CPU con 1 época efectiva, checkpoints, índice y modelo; no se completaron 2 épocas ni el flujo completo desde la UI |
| 6 | Se puede guardar y cargar un modelo | **Cumplido** | Exportación desde worker, importación/validación en la app, carga en conversión, TTS y tiempo real |
| 7 | Se pueden convertir grabaciones | **Cumplido** | Conversión real WAV→MP3 con RVC y comparación original/resultado |
| 8 | Se puede usar el micrófono en tiempo real | **Cumplido con limitación de hardware** | Captura→RVC→salida→grabación real; en esta CPU no alcanza tiempo real (underruns) y se informa |
| 9 | Se puede enviar audio a un dispositivo virtual compatible | **NO VERIFICADO** | No hay VB-CABLE/VoiceMeeter instalado; la salida al dispositivo elegido funciona, el enrutado virtual físico queda pendiente de probar |
| 10 | Se puede escribir texto y generar audio con TTS | **Cumplido** | Piper en la app; SAPI directo; detección de voces |
| 11 | Se puede convertir el audio TTS con RVC | **Cumplido** | Piper + RVC en la app y SAPI + RVC por CLI |
| 12 | Se guarda automáticamente la información | **Cumplido** | SQLite, escrituras atómicas, ajustes/borradores/resultados persistidos entre reinicios |
| 13 | Se recuperan los datos tras reiniciar | **Cumplido** | Modelo, dataset, TTS y conversión reutilizados tras relanzar la app |
| 14 | Se sincronizan archivos con GitHub secuencialmente | **Cumplido** | Cola persistente, 8/8, API de contenidos + Releases, manifiesto |
| 15 | Se gestionan errores de sincronización | **Parcial** | Clasificación, backoff y reintentos manuales implementados y probados unitariamente; no se provocó un fallo de red real en vivo |
| 16 | Se compila Release Windows x64 | **Cumplido** | `par2-rvc.exe` 17,5 MB con `custom-protocol` |
| 17 | Se genera el paquete portable | **Cumplido** | ZIP de 19.631 archivos y ~1,22 GiB; ver sección 5 |
| 18 | Se comprueba su integridad | **Cumplido** | SHA-256 en `release/SHA256SUMS.txt`; verificado tras publicar |
| 19 | Se verifica su ejecución en Windows | **Cumplido** | Extraído y ejecutado desde carpeta temporal; 4/4 pasos del portable-check (ver sección 5) |
| 20 | Se publica recurso descargable en GitHub Releases | **Cumplido** | Release v1.0.0 con ZIP + SHA256SUMS; descarga verificada (sección 5) |
| 21 | Se documenta el proceso y las limitaciones | **Cumplido** | README, docs/, este archivo y CHANGELOG |

## 4. Limitaciones y dependencias externas

- **GPU NVIDIA/CUDA**: no disponible en este equipo. El motor portable incluye CPU + DirectML experimental; para CUDA hay que instalar PyTorch CUDA (documentado). Inferencia y entrenamiento CUDA **no verificados**.
- **DirectML**: experimental; falló en el sintetizador RVC con Intel HD 520. No se usa en modo Automático.
- **Rendimiento CPU**: entrenamiento ~30 min/época con 12 clips y tiempo real ~7× más lento que el reloj en este i5-6200U. No es una limitación del código sino del hardware.
- **Micrófono virtual**: requiere instalar VB-CABLE/VoiceMeeter manualmente; no se incluye controlador ni se instala silenciosamente. Prueba con dispositivo virtual físico pendiente.
- **TTS**: Windows SAPI depende de las voces instaladas en Windows; Piper incluye es_ES, es_MX (repo) y en_US (portable incluye es_ES y en_US). La entonación TTS no es ajustable en estos motores.
- **GitHub**: la sincronización no propaga borrados ni resuelve conflictos concurrentes; recursos de release limitados a 2 GiB; la prueba usó token de entorno y no el Administrador de credenciales (el guardado con `keyring` está implementado, no verificado con un token nuevo).
- **Entrenamiento**: RVC `train.train` mostró un desplazamiento de numeración de época (checkpoint `iteration=2` tras la primera época); el worker mitiga el caso «ya entrenado» exportando el modelo desde el último checkpoint. No se completó un entrenamiento de varias épocas para evaluar calidad.
- **Cobertura**: la UI de selección nativa de archivos, el entrenamiento completo desde la UI, la migración de almacenamiento con datos grandes, el auto-sync en segundo plano y el micrófono virtual físico no se ejecutaron de extremo a extremo.

## 5. Empaquetado y publicación

- **ZIP portable:** `release/Par2-RVC-Portable-1.0.0.zip`, generado con `scripts/build_portable.ps1 -Version 1.0.0 -SkipBuild -CompressionLevel 1`. Contiene 19.631 archivos (2.166 MB extraídos; ~1,22 GiB / 1,28 GB comprimido, por debajo del límite de 2 GiB por recurso de GitHub Releases). Incluye `Par2-RVC.exe` (17,5 MB, frontend embebido), motor RVC (código + HuBERT + AstraF0 + pesos v2 40k/48k + muestras mute), runtime Python 3.12 con dependencias (sin cabeceras ni `.lib` de PyTorch), `ffmpeg.exe`/`ffprobe.exe`, voces Piper es_ES y en_US, workers, documentación y `LEEME.txt`.
- **Integridad:** `release/SHA256SUMS.txt` con el SHA-256 del ZIP; el mismo hash se publica en las notas y se verificó de nuevo tras la subida.
- **Verificación de ejecución portable (real):** ZIP extraído con `tar.exe` en `C:\Users\Usuario\AppData\Local\Temp\opencode\par2-portable-test`; `Par2-RVC.exe` ejecutado desde la carpeta extraída **sin** `PAR2RVC_ENGINE_DIR` y con almacenamiento en una carpeta temporal limpia. Resultado de `tests/e2e/portable-check.mjs`: **4/4 pasos correctos**, 0 fallidos (`test-output/portable-results.json`):
  1. Interfaz embebida cargada desde `http://tauri.localhost/` (sin Vite ni Node).
  2. Motor descubierto en `…\Par2-RVC-Portable-1.0.0\engines`; `python_executable` dentro de la carpeta portable; `ok=true`, `missing_assets=[]`, PyTorch 2.4.1+cpu, dispositivo CPU (DirectML disponible solo como modo experimental).
  3. TTS Piper local desde el runtime portable: `voz_tts.wav` de 3,0 s y 265.380 bytes en 6,4 s.
  4. `inspect_model` + inferencia RVC reales: modelo importado y validado en 20 s; conversión de `piper-test.wav` (3,2 s) a WAV de 2,62 s y 231.248 bytes en 183 s (CPU, runtime portable recién extraído); salida en el almacenamiento del usuario.
- **Publicación GitHub:** release **v1.0.0** publicado (2026-12-28T04:10:53Z) en https://github.com/andrespar2/Par2-RVC/releases/tag/v1.0.0, etiqueta `v1.0.0` en el commit `f0219da`, con los recursos:
  - `Par2-RVC-Portable-1.0.0.zip` — **1.278.597.380 bytes**, id `956227169`, estado `uploaded`, URL: https://github.com/andrespar2/Par2-RVC/releases/download/v1.0.0/Par2-RVC-Portable-1.0.0.zip
  - `SHA256SUMS.txt` — 95 bytes, id `956264412`, estado `uploaded`.
- **SHA-256:** `c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099`. Coincide con `SHA256SUMS.txt` (descargado y comparado), con el hash local y con el **digest calculado por GitHub** (`sha256:c563dde1450e833b34496384fd27824cca9afd655aed0d2c33ab0cc641fb9099`). La descarga del ZIP responde `HTTP 200` con `Content-Length: 1278597380`.

## 6. Próximos pasos recomendados

1. Probar en un equipo Windows con NVIDIA/CUDA: entrenamiento con `device=gpu`, inferencia CUDA y tiempo real con bloques de 160–250 ms.
2. Instalar VB-CABLE y verificar el enrutado de la salida virtual a Discord/OBS.
3. Completar un entrenamiento de varias épocas desde la UI, incluyendo pausa, reanudación tras cierre y cancelación.
4. Añadir pruebas E2E que automaticen los diálogos nativos de archivo y el flujo de entrenamiento completo.
5. Ejercitar en vivo los reintentos de GitHub (cortar red, 5xx) y el modo automático de sincronización.
6. Evaluar el comportamiento de DirectML en otras GPU o retirarlo si no resulta fiable.
