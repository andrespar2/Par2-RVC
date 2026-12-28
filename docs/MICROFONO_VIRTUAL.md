# Micrófono virtual y salida a otras aplicaciones

Par2 RVC **no crea por sí mismo un micrófono virtual** ni instala controladores de audio. Lo que hace es reproducir la voz convertida en el dispositivo de salida que elijas. Si ese dispositivo es la entrada de un cable de audio virtual (por ejemplo **VB-CABLE**), cualquier aplicación que escuche la salida del cable recibirá la voz convertida como si fuera un micrófono.

## Instalación manual de VB-CABLE (ejemplo)

1. Descarga VB-CABLE desde la web oficial de VB-Audio (`https://vb-audio.com/Cable/`). Es gratuito para uso personal; revisa sus términos.
2. Descomprime el ZIP, haz clic derecho en `VBCABLE_Setup_x64.exe` → *Ejecutar como administrador* e instala el controlador. Reinicia si el instalador lo pide.
3. En Windows aparecerán dos dispositivos:
   - **CABLE Input (VB-Audio Virtual Cable)**: es una *salida* de reproducción. Aquí es donde Par2 RVC envía el audio.
   - **CABLE Output (VB-Audio Virtual Cable)**: es una *entrada* de grabación (micrófono virtual). Aquí es donde las demás aplicaciones leen la voz convertida.
4. En Par2 RVC → *Conversión en tiempo real* → *Salida*, selecciona **CABLE Input (VB-Audio Virtual Cable)**. La interfaz lo marcará como `(virtual)` y mostrará un aviso.
5. En Discord, OBS, Zoom, Teams, un juego o una videollamada, elige **CABLE Output (VB-Audio Virtual Cable)** como micrófono/entrada de audio.
6. Si quieres escucharte mientras envías la voz al cable, activa en Windows *Escuchar este dispositivo* sobre CABLE Output (Panel de control → Sonido → Grabación → CABLE Output → Propiedades → Escuchar), o usa un mezclador como VoiceMeeter. No selecciones a la vez los altavoces como salida de Par2 RVC y esperes que el cable reciba audio: Par2 RVC envía la voz a un único dispositivo de salida.

> Alternativas: VoiceMeeter (VAIO), Virtual Audio Cable (VAC), Wave Link de Elgato, etc. Par2 RVC detecta por nombre los dispositivos que contengan «CABLE», «VB-Audio», «VoiceMeeter», «Virtual», «VAC», «Wave Link», «SoundWire» o «DroidCam» y los marca como virtuales.

## Latencia del cable virtual

El cable añade una pequeña latencia adicional (buffer del controlador). Para reducirla, en Windows → Sonido → Propiedades del dispositivo → *Opciones avanzadas* puedes bajar el formato de muestra (por ejemplo 48 kHz, 16 bits) y desactivar el *modo exclusivo* si da problemas.

## Qué no hace Par2 RVC

- No instala controladores silenciosamente ni elude las protecciones de Windows (UAC, firma de controladores).
- No afirma que exista un micrófono virtual si solo se está reproduciendo por los altavoces.
- Si no hay ningún dispositivo virtual instalado, la interfaz lo explica y sugiere instalar VB-CABLE manualmente; la conversión en tiempo real sigue funcionando hacia los altavoces o grabando a archivo.
