# Publica una version de Par2 RVC en GitHub Releases con el paquete portable y su SHA-256.
# Uso: powershell -ExecutionPolicy Bypass -File scripts\publish_release.ps1 -Version 1.0.0-beta.2 [-NotesFile release\RELEASE_NOTES.md] [-Prerelease]
# Token: variable de entorno PAR2RVC_RELEASE_TOKEN (o PAR2RVC_SYNC_TOKEN) o credenciales de Git
# para github.com. Nunca se imprime ni se guarda en el repositorio.
# Los recursos se suben con la herramienta Rust tools\uploader (fuera del binario de la app).
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Root = "",
    [string]$Owner = "andrespar2",
    [string]$Repo = "Par2-RVC",
    [string]$Target = "main",
    [string]$NotesFile = "",
    [switch]$Prerelease
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
if ([string]::IsNullOrWhiteSpace($Root)) { $Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path }
$name = "Par2-RVC-Portable-$Version"
$releaseDir = Join-Path $Root "release"
$zip = Join-Path $releaseDir "$name.zip"
$sums = Join-Path $releaseDir "SHA256SUMS.txt"
$tag = "v$Version"
if (-not (Test-Path $zip)) { throw "No existe $zip. Ejecuta scripts\build_portable.ps1 primero." }
if (-not (Test-Path $sums)) { throw "No existe $sums" }

$token = $env:PAR2RVC_RELEASE_TOKEN
if ([string]::IsNullOrWhiteSpace($token)) { $token = $env:PAR2RVC_SYNC_TOKEN }
if ([string]::IsNullOrWhiteSpace($token)) {
    $in = "protocol=https`nhost=github.com`n`n"
    $cred = $in | git credential fill 2>$null
    $token = (($cred | Select-String '^password=') -replace '^password=', '').Trim()
}
if ([string]::IsNullOrWhiteSpace($token)) { throw "No hay token de GitHub (PAR2RVC_RELEASE_TOKEN, PAR2RVC_SYNC_TOKEN o Git Credential Manager)." }

# Compilar la herramienta de subida Rust (crate separado del binario de la aplicacion).
$uploaderManifest = Join-Path $Root "tools\uploader\Cargo.toml"
$uploaderExe = Join-Path $Root "tools\uploader\target\release\par2-upload-asset.exe"
if (-not (Test-Path $uploaderManifest)) { throw "No existe $uploaderManifest" }
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
& cargo build --release --manifest-path $uploaderManifest
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $uploaderExe)) { throw "No se pudo compilar tools\uploader" }
$headers = @{ Authorization = "Bearer $token"; "User-Agent" = "Par2RVC-Release"; Accept = "application/vnd.github+json"; "X-GitHub-Api-Version" = "2022-11-28" }
$api = "https://api.github.com/repos/$Owner/$Repo"

# No sobrescribir una version ya publicada. Si el release existe pero quedo VACIO
# (por un fallo de subida en una ejecucion anterior), se reutiliza para completar la subida.
$existingRelease = $null
try {
    $existingRelease = Invoke-RestMethod -Uri "$api/releases/tags/$tag" -Headers $headers -Method Get
} catch {
    $status = $_.Exception.Response.StatusCode.value__
    if ($status -ne 404) { throw }
}
if ($existingRelease) {
    if (@($existingRelease.assets).Count -gt 0) {
        throw "La version $tag ya existe en GitHub Releases con recursos publicados (id $($existingRelease.id)). No se sobrescribe; incrementa la version."
    }
    Write-Host "[i] Release $tag existente pero vacio (id $($existingRelease.id)): se completara la subida."
}

$notes = ""
if (-not [string]::IsNullOrWhiteSpace($NotesFile) -and (Test-Path $NotesFile)) {
    # ReadAllText devuelve una cadena primitiva; Get-Content -Raw en PowerShell 5 puede
    # serializarse como {"value": ...} con ConvertTo-Json.
    $notes = [System.IO.File]::ReadAllText($NotesFile, [System.Text.Encoding]::UTF8)
}
if ([string]::IsNullOrWhiteSpace($notes)) { $notes = "Par2 RVC $Version. Paquete portable para Windows 10/11 x64. Consulta README.md y PROJECT_STATUS.md." }

# Crear/empujar la etiqueta si no existe
Push-Location $Root
& git rev-parse -q --verify "refs/tags/$tag" *> $null
if ($LASTEXITCODE -ne 0) {
    & git tag -a $tag -m "Par2 RVC $Version"
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "No se pudo crear la etiqueta $tag" }
    & git push origin $tag
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "No se pudo publicar la etiqueta $tag" }
}
Pop-Location

if ($existingRelease) {
    $release = $existingRelease
} else {
    $body = @{ tag_name = $tag; target_commitish = $Target; name = "Par2 RVC $Version"; body = $notes; draft = $false; prerelease = [bool]$Prerelease } | ConvertTo-Json -Depth 5
    $release = Invoke-RestMethod -Uri "$api/releases" -Headers $headers -Method Post -ContentType "application/json; charset=utf-8" -Body ([Text.Encoding]::UTF8.GetBytes($body))
    Write-Host "[ok] Release creado: $($release.html_url) (id $($release.id))"
}

function Send-Asset {
    param([long]$ReleaseId, [string]$FilePath, [string]$ContentType)
    $fileName = [IO.Path]::GetFileName($FilePath)
    $size = (Get-Item $FilePath).Length
    Write-Host ("[>] Subiendo {0} ({1:N1} MB) con tools\\uploader..." -f $fileName, ($size / 1MB))
    # Herramienta Rust independiente (reqwest): sube el archivo directamente sin Python/curl.
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $uploaderExe
    $psi.Arguments = "$Owner $Repo $ReleaseId `"$FilePath`" $ContentType"
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.EnvironmentVariables["PAR2RVC_SYNC_TOKEN"] = $token
    $p = [System.Diagnostics.Process]::Start($psi)
    $stdout = $p.StandardOutput.ReadToEnd()
    $stderrText = $p.StandardError.ReadToEnd()
    $p.WaitForExit()
    if ($stderrText) { Write-Host $stderrText.Trim() }
    if ($p.ExitCode -ne 0) { throw "Fallo la subida de $fileName`: $stderrText" }
    $asset = $stdout.Trim().Split("`n")[-1] | ConvertFrom-Json
    Write-Host ("[ok] {0} subido: {1:N1} MB (id {2})" -f $asset.name, ($asset.size / 1MB), $asset.id)
    return $asset
}

$assetZip = Send-Asset -ReleaseId $release.id -FilePath $zip -ContentType "application/zip"
$assetSums = Send-Asset -ReleaseId $release.id -FilePath $sums -ContentType "text/plain"

# Verificar que los recursos estan disponibles para descarga
Start-Sleep -Seconds 2
$final = Invoke-RestMethod -Uri "$api/releases/$($release.id)" -Headers $headers -Method Get
foreach ($expected in @($assetZip.name, $assetSums.name)) {
    $found = $final.assets | Where-Object { $_.name -eq $expected }
    if (-not $found) { throw "El recurso $expected no aparece en el release publicado" }
    if ($found.state -ne "uploaded") { throw "El recurso $expected no esta en estado uploaded ($($found.state))" }
}
$head = & curl.exe -sS -I -L -H "User-Agent: Par2RVC-Release" $assetZip.browser_download_url | Select-Object -First 1
Write-Host "[ok] Descarga verificada: $head"
Write-Host "URL: $($release.html_url)"
Write-Host "Asset: $($assetZip.browser_download_url) ($([math]::Round($assetZip.size/1MB,1)) MB)"
