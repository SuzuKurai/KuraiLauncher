<#
.SYNOPSIS
    Cambia la version de Kurai Launcher en los 3 sitios que la definen.
.DESCRIPTION
    Actualiza SINCRONIZADO:
      1) src-tauri\Cargo.toml        -> version = "X"   (la que muestra la app: CARGO_PKG_VERSION)
      2) src-tauri\tauri.conf.json   -> "version": "X"  (nombre del instalador/bundle)
      3) version.json                -> "version": "X"  (referencia publica/web)
    Ejemplos:
      .\bump-version.ps1 -Version 1.0.3
      .\bump-version.ps1 -Version 1.1.0-beta.1
      .\bump-version.ps1             (sin argumento: usa valor actual, solo verifica)
    Despues recompila:  .\probar.bat  (opcion 5)  o  cargo tauri build
    Y anade la entrada correspondiente en docs\devlog\index.html.
.PARAMETER Version
    Nueva version en formato semver (X.Y.Z o X.Y.Z-etiqueta, ej. 1.1.0-beta.1).
#>
[CmdletBinding()]
param(
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

$cargoTomlPath = 'src-tauri\Cargo.toml'
$tauriConfPath = 'src-tauri\tauri.conf.json'
$versionJsonPath = 'version.json'

# Escribir UTF-8 SIN BOM: Set-Content -Encoding utf8 en PS 5.1 anade BOM,
# y el parser JSON de Tauri lo rechaza ("expected value at line 1 column 1")
function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $enc = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText((Resolve-Path -LiteralPath $Path).Path, $Text, $enc)
}

# Version actual (desde Cargo.toml, la fuente que usa la app en runtime)
$cargoTxt = Get-Content -LiteralPath $cargoTomlPath -Raw -Encoding utf8
if ($cargoTxt -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    Write-Host "No se encontro version = ""..."" en $cargoTomlPath" -ForegroundColor Red
    exit 1
}
$actual = $Matches[1]

# Si no dan version, mostramos la actual y salimos (modo consulta)
if (-not $Version) {
    Write-Host "Version actual del launcher: $actual" -ForegroundColor Green
    Write-Host "Para cambiarla: .\bump-version.ps1 -Version <nueva>   (ej. 1.0.3 o 1.1.0-beta.1)"
    exit 0
}
$Version = $Version.Trim().TrimStart('v')

# Validacion semver basica: X.Y.Z con etiqueta opcional tipo -beta.1 / -rc.2
if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') {
    Write-Host "Version no valida: '$Version'. Usa formato semver, ej. 1.0.3 o 1.1.0-beta.1" -ForegroundColor Red
    exit 1
}

if ($Version -eq $actual) {
    Write-Host "La version ya es $actual, sin cambios." -ForegroundColor Yellow
    exit 0
}
Write-Host "Cambiando version: $actual -> $Version" -ForegroundColor Cyan

# 1) Cargo.toml (solo la PRIMERA linea version = "..." del paquete)
$cargoTxt = $cargoTxt -replace '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`""
Write-Utf8NoBom $cargoTomlPath $cargoTxt

# 2) tauri.conf.json (campo superior "version" del JSON)
$confTxt = Get-Content -LiteralPath $tauriConfPath -Raw -Encoding utf8
if ($confTxt -notmatch '"version"\s*:\s*"[^"]+"') {
    Write-Host "No se encontro `"version`": ""..."" en $tauriConfPath" -ForegroundColor Red
    exit 1
}
$confTxt = $confTxt -replace '"version"\s*:\s*"[^"]+"', "`"version`": `"$Version`""
Write-Utf8NoBom $tauriConfPath $confTxt
# ts sanity: el JSON debe seguir siendo valido
$null = Get-Content -LiteralPath $tauriConfPath -Raw -Encoding utf8 | ConvertFrom-Json

# 3) version.json (raiz del repo)
$verTxt = Get-Content -LiteralPath $versionJsonPath -Raw -Encoding utf8
$verTxt = $verTxt -replace '"version"\s*:\s*"[^"]+"', "`"version`": `"$Version`""
Write-Utf8NoBom $versionJsonPath $verTxt
$null = Get-Content -LiteralPath $versionJsonPath -Raw -Encoding utf8 | ConvertFrom-Json

Write-Host "`nVersion actualizada a $Version en:" -ForegroundColor Green
Write-Host "  - $cargoTomlPath"
Write-Host "  - $tauriConfPath"
Write-Host "  - $versionJsonPath"
Write-Host "`nSiguientes pasos:"
Write-Host "  1) Anade la entrada en docs\devlog\index.html (version-tag v$Version)"
Write-Host "  2) Recompila: .\probar.bat  (opcion 5)  -> instalador KuraiLauncher_${Version}_x64-setup.exe"
Write-Host "  3) Al publicar en GitHub, el workflow crea la release con tag v$Version automaticamente."
if ($Version -match 'beta') {
    Write-Host "`nNota: al contener 'beta', la app mostrara el aviso de version beta y el" -ForegroundColor Yellow
    Write-Host "actualizador aceptara pre-releases de GitHub (canal beta)."
}
