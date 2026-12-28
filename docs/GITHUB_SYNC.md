# Sincronización con GitHub

## Qué hace

Par2 RVC mantiene una **cola persistente y secuencial** en SQLite. Cada archivo o exportación JSON que se va a sincronizar es un trabajo independiente que se procesa en orden, uno después de otro, con verificación de integridad y reintentos. La sincronización está desactivada por defecto; nada sale del equipo hasta que la activas, eliges categorías y encolas datos.

## Configuración recomendada

1. Crea un **repositorio privado** en GitHub (los modelos y audios pueden ser datos sensibles).
2. Crea un token de acceso personal:
   - *Fine-grained*: acceso limitado al repositorio, permiso **Contents: Read and write** (y capacidad de crear releases; en fine-grained, *Contents* cubre releases).
   - *Classic*: scope `repo` (y `workflow` si tu repo lo requiere).
3. En Par2 RVC → **GitHub**:
   - Cuenta/propietario, repositorio, rama (se crea desde la rama por defecto si no existe), etiqueta del release de datos y umbral de archivo grande (20 MB por defecto).
   - Activa *Sincronización con GitHub* y elige si quieres *Sincronización automática secuencial*.
   - Marca las categorías: Modelos, Audios, Textos TTS, Proyectos de entrenamiento, Configuración exportable.
   - Pega el token en *Guardar token*. Se almacena en el **Administrador de credenciales de Windows** mediante `keyring`. Alternativas detectadas automáticamente: variable de entorno `PAR2RVC_SYNC_TOKEN` (útil en CI), `gh auth token` si GitHub CLI está instalado, o Git Credential Manager (`git credential fill`, sin interacción).
   - Pulsa *Guardar configuración* y *Probar conexión*. La prueba muestra usuario, repositorio, visibilidad, permisos de escritura, si la rama existe y los scopes del token.
4. Pulsa *Encolar datos existentes* para preparar los archivos ya creados y, después, *Sincronizar ahora*. Con la sincronización automática activa, los cambios nuevos (modelos entrenados/importados, grabaciones, textos TTS, proyectos) se encolan y procesan solos.

## Categorías y qué se sube

| Categoría | Contenido | Destino |
|---|---|---|
| Modelos | `.pth` e índice FAISS `.index` | `par2rvc/models/<id>/…` o release si supera el umbral |
| Audios | Grabaciones de micrófono, conversiones y audios TTS finales | `par2rvc/audios/<id>/…` o release |
| Textos TTS | JSON con texto, motor, voz, parámetros, estado y marcas (sin rutas absolutas) | `par2rvc/texts/<id>.json` |
| Proyectos | JSON de cada entrenamiento (parámetros, dataset, estado, resultado) | `par2rvc/projects/<id>.json` |
| Configuración | Preferencias exportables sin credenciales, rutas locales ni dispositivos | `par2rvc/config/export.json` |

Nunca se suben: tokens, contraseñas, `bootstrap.json`, la base de datos SQLite, logs, archivos temporales, la cola ni datos de dispositivos.

## Estrategia para archivos grandes

- **≤ umbral**: se suben por la API de contenidos de GitHub (`PUT /repos/{owner}/{repo}/contents/{ruta}`) a la rama configurada. Antes se comprueba el SHA-256 local; después se verifica que el blob SHA-1 de Git coincide con el del archivo local.
- **> umbral**: se suben como recurso de un **GitHub Release** pre-release con la etiqueta configurada (`par2rvc-sync-assets` por defecto). El nombre del recurso es content-addressed: `<primeros 12 del SHA-256>-<nombre>`. Si ya existe con el mismo tamaño se reutiliza; si no, se sube y se verifica el tamaño devuelto. GitHub limita cada recurso a 2 GiB; los archivos mayores deben dividirse o no sincronizarse.
- **Manifiesto**: tras cada archivo se actualiza `par2rvc/manifest.json` en la rama con `storage` (`repo` o `release`), SHA-256, tamaño, SHA del blob o datos del recurso y fecha. Si la actualización del manifiesto falla, el trabajo se reintenta y la subida es idempotente.

## Proceso secuencial

1. Detectar un cambio (o *Encolar datos existentes*).
2. Registrar el trabajo en `sync_queue` con ruta local, ruta remota, SHA-256 y tamaño (deduplicado por ruta remota).
3. Identificar los archivos afectados.
4. Comprobar integridad local: existencia, tamaño y SHA-256 sin cambios desde el encolado.
5. Preparar la operación: asegurar rama/release y metadatos existentes.
6. Subir o actualizar el archivo.
7. Verificar el resultado remoto (blob SHA-1 / tamaño / relectura).
8. Registrar el éxito en `sync_history` y en el historial de actividades.
9. Actualizar el manifiesto y continuar con el siguiente trabajo.

Un único trabajador procesa la cola: el comando manual y el automático comparten un `try_lock`, por lo que nunca hay dos publicaciones simultáneas.

## Errores y reintentos

- **Reintentables**: red, timeouts, HTTP 5xx, 408, 429, 403 por rate limit/abuso. El trabajo vuelve a `pending` con espera progresiva `5 s · 2^(n-1)` (5, 10, 20… hasta 1 h) y máximo 6 intentos. La cola se detiene tras el fallo para no saturar la API y se reintenta más tarde.
- **Permanentes**: credenciales inválidas (401), permisos insuficientes (403 normal), validaciones 422, archivo local eliminado o modificado (integridad). El trabajo pasa a `failed` con el motivo; los demás trabajos pueden seguir procesándose.
- **Reintento manual**: *Reintentar fallidos* devuelve los fallidos a `pending` con contador a cero. *Limpiar completados* quita de la cola los `done` (el historial se conserva). Se puede quitar un trabajo no Running de la cola sin tocar el archivo local ni lo ya subido.
- **Recuperación tras cierre**: al arrancar, los trabajos que estaban `running` vuelven a `pending`.

## Verificación y pruebas

- Pruebas unitarias Rust: SHA-1 de blob Git, espera progresiva, validación de configuración, clasificación de errores y saneado de rutas.
- Prueba de integración real: se configura una rama de pruebas (`par2rvc-sync-test`) y una etiqueta de release de pruebas, se sube un archivo pequeño por la API de contenidos, un archivo grande por Releases (umbral bajo) y se verifica el manifiesto; al terminar se eliminan rama, release y etiqueta. Requiere `PAR2RVC_SYNC_TOKEN` con permisos sobre el repositorio de pruebas. El resultado de la última ejecución está en `PROJECT_STATUS.md`.

## Limitaciones conocidas

- No se sincronizan eliminaciones (borrar un modelo local no borra el remoto).
- No hay resolución de conflictos si otra persona modifica la misma rama/archivos a la vez; la API devolverá conflicto y el trabajo fallará o se reintentará.
- Los archivos grandes dependen del límite de 2 GiB por recurso de GitHub Releases.
