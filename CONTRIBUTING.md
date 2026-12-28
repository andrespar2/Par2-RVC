# Contribuir a Par2 RVC

Gracias por querer mejorar Par2 RVC. El proyecto se desarrolla en español y da la bienvenida a contribuciones de código, documentación, traducciones y pruebas.

## Entorno de desarrollo

1. Instala Rust estable (`rustup`), Node.js 20+ (probado con 24), Python 3.11+ con `uv`, Git, Git LFS y las Build Tools de Visual Studio con el SDK de Windows 10/11.
2. Prepara el motor de IA: `powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1`.
3. Instala dependencias del frontend: `npm install`.
4. Desarrollo: `npm run tauri dev` (o `npm run dev` + `cargo run --features custom-protocol --manifest-path src-tauri\Cargo.toml`).

## Antes de enviar un Pull Request

- `cargo fmt --manifest-path src-tauri\Cargo.toml -- --check`
- `cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings` (o al menos sin errores nuevos)
- `cargo test --manifest-path src-tauri\Cargo.toml`
- `npm run build` (TypeScript + Vite)
- `npm test` (pruebas de lógica del frontend)
- Pruebas del motor: `engines\runtime\python\python.exe -m unittest discover -s engines\worker\tests -v`.
- Si tocas audio, entrenamiento, conversión, procesos o administración/activación, describe en el PR la prueba real ejecutada (no basta con mocks). Las pruebas E2E deben usar `PAR2RVC_SECURITY_DIR` y almacenamiento temporales para no tocar los datos ni la seguridad reales del equipo.

## Estilo

- Rust: `rustfmt`, módulos pequeños, errores en español comprensibles para el usuario, sin `unwrap()` en rutas de producción cuando sea evitable.
- TypeScript/React: componentes funcionales, tipos estrictos, estilos con las variables de `src/styles.css`, textos en español.
- Python de los workers: protocolo claro por stdout (`PAR2_EVENT`/`PAR2_JSON`; el motor emite `PAR2_PROGRESS` y el worker lo traduce) o TCP, sin mezclar logs con el protocolo, sin simular etapas de IA y sin `taskkill` ni lecturas bloqueantes de stdin que retengan el GIL durante importaciones pesadas en Windows.
- Procesos: todo proceso externo pasa por `process.rs` (registro, timeout cuando aplique, captura de salidas y cierre de árbol). PowerShell solo para SAPI con `-NoProfile -NonInteractive` y tiempo máximo.
- Documenta cualquier dependencia externa nueva y su licencia.

## Seguridad y uso responsable

- No incluyas tokens, credenciales, contraseñas del administrador (ni reales ni de ejemplo), archivos `admin.dat`/`activation.dat`/`anchor.dat`, modelos de voz de terceros sin permiso ni audios personales en el repositorio, documentación, logs o artefactos.
- No añadas funciones orientadas a suplantación, fraude o engaño.
- Los archivos grandes van a Git LFS o a GitHub Releases; no los confirmes directamente en Git.

## Reportar errores

Incluye versión de Par2 RVC, sistema operativo, CPU/GPU, pasos para reproducir, mensaje de error y, si es posible, las últimas líneas del registro correspondiente (`training\<id>\worker.log`, `logs\realtime-*.log` o la actividad de la sección Historial).
