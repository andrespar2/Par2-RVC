# Solución de problemas — Par2 RVC 1.1.0-beta.1

**Desarrollado por: andrespar2**

## La aplicación no arranca o muestra «No se pudo iniciar la aplicación»

- Ejecuta `Par2-RVC.exe` desde la carpeta extraída completa del ZIP (debe existir `engines\` al lado).
- Comprueba que WebView2 Runtime está instalado (Windows 10/11 actualizado lo incluye; si no, instala *Microsoft Edge WebView2 Runtime*).
- Revisa permisos de escritura en `%LOCALAPPDATA%\Par2RVC` y en la carpeta de almacenamiento. Si `bootstrap.json` apunta a una carpeta inaccesible, la aplicación intenta volver a la carpeta predeterminada; como último recurso, renombra `%APPDATA%\Par2RVC\bootstrap.json` (se perderá la ubicación personalizada, no los datos). El archivo debe usar la clave `storage_root` (p. ej. `{"storage_root": "C:\\ruta\\almacen"}`) y guardarse en UTF-8 sin BOM; una clave incorrecta hace que la app use el almacén predeterminado.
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

- Usa el modo **Automático** (por defecto): elige bloque/contexto inicial según el dispositivo real (CPU 1200/500 ms, CUDA 250/750, DirectML 400/500) y los adapta con histéresis. Si la inferencia supera el tiempo real incluso con bloques grandes, muestra «Hardware insuficiente para tiempo real» y descarta audio obsoleto para no acumular latencia; no es un fallo de búfer.
- En **Manual** se respetan exactamente tus valores (bloque 100–2000 ms, crossfade, contexto); si el equipo no alcanza el tiempo real se avisa sin cambiarlos. En CPU lenta (como i5-6200U sin GPU) la inferencia tarda 2,5–3,9× el bloque: no es posible tiempo real; usa una GPU compatible o un modelo más ligero.
- El **VAD por energía** omite la inferencia en silencio (umbral −55 dBFS) y drena la cola una sola vez; el crossfade usa SOLA + vocoder de fase con fallback temporal.
- El **pitch automático** es opcional (desactivado por defecto): recomienda unos semitonos estables a partir de la F0 mediana de entrada y los bloquea una vez por sesión; el slider manual −24…+24 se conserva. El algoritmo F0 disponible es AstraF0 (RMVPE/FCPE no están incluidos).
- Los contadores de **cortes** son episodios de underrun; **descartes** separa bloques de entrada obsoletos (el worker iba lento) y de salida (no cabían en la cola). **Duplicados rechazados** debe ser 0: cada bloque con secuencia se procesa y entrega una sola vez. El panel «Diagnóstico detallado» muestra RTF, p50/p95, desglose por etapa y configuración usada.
- Si un dispositivo se desconecta, la sesión se detiene con un error; pulsa *Actualizar dispositivos* y vuelve a iniciar. Detener la sesión termina el worker y libera los hilos (puede mostrar `unfinishedThreads` solo como último recurso).

## Separación de pistas o reducción de ruido no disponible / falla

- Comprueba en la propia página con **Comprobar motor**. Los modelos incluidos en el paquete portable (`engines\audio_models`) deben existir; en desarrollo ejecuta `scripts\download_audio_models.ps1` (verifica SHA-256).
- **Demucs** usa CPU y un modelo real: 4 s de audio tardan ~30 s en calidad Rápida en un i5-6200U; audios largos requieren más tiempo y memoria. Si la tarea falla por memoria, reduce la duración o cierra otras aplicaciones; el error se muestra con el detalle del motor.
- **RNNoise** requiere el filtro `arnndn` del FFmpeg del runtime; si falta, reinstala el motor con `scripts\setup_engine.ps1` o usa el paquete portable.
- Solo se ejecuta una tarea pesada de audio a la vez: si hay entrenamiento, tiempo real o una conversión en curso, espera o deténla. Puedes cancelar una separación o reducción de ruido desde la propia página.

## No aparece «CABLE Input» o no se detecta micrófono virtual

- Instala VB-CABLE manualmente (requiere administrador) y reinicia si es necesario. Pulsa *Dispositivos* en la página de tiempo real.
- Par2 RVC no instala controladores ni crea un micrófono virtual propio. Consulta [MICROFONO_VIRTUAL.md](MICROFONO_VIRTUAL.md).

## TTS: «El TTS seleccionado no existe», no hay voces, SAPI falla o Piper no está disponible

- El error «El TTS seleccionado no existe» se corrigió en la rama de reparación: la selección guardada se reconcilia con el catálogo real y, si el motor/voz ya no existe, se muestra un aviso y se elige uno disponible (nunca en silencio). Un borrador con id huérfano se recupera creando uno nuevo al guardar o generar.
- Windows SAPI usa las voces instaladas en Windows (Configuración → Hora e idioma → Voz). El catálogo se cachea y se refresca con el botón **Actualizar voces**; muestra estado y motivo por motor (Listo, No instalado, Sin voces/modelos, Dependencias incompletas, Error de inicialización).
- Piper se instala con `piper-tts==1.9.2` en el runtime (incluido en el ZIP portable). Sus voces están en `engines\runtime\piper\voices`. Si faltan, ejecuta `setup_engine.ps1`. El backend valida motor y voz contra el catálogo real antes de generar.
- Las síntesis tienen tiempo máximo (SAPI 120 s, Piper 180 s); si se agota, el proceso se termina y el elemento queda como *Error* con el motivo. Si la app se cerró durante una generación, al reiniciar el elemento pasa a *Error* para no quedar bloqueado en «generando».

## Base de datos o archivos dañados

- Al iniciar se crea una copia en `backups/`. Para restaurar: cierra la aplicación, copia la copia deseada sobre `par2rvc.db` (elimina `par2rvc.db-wal` y `par2rvc.db-shm` si existen) y vuelve a abrir.
- Los modelos con SHA-256 incorrecto se marcan como corruptos y no se usan; vuelve a importarlos o expórtalos desde otra copia.
- Los archivos de activación dañados no afectan a los datos del usuario; se reparan desde el panel de administración.

## Dónde reportar

Incluye versión (`1.1.0-beta.1`), hardware (CPU/GPU/RAM), pasos, mensaje exacto y registros relevantes. **No adjuntes contraseñas, tokens, archivos de seguridad (`admin.dat`, `activation.dat`, `anchor.dat`) ni audios personales.**
