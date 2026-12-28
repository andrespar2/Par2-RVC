# Guía de uso — Par2 RVC 1.0.0-beta.3

**Desarrollado por: andrespar2**

Par2 RVC funciona en local y sin conexión. Los modelos, datasets, grabaciones y textos se guardan en la carpeta de almacenamiento (por defecto `%LOCALAPPDATA%\Par2RVC\data`). La aplicación no sincroniza datos con GitHub ni con servicios externos.

## Primer inicio: activación y administración

En un equipo nuevo la aplicación muestra la pantalla **Producto no activado**. Las funciones principales permanecen bloqueadas hasta que el administrador local active el producto.

1. Abre el panel de administración de forma discreta con **`Ctrl+Alt+Shift+A`** o con **triple clic** en la versión de la barra lateral / en la versión de Configuración → Acerca de. También hay un enlace discreto «Acceso de administrador» en la pantalla de activación.
2. **Primera vez:** el panel pide inicializar el administrador local. Introduce el usuario y la contraseña del propietario (mínimo 10 caracteres, repetida). Las credenciales se guardan únicamente en este equipo como hash Argon2id con sal aleatoria, cifrado con DPAPI; nunca se muestran ni se registran en logs. No se restablecen automáticamente al actualizar.
3. Elige una duración (7, 15, 30, 60, 90, 180, 365 días o un entero personalizado entre 1 y 3650) y pulsa **Activar**. La fecha de vencimiento se calcula desde el momento actual.
4. Cierra el panel. La aplicación queda disponible durante el periodo activado.

El panel permite además:

- **Renovar** (reinicia el periodo desde ahora), **desactivar** (bloquea las funciones protegidas y conserva los datos) y consultar estado, fecha de activación, vencimiento y tiempo restante.
- **Cambiar la contraseña** del administrador.
- Ver la **lista de procesos secundarios** registrados en la sesión (nombre, función, PID, estado, fechas, código de salida y error).
- **Cerrar sesión**; la sesión caduca sola a los 30 minutos de inactividad o al cerrar la aplicación.

**Seguridad de acceso:** tras 5 intentos fallidos el inicio de sesión se bloquea durante 5 minutos. Si los datos de activación se dañan o se detecta un retroceso importante de la fecha del sistema, la aplicación muestra un error de activación sin borrar la información del usuario; solo el administrador puede repararlo activando de nuevo (se crea una revisión nueva). La activación es offline y disuade la manipulación casual, pero **no es una protección inviolable** frente a control del ejecutable, del reloj o de la cuenta de Windows.

**Al vencer o desactivarse:** aparece la pantalla «La activación ha vencido» / «Activación desactivada». Los modelos, audios, datasets, grabaciones y proyectos siguen en disco y en la base de datos; al renovar vuelven a estar disponibles.

## Inicio

Muestra el estado del motor de IA, hardware (CPU, RAM, GPU detectada), checklist de componentes, accesos rápidos y actividad reciente. La sonda del motor se ejecuta en segundo plano con tiempo máximo; la sonda inicial no inicializa DirectML (experimental). El botón **Reanalizar motor** de Configuración sí lo sondea.

## Entrenamiento

1. **Dataset:** escribe un nombre (opcional) y pulsa **Importar archivos** o **Importar carpeta**. Marca antes la confirmación de derechos y consentimiento. Los audios compatibles se normalizan a WAV mono 44.1 kHz con loudness -18 LUFS; los rechazados se listan con su motivo (duración insuficiente, archivo inválido, etc.).
2. **Configuración:** elige personaje existente o crea uno nuevo, épocas (1–1200), batch (1–64), frecuencia (40/48 kHz), dispositivo (Auto/CPU/GPU NVIDIA si hay CUDA), frecuencia de guardado de checkpoints, segmento (0.5–30 s) y procesos de preprocesado (1–8).
3. Pulsa **Iniciar entrenamiento**. El trabajo corre en segundo plano y puedes navegar por otras secciones.
4. **Progreso real:** la tarjeta del trabajo muestra porcentaje general, época actual/total, tiempo transcurrido, ETA (solo cuando hay avance real suficiente), pérdidas reales del motor y una tarjeta por fase:
   - Preparación del dataset (audio)
   - Extracción de pitch (AstraF0)
   - Extracción de características (HuBERT)
   - Lista de entrenamiento y configuración
   - Entrenamiento (avance por época y batch)
   - Generación del modelo de inferencia
   - Índice FAISS
   - Verificación de artefactos

   Mientras el trabajo está activo el porcentaje nunca llega a 100 %; el 100 % aparece al exportar y validar el modelo. El ETA no se calcula con temporizadores: usa la fracción real completada y puede mostrarse como «Calculando…» al inicio de cada etapa.
5. **Checkpoints:** se guardan según la frecuencia elegida (el log «Registro en vivo» indica «Checkpoint guardado: época …»). Con «Conservar solo el último par G/D» se reutiliza el checkpoint más reciente al reanudar.
6. **Pausar / Reanudar:** la pausa suspende los procesos hijos del worker; reanudar los reanuda.
7. **Cancelar:** detiene el árbol de procesos de forma segura (Job Objects + respaldo en Rust), conserva dataset y checkpoints y deja el trabajo en estado «Cancelado», reanudable.
8. **Reanudar:** los trabajos cancelados, fallidos o interrumpidos (cierre inesperado de la app) pueden reanudarse. El motor carga el último checkpoint y continúa desde la época siguiente. Si el checkpoint ya cubría todas las épocas, se reconstruye el modelo de inferencia desde el checkpoint.
9. Al completarse, el modelo se valida, se copia a la biblioteca y queda activo en el personaje; el historial conserva el registro.

## Biblioteca

- **Importar modelo:** selecciona `.pth` (y opcionalmente `.index`), asigna personaje/nombre. El modelo se valida con PyTorch/FAISS; si no es válido no se añade.
- **Detalles:** pestañas de información, parámetros, dataset/checkpoints, integridad (SHA-256) y acciones.
- **Exportar:** ZIP de modelo o de personaje completo (con checkpoints si se elige) y copia segura.
- **Eliminar / duplicar / avatar / modelo activo:** con confirmación; borrar el modelo no borra grabaciones ya generadas.

## Tiempo real

1. Selecciona modelo, micrófono de entrada, salida (altavoces o dispositivo virtual), pitch, índice, protección de consonantes, mezcla RMS, volumen, tamaño de bloque, crossfade y contexto extra.
2. Activa **Monitorizar** y/o **Grabar el audio convertido** (al menos una) y pulsa **Iniciar conversión en tiempo real**.
3. El worker RVC se inicia como proceso registrado; al detener se envía la orden de parada, se espera de forma acotada, se termina el árbol si es necesario y se guarda la grabación (si estaba activa) en Grabaciones.
4. En CPU la inferencia puede ser más lenta que el tiempo real en equipos modestos; se muestran latencia, cortes/desbordes y el aviso correspondiente. Para enrutar la voz a otras aplicaciones se necesita un cable virtual externo (ver `MICROFONO_VIRTUAL.md`); Par2 RVC no instala controladores.

## Conversión de grabaciones

Arrastra o selecciona archivos/carpetas, elige modelo y parámetros, formato de salida (WAV/MP3/FLAC) y carpeta destino opcional. Cada archivo se convierte en un proceso Python con tiempo máximo; el resultado se registra en Grabaciones y Conversión guarda el historial. Los audios generados se marcan como IA en la interfaz, base de datos y metadatos del archivo. El original no se modifica.

## Texto a voz

- Escribe el texto (autoguardado como borrador), elige motor (Windows SAPI o Piper), voz, velocidad, formato y opcionalmente un modelo RVC con su pitch/índice.
- **Generar** crea la voz base y, si hay modelo RVC, la convierte en una segunda etapa. La voz base y el resultado quedan en el historial TTS y en Grabaciones.
- Las voces SAPI se detectan una vez por ejecución (con caché) mediante PowerShell con `-NoProfile -NonInteractive` y tiempo máximo; Piper usa el runtime Python y voces ONNX locales.

## Grabaciones e historial

- **Grabaciones:** filtra/busca audios de micrófono, conversión y TTS; reproduce con forma de onda, renombra, exporta o elimina (con confirmación). Los audios generados por IA llevan la marca **IA**.
- **Historial:** registra actividad de entrenamiento, datasets, conversión, TTS, tiempo real, grabaciones, biblioteca, administración, configuración y sistema; filtros por categoría/nivel y limpieza con confirmación.

## Configuración

- **Carpeta principal de almacenamiento:** muestra la ruta y permite migrarla copiando todos los datos (con checkpoint WAL) y conservando la anterior como respaldo. Requiere detener tiempo real y entrenamientos.
- **Motor de IA:** modo Auto (CUDA si existe, si no CPU), Forzar CPU o Forzar GPU (CUDA o DirectML experimental; error si no hay). La tarjeta muestra dispositivo efectivo, versión de Python/PyTorch, ruta del motor, checklist de recursos y salida de diagnóstico. **Reanalizar motor** relanza la sonda con DirectML.
- **Valores predeterminados:** entrenamiento (épocas, batch, frecuencia, dispositivo, checkpoints, workers, segmento) y TTS (motor, idioma, velocidad).
- **Acerca de:** versión, sistema, hardware, almacenamiento, licencias, crédito **Desarrollado por: andrespar2**, avisos de uso responsable y límites de la activación offline.

## Solución rápida de problemas

- Si el motor no está disponible, revisa la checklist de Configuración y ejecuta `scripts\setup_engine.ps1` o usa el paquete portable completo.
- Si un trabajo queda «Interrumpido» tras cerrar la app, pulsa **Reanudar** en Entrenamiento.
- Si la activación vence o se desactiva, abre el panel de administración y renueva; los datos no se pierden.
- Más detalles en [SOLUCION_PROBLEMAS.md](SOLUCION_PROBLEMAS.md) y [PRUEBAS.md](PRUEBAS.md).

**Desarrollado por: andrespar2**
