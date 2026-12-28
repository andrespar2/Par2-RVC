# Guía de uso de Par2 RVC

## Inicio

La pantalla de inicio resume el estado del motor (Python, PyTorch, CUDA/DirectML, pesos, ffmpeg), el hardware (CPU, RAM, GPU) y la actividad reciente. Los botones de accesos rápidos llevan a Entrenamiento, Tiempo real, Conversión y Texto a voz. Si el motor está incompleto se muestra un aviso con los recursos que faltan y el comando de instalación.

## Entrenamiento de voces

1. **Dataset**: pulsa *Importar archivos* o *Importar carpeta* (se aceptan WAV, MP3, FLAC, M4A, OGG, OPUS, AAC, WMA…). Antes debes marcar la casilla de derechos y consentimiento. Los audios se normalizan a WAV mono 44,1 kHz con loudnorm -18 LUFS; los archivos ilegibles o demasiado cortos (<1,5 s) se rechazan y se muestra el motivo. La tarjeta del dataset indica audios aceptados, duración total y rechazados.
2. **Configuración**: elige un personaje existente o escribe uno nuevo, el número de épocas (sin límite en la interfaz; el motor admite 1–1200 por ejecución), batch, frecuencia (40/48 kHz), dispositivo (automático/CPU/GPU CUDA), frecuencia de checkpoints, conservar solo el último par G/D, y en *Configuración avanzada* la duración de segmento, procesos de preprocesado e índice GPU.
3. **Inicio**: pulsa *Iniciar entrenamiento*. El panel superior muestra etapa, porcentaje, época actual/total, tiempo transcurrido, ETA, pérdidas (`disc`, `gen`, `fm`, `mel`, `kl`) y el registro en vivo. Puedes **pausar**, **reanudar** o **cancelar**; el entrenamiento sigue en segundo plano si navegas a otra sección.
4. **Recuperación**: si la aplicación se cierra o el proceso falla, el trabajo queda como *Interrumpido* o *Con error* y aparece el botón *Reanudar*, que reutiliza los features y checkpoints existentes (RVC reanuda desde el último par G/D).
5. **Resultado**: al completarse se validan el modelo `.pth` y el índice `.index`, se copian a la biblioteca, se activan en el personaje y se guardan los checkpoints y metadatos. El modelo queda disponible para todas las funciones.

Recomendaciones: 3–10 minutos de voz limpia y sin música; en CPU usa batch 1–2, 40 kHz y pocas épocas para la primera prueba (en un i5 de 2 núcleos, una época con 12 clips de ~3,7 s puede tardar decenas de minutos). Con NVIDIA CUDA el entrenamiento es órdenes de magnitud más rápido.

## Biblioteca de voces

- *Nuevo personaje* crea una ficha con nombre y descripción; *Importar modelo* valida un `.pth` (y `.index` opcional) con PyTorch/FAISS, lo copia al almacenamiento y lo asigna a un personaje nuevo o existente.
- Cada tarjeta muestra el modelo activo, versión, frecuencia, índice, tamaño y estado. *Tiempo real* / *Convertir* usan el modelo activo y preseleccionan el modelo en la otra sección.
- *Detalles* permite editar nombre, descripción, etiquetas y avatar; gestionar versiones (activar, verificar integridad SHA-256, exportar ZIP con metadatos y checkpoints, eliminar), duplicar el personaje con copia física de modelos e importar más versiones.
- *Exportar personaje* genera un ZIP con avatar, ficha y todos los modelos/índices.
- Las eliminaciones piden confirmación y permiten elegir si se borran también los archivos del disco.

## Conversión en tiempo real

1. Selecciona modelo, micrófono y salida (altavoces o dispositivo virtual). Ajusta tono (-24…+24 st), índice de búsqueda (0–1; debe ser 0 si el modelo no tiene índice), protección de consonantes (0–0,5), volumen, tamaño de bloque (100–1200 ms), crossfade SOLA y contexto extra.
2. Activa *Enviar al dispositivo de salida* y/o *Grabar el audio convertido a WAV*.
3. Pulsa *Iniciar conversión en tiempo real*. La primera carga del modelo puede tardar; después se muestra el monitor en vivo con medidores de entrada/salida en dB, latencia total estimada, tiempo de inferencia medio, underruns/descartes y avisos si la inferencia es más lenta que el bloque.
4. *Detener conversión* finaliza la sesión; si se activó la grabación, el WAV queda en **Grabaciones** y se puede reproducir desde el resumen.

Consejos de rendimiento: en CPU empieza con bloques de 600–1200 ms; si hay cortes, aumenta el bloque, cierra aplicaciones o usa un modelo/GPU más rápida. Con CUDA prueba 160–250 ms. El modo de dispositivo se elige en Configuración: **Automático** usa CUDA si existe y, si no, CPU; **CPU** la fuerza; **GPU** usa CUDA o, si no hay, DirectML (experimental; en algunas GPUs integradas falla en operaciones del sintetizador, como se comprobó con una Intel HD 520). El tiempo de inferencia real depende del hardware: la aplicación informa de los cortes en lugar de ocultarlos.

Para enviar la voz a Discord/OBS/juegos, consulta [MICROFONO_VIRTUAL.md](MICROFONO_VIRTUAL.md).

## Conversión de grabaciones

Arrastra archivos o una carpeta a la zona de carga (o usa los botones), selecciona modelo y parámetros (pitch, índice, protección, mezcla RMS), formato de salida (WAV/MP3/FLAC), carpeta y sufijo. Pulsa *Convertir*: se muestra el progreso por archivo y, al terminar, cada resultado ofrece reproductores para **original** y **convertido**, exportación a otra ubicación y apertura de carpeta. El archivo original nunca se modifica ni se sobrescribe una salida existente (se añade un número). Las salidas se marcan como IA en base de datos y metadatos.

## Texto a voz

1. Escribe el texto (hasta 10.000 caracteres). El borrador se guarda automáticamente en SQLite y se conserva al reiniciar.
2. Elige motor TTS (Windows SAPI o Piper), voz, idioma, velocidad y formato de salida. La entonación TTS no es ajustable en SAPI/Piper y la interfaz lo indica; se puede usar el pitch RVC.
3. Opcionalmente elige un personaje/modelo RVC y sus parámetros (pitch, índice, protección). Sin modelo se guarda solo la voz TTS; con modelo se ejecutan las dos etapas y se guardan voz base y voz convertida.
4. Pulsa *Generar voz*. El resultado muestra ambos reproductores, permite exportar cada audio y queda en el historial. Los elementos del historial se pueden reabrir, eliminar (con o sin archivos) y reutilizar.

## Grabaciones

Reúne las grabaciones de micrófono (tiempo real), conversiones y audios TTS finales. Permite filtrar por origen, buscar, reproducir con onda, renombrar, exportar una copia, mostrar en el Explorador y eliminar (con confirmación y opción de borrar el archivo). Cada audio IA lleva la insignia **IA**.

## Historial de actividades

Registro cronológico de entrenamientos, datasets, conversiones, TTS, tiempo real, biblioteca, sincronización, configuración y sistema, con filtros por categoría y nivel (información, correcto, aviso, error). Se puede limpiar con confirmación.

## Sincronización con GitHub

Consulta [GITHUB_SYNC.md](GITHUB_SYNC.md).

## Configuración

- **Almacenamiento**: muestra la ruta, contadores y permite abrir la carpeta, backups o logs. *Cambiar carpeta* migra los datos (con confirmación y aviso de duración); la carpeta anterior se conserva.
- **Motor de IA**: modo de dispositivo, dispositivo efectivo, checklist de componentes, recursos faltantes y botón para reanalizar. Explica cómo instalar CUDA si se desea entrenar en NVIDIA.
- **Valores predeterminados**: entrenamiento (épocas, batch, frecuencia, dispositivo, checkpoints, workers, segmento) y TTS (motor, idioma, velocidad).
- **Aplicación y uso responsable**: versión, hardware, licencia, avisos de consentimiento y trazabilidad.
