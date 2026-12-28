# Descarga los pesos oficiales de RVC/AstraF0 y binarios de ffmpeg para el motor Par2 RVC.
# Uso: powershell -ExecutionPolicy Bypass -File scripts\download_engine_assets.ps1
param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$rvc = Join-Path $Root "engines\rvc"
$bin = Join-Path $Root "engines\runtime\bin"
$hf = "https://huggingface.co/lj1995/VoiceConversionWebUI/resolve/main"
$astraf0 = "https://raw.githubusercontent.com/KdaiP/AstraF0/f1b4d62dc9e71cae825133b83aad1dfa58d81478/astraf0/astraf0.pt"

New-Item -ItemType Directory -Force -Path $bin | Out-Null

function Get-RemoteFile {
    param([string]$Url, [string]$Destination)
    $parent = Split-Path $Destination -Parent
    New-Item -ItemType Directory -Force -Path $parent | Out-Null
    if ((Test-Path $Destination) -and -not $Force -and ((Get-Item $Destination).Length -gt 0)) {
        Write-Host "[=] Ya existe: $Destination"
        return
    }
    $tmp = "$Destination.part"
    if (Test-Path $tmp) { Remove-Item $tmp -Force }
    Write-Host "[>] Descargando $Url"
    & curl.exe -L --fail --retry 4 --retry-delay 3 -C - -o $tmp $Url
    if ($LASTEXITCODE -ne 0) { throw "Fallo la descarga de $Url (curl $LASTEXITCODE)" }
    Move-Item -Force $tmp $Destination
    Write-Host ("[ok] {0} ({1:N1} MB)" -f (Split-Path $Destination -Leaf), ((Get-Item $Destination).Length / 1MB))
}

$files = @(
    @{ Url = "$hf/hubert_base/config.json"; Dest = "$rvc\assets\hubert_base\config.json" },
    @{ Url = "$hf/hubert_base/preprocessor_config.json"; Dest = "$rvc\assets\hubert_base\preprocessor_config.json" },
    @{ Url = "$hf/hubert_base/pytorch_model.bin"; Dest = "$rvc\assets\hubert_base\pytorch_model.bin" },
    @{ Url = "$hf/pretrained_v2/f0G40k.pth"; Dest = "$rvc\assets\pretrained_v2\f0G40k.pth" },
    @{ Url = "$hf/pretrained_v2/f0D40k.pth"; Dest = "$rvc\assets\pretrained_v2\f0D40k.pth" },
    @{ Url = "$hf/pretrained_v2/f0G48k.pth"; Dest = "$rvc\assets\pretrained_v2\f0G48k.pth" },
    @{ Url = "$hf/pretrained_v2/f0D48k.pth"; Dest = "$rvc\assets\pretrained_v2\f0D48k.pth" },
    @{ Url = $astraf0; Dest = "$rvc\assets\astraf0.pt" },
    @{ Url = "$hf/mute.zip"; Dest = "$rvc\mute.zip" },
    @{ Url = "$hf/ffmpeg.exe"; Dest = "$bin\ffmpeg.exe" },
    @{ Url = "$hf/ffprobe.exe"; Dest = "$bin\ffprobe.exe" },
    # Voces Piper (el motor piper-tts 1.9+ se instala con pip desde requirements-engine.txt).
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx"; Dest = "$Root\engines\runtime\piper\voices\es_ES-davefx-medium.onnx" },
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx.json"; Dest = "$Root\engines\runtime\piper\voices\es_ES-davefx-medium.onnx.json" },
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_MX/claude/high/es_MX-claude-high.onnx"; Dest = "$Root\engines\runtime\piper\voices\es_MX-claude-high.onnx" },
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_MX/claude/high/es_MX-claude-high.onnx.json"; Dest = "$Root\engines\runtime\piper\voices\es_MX-claude-high.onnx.json" },
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx"; Dest = "$Root\engines\runtime\piper\voices\en_US-amy-medium.onnx" },
    @{ Url = "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx.json"; Dest = "$Root\engines\runtime\piper\voices\en_US-amy-medium.onnx.json" }
)

foreach ($f in $files) { Get-RemoteFile -Url $f.Url -Destination $f.Dest }

# Extraer samples de silencio oficiales (logs/mute)
$muteDir = Join-Path $rvc "logs\mute"
if ($Force -or -not (Test-Path (Join-Path $muteDir "0_gt_wavs"))) {
    & (Join-Path $Root "engines\runtime\python\python.exe") -m zipfile -e "$rvc\mute.zip" (Join-Path $rvc "logs")
    if ($LASTEXITCODE -ne 0) { throw "No se pudo extraer mute.zip" }
}
# Piper 1.9+ se instala como paquete Python (piper-tts) en el runtime; aqui solo se descargan sus voces.
$piperDir = Join-Path $Root "engines\runtime\piper\voices"
Write-Host "[ok] Activos del motor preparados en $rvc, $bin y $piperDir"
