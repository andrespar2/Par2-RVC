# Prepara el motor de IA de Par2 RVC (Windows x64):
#   - Python 3.12 standalone en engines/runtime/python (relocalizable)
#   - Dependencias de requirements-engine.txt (PyTorch CPU+DirectML, RVC, Piper)
#   - Pesos oficiales de RVC/AstraF0, muestras mute, ffmpeg/ffprobe y voces Piper
# Uso: powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1
param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$RecreatePython
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Find-Uv {
    $cmd = Get-Command uv -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        (Join-Path $env:APPDATA "Python\Python315\Scripts\uv.exe"),
        (Join-Path $env:APPDATA "Python\Python314\Scripts\uv.exe"),
        (Join-Path $env:APPDATA "Python\Python313\Scripts\uv.exe"),
        (Join-Path $env:APPDATA "Python\Python312\Scripts\uv.exe"),
        (Join-Path $env:USERPROFILE ".local\bin\uv.exe")
    )
    foreach ($c in $candidates) { if (Test-Path $c) { return $c } }
    throw "No se encontro 'uv'. Instalalo con: powershell -ExecutionPolicy ByPass -c "irm https://astral.sh/uv/install.ps1 | iex" (o pip install uv)."
}

$uv = Find-Uv
$runtime = Join-Path $Root "engines\runtime"
$pythonDir = Join-Path $runtime "python"
$rvcDir = Join-Path $Root "engines\rvc"
New-Item -ItemType Directory -Force -Path $runtime | Out-Null

Write-Host "[1/5] Python 3.12 standalone..."
if ($RecreatePython -and (Test-Path $pythonDir)) { Remove-Item $pythonDir -Recurse -Force }
if (-not (Test-Path (Join-Path $pythonDir "python.exe"))) {
    & $uv python install 3.12
    if ($LASTEXITCODE -ne 0) { throw "uv no pudo instalar Python 3.12" }
    $found = (& $uv python find 3.12).Trim()
    if (-not (Test-Path $found)) { throw "No se encontro el Python 3.12 gestionado por uv" }
    Copy-Item (Split-Path $found -Parent) $pythonDir -Recurse
    Write-Host "[ok] Python copiado a $pythonDir"
}
$managedMarker = Join-Path $pythonDir "Lib\EXTERNALLY-MANAGED"
if (Test-Path $managedMarker) { Remove-Item $managedMarker -Force }
$py = Join-Path $pythonDir "python.exe"
& $py --version

Write-Host "[2/5] Dependencias del motor (puede tardar varios minutos)..."
& $uv pip install --index-strategy unsafe-best-match --python $py -r (Join-Path $Root "engines\requirements-engine.txt")
if ($LASTEXITCODE -ne 0) { throw "Fallo la instalacion de dependencias del motor" }

Write-Host "[3/5] Pesos oficiales, ffmpeg y voces Piper..."
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "download_engine_assets.ps1") -Root $Root
if ($LASTEXITCODE -ne 0) { throw "Fallo la descarga de activos del motor" }

Write-Host "[4/5] Pesos de motores de audio abiertos (Demucs y RNNoise)..."
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "download_audio_models.ps1") -Root $Root
if ($LASTEXITCODE -ne 0) { throw "Fallo la descarga de modelos de audio" }

Write-Host "[5/5] Carpetas de trabajo de RVC..."
foreach ($d in @("assets\weights", "assets\indices", "logs")) {
    New-Item -ItemType Directory -Force -Path (Join-Path $rvcDir $d) | Out-Null
}
# Limpieza de restos de la variante antigua de Piper (binario suelto); las voces se conservan.
$legacyPiper = Join-Path $runtime "piper"
foreach ($old in @("piper", "piper_windows_amd64.zip")) {
    $p = Join-Path $legacyPiper $old
    if (Test-Path $p) { Remove-Item $p -Recurse -Force }
}

& $py -s -u (Join-Path $Root "engines\worker\probe.py") 2>$null | Select-String "^PAR2_JSON " | ForEach-Object { $_.Line.Substring(10) }
Write-Host "[ok] Motor Par2 RVC preparado. Ejecuta 'npm run tauri dev' o compila con scripts\build_portable.ps1."
