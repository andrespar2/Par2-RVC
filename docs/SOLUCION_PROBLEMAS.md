# Solución de problemas

## La aplicación no arranca o muestra «No se pudo iniciar la aplicación»

- Ejecuta `Par2-RVC.exe` desde la carpeta extraída completa del ZIP (debe existir `engines\` al lado).
- Comprueba que WebView2 Runtime está instalado (Windows 10/11 actualizado lo incluye; si no, instala *Microsoft Edge WebView2 Runtime*).
- Revisa permisos de escritura en `%LOCALAPPDATA%\Par2RVC` y en la carpeta de almacenamiento. Si `bootstrap.json` apunta a una carpeta inaccesible, la aplicación intenta volver a la carpeta predeterminada; como último recurso, renombra `%APPDATA%\Par2RVC\bootstrap.json` (se perderá la ubicación personalizada, no los datos).
- Los registros del motor y del tiempo real están en la carpeta de almacenamiento (`logs\`).

## El motor aparece como «Motor no disponible» o «Motor incompleto»

- Pulsa *Reanalizar motor* en Inicio o Configuración. La primera sonda con DirectML puede tardar hasta un minuto.
- Si faltan recursos, ejecuta `powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1` (en desarrollo) o vuelve a extraer el ZIP portable completo.
- Si el paquete portable se movió sin su carpeta `engines`, el motor no se encuentra: mantén la estructura de carpetas.

## La sonda tarda mucho, DirectML falla o «Forzar GPU» da error

- DirectML inicializa DirectX 12 en la primera ejecución; en GPUs integradas antiguas puede tardar o no soportar alguna operación del modelo. En una prueba real con Intel HD 520, DirectML pasó la sonda básica pero falló en una convolución del sintetizador (`RuntimeError: unknown error`).
- Por eso el modo **Automático** no usa DirectML: emplea CUDA si el motor la expone y, si no, CPU. Si elegiste *Forzar GPU* y falla, cambia a *Automático* o *Forzar CPU* en Configuración → Motor de IA.
- El entrenamiento nunca usa DirectML: usa CUDA si está disponible o CPU (el modo CPU oculta CUDA a los procesos de entrenamiento).

## El entrenamiento es muy lento o se queda en «Entrenando…»

- En CPU (sin NVIDIA CUDA) el entrenamiento es órdenes de magnitud más lento. En un i5-6200U de 2 núcleos, una época con 12 clips de ~3,7 s puede tardar ~30 minutos. Usa pocas épocas, batch 1–2 y 40 kHz para pruebas; para producción usa una GPU NVIDIA con CUDA.
- El registro en vivo muestra la etapa; si aparece «Entrenando: época N de M» está avanzando. Si no hay cambios durante mucho tiempo, revisa el Administrador de tareas (CPU/RAM) y el archivo `training\<id>\worker.log`.
- Si falta memoria, reduce batch, desactiva el caché en GPU y usa menos workers.

## «El motor RVC falló (código …)» al convertir o al entrenar

- Modelo corrupto o incompatible: verifica la integridad en Biblioteca. Si el SHA-256 no coincide, reimporta el modelo.
- Índice ausente con índice de búsqueda > 0: baja el índice a 0 o importa el `.index` correspondiente.
- Revisa las últimas líneas del registro de entrenamiento o del historial de actividades; los mensajes de error incluyen la cola de stderr del motor.
- Si el error menciona `Parent directory assets/weights does not exist`, ejecuta `setup_engine.ps1` (crea las carpetas de trabajo) o crea manualmente `engines\rvc\assets\weights` y `assets\indices`.

## Tiempo real: cortes, latencia alta o «la inferencia es más lenta que el bloque»

- Es la limitación esperable en CPU. Aumenta el tamaño de bloque a 600–1200 ms, reduce el contexto extra (por ejemplo 1500 ms), usa un modelo más ligero y cierra aplicaciones que consuman CPU/RAM.
- Si tienes GPU, selecciona modo Automático/GPU en Configuración, usa bloques de 160–250 ms y verifica en el monitor que el dispositivo sea CUDA o DirectML.
- Los contadores de underruns/overruns indican si el problema es de reproducción o de captura. Un `overrun` de captura puede deberse a un micrófono con frecuencia/estabilidad problemática.
- Si un dispositivo se desconecta, la sesión se detiene con un error; pulsa *Actualizar dispositivos* y vuelve a iniciar.

## No aparece «CABLE Input» o no se detecta micrófono virtual

- Instala VB-CABLE manualmente (requiere administrador) y reinicia si es necesario. Pulsa *Dispositivos* en la página de tiempo real.
- Par2 RVC no instala controladores ni crea un micrófono virtual propio. Consulta [MICROFONO_VIRTUAL.md](MICROFONO_VIRTUAL.md).

## TTS: no hay voces o Piper no está disponible

- Windows SAPI usa las voces instaladas en Windows (Configuración → Hora e idioma → Voz). Si no hay voces en español, instala el paquete de voz correspondiente.
- Piper se instala con `piper-tts==1.9.2` en el runtime (ya incluido en el ZIP portable). Sus voces están en `engines\runtime\piper\voices`. Si faltan, ejecuta `setup_engine.ps1`.
- La voz base y el audio convertido se guardan aunque cierres la aplicación; si una generación falla, el elemento queda como *Error* con el motivo y puedes reintentarlo.

## GitHub: 401, 403, 404 o conflictos

- 401: token inválido o caducado; guarda uno nuevo. Si usas Git Credential Manager puede estar aportando credenciales distintas; elimina el token guardado y revisa el origen mostrado.
- 403 sin rate limit: el token no tiene permiso de escritura (Contents) sobre el repositorio. 403 con «rate limit»: se reintenta automáticamente con espera progresiva.
- 404 en el repositorio: propietario/repositorio incorrectos o el token no tiene acceso (repositorio privado).
- 409/422 en contenidos: la rama cambió durante la subida; el cliente reintenta leyendo el SHA actual. Si persiste, otro proceso está modificando el mismo archivo.
- Archivos > 2 GiB no se pueden adjuntar como recurso de release; divide el archivo o reduce su tamaño.

## Base de datos o archivos dañados

- Al iniciar se crea una copia en `backups/`. Para restaurar: cierra la aplicación, copia la copia deseada sobre `par2rvc.db` (elimina `par2rvc.db-wal` y `par2rvc.db-shm` si existen) y vuelve a abrir.
- Los modelos con SHA-256 incorrecto se marcan como corruptos y no se usan; vuelve a importarlos o expórtalos desde otra copia.

## Dónde reportar

Incluye versión, hardware (CPU/GPU/RAM), pasos, mensaje exacto y registros relevantes. No adjuntes tokens ni audios personales.
