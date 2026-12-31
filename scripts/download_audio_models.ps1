# Descarga y verifica los pesos de los motores abiertos de audio de Par2 RVC.
# - Demucs 4.1.0 (Facebook Research / Meta, MIT): htdemucs (4 pistas) y htdemucs_6s (6 fuentes).
# - RNNoise (Xiph/Mozilla, BSD-3): modelo bd.rnnn de rnnoise-models (sin copyright, ver README).
# Uso: powershell -ExecutionPolicy Bypass -File scripts\download_audio_models.ps1 [-Force]
param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$Force
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$destRoot = Join-Path $Root "engines\audio_models"
New-Item -ItemType Directory -Force -Path (Join-Path $destRoot "demucs"), (Join-Path $destRoot "rnnoise") | Out-Null

function Get-Sha256([string]$Path) {
    return (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-AudioModel {
    param([string]$Url, [string]$Dest, [string]$Sha256, [long]$Size, [string]$Name)
    $dir = Split-Path $Dest -Parent
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (-not $Force -and (Test-Path $Dest) -and ((Get-Item $Dest).Length -eq $Size)) {
        $actual = Get-Sha256 $Dest
        if ($actual -eq $Sha256) {
            Write-Host "[ok] $Name ya presente y verificado ($([math]::Round($Size/1MB,1)) MB)"
            return
        }
    }
    $tmp = "$Dest.part"
    Write-Host "[>] Descargando $Name ($([math]::Round($Size/1MB,1)) MB)..."
    & curl.exe -L --fail --retry 5 --retry-delay 3 -C - -o $tmp $Url
    if ($LASTEXITCODE -ne 0) { throw "Fallo la descarga de $Name ($Url): curl $LASTEXITCODE" }
    $actualSize = (Get-Item $tmp).Length
    if ($actualSize -ne $Size) { Remove-Item $tmp -Force -ErrorAction SilentlyContinue; throw "Tamano incorrecto para $Name ($actualSize != $Size)" }
    $actual = Get-Sha256 $tmp
    if ($actual -ne $Sha256) { Remove-Item $tmp -Force -ErrorAction SilentlyContinue; throw "SHA-256 incorrecto para $Name ($actual != $Sha256)" }
    Move-Item -Force $tmp $Dest
    Write-Host "[ok] $Name descargado y verificado"
}

Get-AudioModel `
    -Url "https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/955717e8-8726e21a.th" `
    -Dest (Join-Path $destRoot "demucs\955717e8-8726e21a.th") `
    -Sha256 "8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4" `
    -Size 84141911 -Name "Demucs htdemucs"

Get-AudioModel `
    -Url "https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/5c90dfd2-34c22ccb.th" `
    -Dest (Join-Path $destRoot "demucs\5c90dfd2-34c22ccb.th") `
    -Sha256 "34c22ccb381c6f9fdbf324f04e1e2fe21aaaf293f5ded163a162697ff9a02ddd" `
    -Size 54996327 -Name "Demucs htdemucs_6s"

Get-AudioModel `
    -Url "https://raw.githubusercontent.com/GregorR/rnnoise-models/master/beguiling-drafter-2018-08-30/bd.rnnn" `
    -Dest (Join-Path $destRoot "rnnoise\bd.rnnn") `
    -Sha256 "ae3f7411e1e6a884f839a4a145c394408398f09854dbc1216ee02faafc98a17b" `
    -Size 299693 -Name "RNNoise bd.rnnn"

Write-Host "[ok] Modelos de audio listos en $destRoot"
