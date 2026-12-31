# Construye el paquete portable de Par2 RVC para Windows x64.
# Uso: powershell -ExecutionPolicy Bypass -File scripts\build_portable.ps1 [-Version 1.1.0-beta.1] [-SkipBuild] [-SkipZip] [-CompressionLevel 1]
param(
    [string]$Version = "1.1.0-beta.1",
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$SkipBuild,
    [switch]$SkipZip,
    [int]$CompressionLevel = 1
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$name = "Par2-RVC-Portable-$Version"
$stageRoot = Join-Path $Root "portable"
$stage = Join-Path $stageRoot $name
$releaseDir = Join-Path $Root "release"
$exe = Join-Path $Root "src-tauri\target\release\par2-rvc.exe"
$rvcSrc = Join-Path $Root "engines\rvc"
$rvcDst = Join-Path $stage "engines\rvc"
$rtSrc = Join-Path $Root "engines\runtime"
$rtDst = Join-Path $stage "engines\runtime"

if (-not $SkipBuild) {
    Write-Host "[1/5] Compilando frontend (npm run build)..."
    Push-Location $Root
    & npm run build
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "Fallo npm run build" }
    Write-Host "[2/5] Compilando Rust release..."
    & cargo build --release --features custom-protocol --manifest-path (Join-Path $Root "src-tauri\Cargo.toml")
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "Fallo cargo build --release" }
    Pop-Location
} else {
    Write-Host "[1-2/5] Compilacion omitida (-SkipBuild)"
}
if (-not (Test-Path $exe)) { throw "No existe $exe. Compila primero." }

Write-Host "[3/5] Preparando $stage..."
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage, $releaseDir | Out-Null

# Ejecutable y documentacion
Copy-Item $exe (Join-Path $stage "Par2-RVC.exe") -Force
foreach ($f in @("README.md", "LICENSE", "CONTRIBUTING.md", "PROJECT_STATUS.md", "CHANGELOG.md")) {
    $src = Join-Path $Root $f
    if (Test-Path $src) { Copy-Item $src (Join-Path $stage $f) -Force }
}
if (Test-Path (Join-Path $Root "docs")) { Copy-Item (Join-Path $Root "docs") (Join-Path $stage "docs") -Recurse -Force }

# Motor RVC: codigo + pesos imprescindibles + muestras mute (sin experimentos ni modelos de prueba)
foreach ($d in @("configs", "i18n", "infer", "tools", "train")) {
    $dst = Join-Path $rvcDst $d
    New-Item -ItemType Directory -Force -Path $dst | Out-Null
    robocopy (Join-Path $rvcSrc $d) $dst /E /XD "__pycache__" /XF "*.pyc" /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy fallo copiando $d" }
}
foreach ($f in @("LICENSE")) { if (Test-Path (Join-Path $rvcSrc $f)) { Copy-Item (Join-Path $rvcSrc $f) (Join-Path $rvcDst $f) -Force } }
New-Item -ItemType Directory -Force -Path (Join-Path $rvcDst "assets\hubert_base"), (Join-Path $rvcDst "assets\pretrained_v2"), (Join-Path $rvcDst "assets\weights"), (Join-Path $rvcDst "assets\indices"), (Join-Path $rvcDst "logs") | Out-Null
robocopy (Join-Path $rvcSrc "assets\hubert_base") (Join-Path $rvcDst "assets\hubert_base") /E /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy fallo copiando hubert_base" }
Copy-Item (Join-Path $rvcSrc "assets\astraf0.pt") (Join-Path $rvcDst "assets\astraf0.pt") -Force
foreach ($w in @("f0G40k.pth", "f0D40k.pth", "f0G48k.pth", "f0D48k.pth")) {
    $srcW = Join-Path $rvcSrc "assets\pretrained_v2\$w"
    if (-not (Test-Path $srcW)) { throw "Falta el peso preentrenado $srcW. Ejecuta scripts\setup_engine.ps1." }
    Copy-Item $srcW (Join-Path $rvcDst "assets\pretrained_v2\$w") -Force
}
# Muestras de silencio oficiales (subconjunto necesario de logs/mute)
foreach ($sub in @("0_gt_wavs", "1_16k_wavs", "2a_f0", "2b-f0nsf", "3_feature256", "3_feature768")) {
    $srcM = Join-Path $rvcSrc "logs\mute\$sub"
    if (Test-Path $srcM) {
        $dstM = Join-Path $rvcDst "logs\mute\$sub"
        New-Item -ItemType Directory -Force -Path $dstM | Out-Null
        Copy-Item (Join-Path $srcM "*") $dstM -Force
    }
}

# Modelos de motores de audio abiertos (Demucs y RNNoise): obligatorios para separacion y ruido.
$audioModelsSrc = Join-Path $Root "engines\audio_models"
$audioModelsDst = Join-Path $stage "engines\audio_models"
foreach ($rel in @("demucs\955717e8-8726e21a.th", "demucs\5c90dfd2-34c22ccb.th", "demucs\htdemucs.yaml", "demucs\htdemucs_6s.yaml", "rnnoise\bd.rnnn", "manifest.json")) {
    $srcModel = Join-Path $audioModelsSrc $rel
    if (-not (Test-Path $srcModel)) {
        throw "Falta el modelo de audio engines\audio_models\$rel. Ejecuta scripts\download_audio_models.ps1 antes de empaquetar."
    }
}
New-Item -ItemType Directory -Force -Path $audioModelsDst | Out-Null
robocopy $audioModelsSrc $audioModelsDst /E /XD "__pycache__" /XF "*.part" /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy fallo copiando engines/audio_models" }

# Workers propios y requisitos
$workerDst = Join-Path $stage "engines\worker"
New-Item -ItemType Directory -Force -Path $workerDst | Out-Null
Copy-Item (Join-Path $Root "engines\worker\*.py") $workerDst -Force
Copy-Item (Join-Path $Root "engines\worker\*.ps1") $workerDst -Force
# Avisos de licencias de terceros (p. ej. Applio MIT usado como referencia en tiempo real).
if (Test-Path (Join-Path $Root "engines\worker\THIRD_PARTY_NOTICES.md")) { Copy-Item (Join-Path $Root "engines\worker\THIRD_PARTY_NOTICES.md") $workerDst -Force }
Copy-Item (Join-Path $Root "engines\worker\*.md") $workerDst -Force
if (Test-Path (Join-Path $Root "engines\worker\tests")) { Copy-Item (Join-Path $Root "engines\worker\tests") (Join-Path $workerDst "tests") -Recurse -Force }
Copy-Item (Join-Path $Root "engines\requirements-engine.txt") (Join-Path $stage "engines\requirements-engine.txt") -Force

# Runtime Python (sin caches) + ffmpeg/ffprobe + voces Piper
Write-Host "[4/5] Copiando runtime Python y utilidades (puede tardar)..."
$pyDst = Join-Path $rtDst "python"
robocopy (Join-Path $rtSrc "python") $pyDst /E /XD "__pycache__" /XF "*.pyc" /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy fallo copiando el runtime Python" }
# El runtime no necesita cabeceras ni librerias de enlace de PyTorch (solo DLLs y Python).
$torchDst = Join-Path $pyDst "Lib\site-packages\torch"
foreach ($unneeded in @("include", "share")) {
    $p = Join-Path $torchDst $unneeded
    if (Test-Path $p) { Remove-Item $p -Recurse -Force }
}
Get-ChildItem (Join-Path $torchDst "lib") -Filter "*.lib" -File -ErrorAction SilentlyContinue | Remove-Item -Force
Get-ChildItem $pyDst -Recurse -Directory -Filter "__pycache__" -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
# Auditoria de peso: pip/wheel y baterias de tests de terceros no se usan en tiempo de ejecucion.
$sitePkgs = Join-Path $pyDst "Lib\site-packages"
foreach ($pkg in @("pip", "wheel")) {
    $p = Join-Path $sitePkgs $pkg
    if (Test-Path $p) { Remove-Item $p -Recurse -Force }
}
Get-ChildItem $sitePkgs -Recurse -Directory -Filter "tests" -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path (Join-Path $rtDst "bin"), (Join-Path $rtDst "piper\voices") | Out-Null
foreach ($b in @("ffmpeg.exe", "ffprobe.exe")) {
    $srcB = Join-Path $rtSrc "bin\$b"
    if (-not (Test-Path $srcB)) { throw "Falta $srcB" }
    Copy-Item $srcB (Join-Path $rtDst "bin\$b") -Force
}
# Voces Piper incluidas en el paquete portable (es_ES y en_US; es_MX sigue disponible en el repo/setup).
foreach ($v in @("es_ES-davefx-medium.onnx", "es_ES-davefx-medium.onnx.json", "en_US-amy-medium.onnx", "en_US-amy-medium.onnx.json")) {
    $srcV = Join-Path $rtSrc "piper\voices\$v"
    if (-not (Test-Path $srcV)) { throw "Falta la voz Piper $v. Ejecuta scripts\setup_engine.ps1." }
    Copy-Item $srcV (Join-Path $rtDst "piper\voices\$v") -Force
}

# Nota de uso y comprobacion basica del runtime portatil
@"
Par2 RVC $Version - Paquete portable para Windows 10/11 x64
============================================================
1. Descomprime TODO el ZIP en una carpeta local (no ejecutes desde dentro del ZIP).
2. Ejecuta Par2-RVC.exe. No necesitas instalar Rust, Node.js ni Python.
3. La carpeta engines\ debe permanecer junto a Par2-RVC.exe (contiene el motor RVC,
   el runtime Python, los pesos, ffmpeg/ffprobe y las voces TTS Piper).
4. Tus datos se guardan en %LOCALAPPDATA%\Par2RVC\data (configurable en Configuracion).
5. GPU: el motor incluye PyTorch CPU + DirectML (inferencia). El entrenamiento usa CPU
   salvo que instales la variante CUDA de PyTorch (ver docs\INSTALACION.md).
6. Microfono virtual: Par2 RVC no instala controladores. Para enviar la voz a Discord,
   OBS o juegos instala manualmente VB-CABLE (u otro cable virtual) y selecciona
   "CABLE Input" como salida en Tiempo real y "CABLE Output" como microfono en la app.
7. Requiere WebView2 Runtime (incluido en Windows 10/11 actualizado).
8. Uso responsable: confirma que tienes derechos sobre las voces y marca los audios IA.
9. Activacion local offline: en un equipo nuevo la app pide activacion. El propietario abre
   el panel de administracion con Ctrl+Alt+Shift+A (o triple clic en la version / Acerca de),
   inicializa el administrador local con sus credenciales y activa los dias deseados.
   Las credenciales no se incluyen en este paquete; se guardan solo en el equipo (Argon2id
   + DPAPI de Windows). Los datos del usuario no se borran al vencer o desactivar.
10. La aplicacion no incluye sincronizacion ni conexion con GitHub: todo funciona en local.
    Documentacion completa en README.md y la carpeta docs\.
    Desarrollado por: andrespar2.
"@ | Set-Content (Join-Path $stage "LEEME.txt") -Encoding UTF8

$pyStage = Join-Path $pyDst "python.exe"
if (-not (Test-Path $pyStage)) { throw "El runtime Python no quedo en el paquete" }
& $pyStage --version

if (-not $SkipZip) {
    $zipPath = Join-Path $releaseDir "$name.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    Write-Host "[5/5] Comprimiendo $zipPath (nivel $CompressionLevel)... esto puede tardar varios minutos"
    $pyZip = @"
import os, sys, zipfile, time
root, name, out, level = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
t0 = time.time(); count = 0
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=level, allowZip64=True) as z:
    for base, dirs, files in os.walk(os.path.join(root, name)):
        dirs.sort(); files.sort()
        for f in files:
            full = os.path.join(base, f)
            arc = os.path.relpath(full, root).replace(os.sep, '/')
            z.write(full, arc)
            count += 1
            if count % 2000 == 0:
                print(f'  {count} archivos... ({time.time()-t0:.0f}s)', flush=True)
print(f'ZIP: {count} archivos en {time.time()-t0:.0f}s', flush=True)
"@
    $pyZipPath = Join-Path $env:TEMP "par2rvc_zip.py"
    Set-Content $pyZipPath $pyZip -Encoding UTF8
    & $pyStage $pyZipPath $stageRoot $name $zipPath $CompressionLevel
    if ($LASTEXITCODE -ne 0) { throw "Fallo la compresion ZIP" }
    $hash = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLower()
    $size = (Get-Item $zipPath).Length
    "$hash  $name.zip" | Set-Content (Join-Path $releaseDir "SHA256SUMS.txt") -Encoding ASCII
    Write-Host ("[ok] {0} ({1:N1} MB) SHA-256 {2}" -f $zipPath, ($size / 1MB), $hash)
    if ($size -gt 2GB) { Write-Warning "El ZIP supera los 2 GiB: GitHub Releases no aceptara el recurso como un unico archivo." }
}
Write-Host "[ok] Paquete portable preparado en $stage"
