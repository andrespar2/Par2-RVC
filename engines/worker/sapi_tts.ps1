# Sintesis de voz local con Windows SAPI (System.Speech).
# Uso: powershell -NoProfile -ExecutionPolicy Bypass -File sapi_tts.ps1 -TextFile texto.txt -Voice "Microsoft Helena Desktop" -Rate 0 -Output voz.wav
param(
    [Parameter(Mandatory = $true)][string]$TextFile,
    [Parameter(Mandatory = $true)][string]$Output,
    [string]$Voice = "",
    [double]$Rate = 1.0
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech
$text = [System.IO.File]::ReadAllText($TextFile, [System.Text.Encoding]::UTF8)
if ([string]::IsNullOrWhiteSpace($text)) { throw "El texto esta vacio." }
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    if (-not [string]::IsNullOrWhiteSpace($Voice)) {
        $synth.SelectVoice($Voice)
    }
    $clamped = [Math]::Max(-10, [Math]::Min(10, [int][Math]::Round(($Rate - 1.0) * 10)))
    $synth.Rate = $clamped
    $synth.Volume = 100
    $full = [System.IO.Path]::GetFullPath($Output)
    $dir = [System.IO.Path]::GetDirectoryName($full)
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    $synth.SetOutputToWaveFile($full)
    $synth.Speak($text)
    $synth.SetOutputToNull()
    Write-Output "PAR2_OK $full"
} finally {
    $synth.Dispose()
}
