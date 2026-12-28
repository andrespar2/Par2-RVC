# Solución de problemas — Par2 RVC 1.0.0-beta.2

**Desarrollado por: andrespar2**

## La aplicación no arranca o muestra «No se pudo iniciar la aplicación»

- Ejecuta `Par2-RVC.exe` desde la carpeta extraída completa del ZIP (debe existir `engines\` al lado).
- Comprueba que WebView2 Runtime está instalado (Windows 10/11 actualizado lo incluye; si no, instala *Microsoft Edge WebView2 Runtime*).
- Revisa permisos de escritura en `%LOCALAPPDATA%\Par2RVC` y en la carpeta de almacenamiento. Si `bootstrap.json` apunta a una carpeta inaccesible, la aplicación intenta volver a la carpeta predeterminada; como último recurso, renombra `%APPDATA%\Par2RVC\bootstrap.json` (se perderá la ubicación personalizada, no los datos).
- Los registros del motor y del tiempo real están en la carpeta de almacenamiento (`logs\`).

## La aplicación muestra la pantalla de activación o «La activación ha vencido»

- Es el comportamiento esperado si el producto no está activado, venció o fue desactivado. **Los datos no se borran.**
- Abre el panel de administración con `Ctrl+Alt+Shift+A` (o triple clic en la versión/Acerca de, o el enlace discreto «Acceso de administrador» de la pantalla de activación), inicia sesión y pulsa **Activar/Renovar** con la duración deseada.
- Si es la primera vez, inicializa el administrador local: usuario y contraseña (mínimo 10 caracteres) definidos por el propietario. No se guardan en texto plano ni se restablecen automáticamente.
- Tras 5 intentos fallidos el acceso se bloquea 300 s. Espera o reinicia la app tras ese tiempo.
- Si aparece «Datos de activación dañados» o «Fecha del sistema incorrecta»: ajusta la fecha/hora de Windows si procede y, como administrador, establece una activación nueva para reparar el estado (crea una revisión nueva). No borres manualmente la carpeta de seguridad salvo indicación del propietario.
- Si copiaste los archivos de `%LOCALAPPDATA%\Par2RVC\security` a otro usuario de Windows, DPAPI no puede descifrarlos: se muestran como dañados; el administrador local debe activar de nuevo en ese usuario.
- **La activación offline no es inviolable**: protege frente a manipulación casual (cifrado DPAPI, revisión y ancla de tiempo), no frente a un atacante con control total del ejecutable, del reloj o de la cuenta de Windows.

## El motor aparece como «Motor no disponible» o «Motor incompleto»

- Pulsa *Reanalizar motor* en Inicio o Configuración. La sonda inicial no inicializa DirectML para arrancar rápido; el refresco manual sí lo sondea.
- Si faltan recursos, ejecuta `powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1` (en desarrollo) o vuelve a extraer el ZIP portable completo.
- Si el paquete portable se movió sin su carpeta `engines`, el motor no se encuentra: mantén la estructura de carpetas.
- Si la sonda agota su tiempo máximo (180 s), la app muestra el error y mata el proceso; no queda Python colgado.

## La sonda tarda, DirectML falla o «Forzar GPU» da error

- DirectML es experimental: en una prueba real con Intel HD 520 pasó la sonda básica pero falló en una convolución del sintetizador (`RuntimeError: unknown error`).
- El modo **Automático** no usa DirectML: emplea CUDA si el motor la expone y, si no, CPU. Si elegiste *Forzar GPU* y falla, cambia a *Automático* o *Forzar CPU* en Configuración → Motor de IA.
- El entrenamiento nunca usa DirectML: usa CUDA si está disponible o CPU.

## El entrenamiento es muy lento, el progreso parece detenido o se interrumpe

- En CPU el entrenamiento es mucho más lento; en un i5-6200U un batch puede tardar minutos. Usa pocos clips, batch grande respecto al número de muestras, 40 kHz, segmento corto y pocas épocas para pruebas.
- El progreso es real: muestra época actual/total, porcentaje por fases y pérdidas en cuanto el motor completa batches. El ETA solo aparece cuando hay avance real suficiente; «Calculando…» al inicio es normal. El 100 % solo se muestra al completar y exportar el modelo.
- El registro en vivo (`training\<id>\worker.log`) muestra etapas y checkpoints. Si la app se cerró durante el entrenamiento, al reiniciar el trabajo queda «Interrumpido» y puede reanudarse desde el último checkpoint.
- Cancelar detiene el árbol de procesos del worker y conserva dataset/checkpoints. Si el worker no responde a la cancelación cooperativa, el respaldo acotado de Rust lo termina.
- Si falta memoria, reduce batch, desactiva el caché en GPU y usa menos workers.

## «El motor RVC falló (código …)» al convertir o entrenar

- Modelo corrupto o incompatible: verifica la integridad en Biblioteca; si el SHA-256 no coincide, reimporta el modelo.
- Índice ausente con índice de búsqueda > 0: baja el índice a 0 o importa el `.index` correspondiente.
- Revisa las últimas líneas del registro de entrenamiento o del historial; los errores incluyen la cola de stderr del motor.
- Si el error menciona `Parent directory assets/weights does not exist`, ejecuta `setup_engine.ps1` (crea las carpetas de trabajo).
- Los procesos de conversión tienen tiempo máximo de 30 minutos; si se supera, se termina el árbol y se informa del error.

## Tiempo real: cortes, latencia alta o «la inferencia es más lenta que el bloque»

- Es la limitación esperable en CPU. Aumenta el tamaño de bloque a 600–1200 ms, reduce el contexto extra (1500 ms), usa un modelo más ligero y cierra aplicaciones que consuman CPU/RAM.
- Si tienes GPU, selecciona modo Automático/GPU en Configuración, usa bloques de 160–250 ms y verifica el dispositivo.
- Los contadores de underruns/overruns indican si el problema es de reproducción o captura.
- Si un dispositivo se desconecta, la sesión se detiene con un error; pulsa *Actualizar dispositivos* y vuelve a iniciar. Detener la sesión termina el worker y libera los hilos (puede mostrar `unfinishedThreads` solo como último recurso).

## No aparece «CABLE Input» o no se detecta micrófono virtual

- Instala VB-CABLE manualmente (requiere administrador) y reinicia si es necesario. Pulsa *Dispositivos* en la página de tiempo real.
- Par2 RVC no instala controladores ni crea un micrófono virtual propio. Consulta [MICROFONO_VIRTUAL.md](MICROFONO_VIRTUAL.md).

## TTS: no hay voces, SAPI falla o Piper no está disponible

- Windows SAPI usa las voces instaladas en Windows (Configuración → Hora e idioma → Voz). Las voces se consultan una vez por ejecución con PowerShell `-NoProfile -NonInteractive` y tiempo máximo de 30 s; si falla, la app sigue funcionando sin SAPI.
- Piper se instala con `piper-tts==1.9.2` en el runtime (incluido en el ZIP portable). Sus voces están en `engines\runtime\piper\voices`. Si faltan, ejecuta `setup_engine.ps1`.
- Las síntesis tienen tiempo máximo (SAPI 120 s, Piper 180 s); si se agota, el proceso se termina y el elemento queda como *Error* con el motivo.

## Base de datos o archivos dañados

- Al iniciar se crea una copia en `backups/`. Para restaurar: cierra la aplicación, copia la copia deseada sobre `par2rvc.db` (elimina `par2rvc.db-wal` y `par2rvc.db-shm` si existen) y vuelve a abrir.
- Los modelos con SHA-256 incorrecto se marcan como corruptos y no se usan; vuelve a importarlos o expórtalos desde otra copia.
- Los archivos de activación dañados no afectan a los datos del usuario; se reparan desde el panel de administración.

## Dónde reportar

Incluye versión (`1.0.0-beta.2`), hardware (CPU/GPU/RAM), pasos, mensaje exacto y registros relevantes. **No adjuntes contraseñas, tokens, archivos de seguridad (`admin.dat`, `activation.dat`, `anchor.dat`) ni audios personales.**
