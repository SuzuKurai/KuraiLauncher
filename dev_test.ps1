<#
.SYNOPSIS
    Kurai Launcher (Rust + Tauri) - Script de prueba rapida.
.DESCRIPTION
    Ejecuta la app compilada, el modo desarrollo, los tests o un build release.
    Uso interactivo:   .\dev_test.ps1
    Uso directo:       .\dev_test.ps1 -Modo run|dev|test|test-live|build|check
    Si PowerShell bloquea el script, ejecuta antes:
        Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass
.PARAMETER Modo
    run       Ejecutar el .exe ya compilado (src-tauri\target\release)
    dev       cargo tauri dev (recarga en caliente)
    test      Tests unitarios (sin red)
    test-live Tests unitarios + integracion en vivo contra Mojang (necesita internet)
    build     Build release + instalador NSIS
    check     cargo check + clippy (con -D warnings)
#>
[CmdletBinding()]
param(
    [ValidateSet('run', 'dev', 'test', 'test-live', 'build', 'check', '')]
    [string]$Modo = ''
)

$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$Manifest = 'src-tauri\Cargo.toml'
$ExePath  = Join-Path $PSScriptRoot 'src-tauri\target\release\kurai-launcher.exe'

function Invoke-Cargo {
    param([Parameter(Mandatory)][string[]]$Argumentos, [string]$Titulo = '')
    if ($Titulo) { Write-Host "`n=== $Titulo ===" -ForegroundColor Cyan }
    & cargo @Argumentos
    if ($LASTEXITCODE -ne 0) {
        Write-Host "`n[ERROR] El comando termino con codigo $LASTEXITCODE" -ForegroundColor Red
        return $false
    }
    return $true
}

function Assert-Cargo {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Write-Host 'No se encontro cargo. Instala Rust desde https://rustup.rs' -ForegroundColor Red
        exit 1
    }
}

function Assert-TauriCli {
    if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
        $resp = Read-Host 'Falta tauri-cli. Instalarlo ahora (tarda unos minutos)? [s/N]'
        if ($resp -match '^(s|si|y|yes)$') {
            Invoke-Cargo -Argumentos @('install', 'tauri-cli', '--version', '^2', '--locked') -Titulo 'Instalando tauri-cli'
        } else {
            Write-Host 'Cancelado. Instala con: cargo install tauri-cli --version "^2"' -ForegroundColor Yellow
            exit 1
        }
    }
}

function Invoke-Modo([string]$m) {
    switch ($m) {
        'run' {
            if (-not (Test-Path -LiteralPath $ExePath)) {
                Write-Host "No existe el ejecutable: $ExePath" -ForegroundColor Yellow
                Write-Host 'Compilalo primero con la opcion "Build release" o: cargo tauri build'
                return
            }
            Write-Host "=== Ejecutando Kurai Launcher ===" -ForegroundColor Cyan
            & $ExePath
        }
        'dev' {
            Assert-Cargo; Assert-TauriCli
            $null = Invoke-Cargo -Argumentos @('tauri', 'dev') -Titulo 'Modo desarrollo (Ctrl+C para salir)'
        }
        'test' {
            Assert-Cargo
            $null = Invoke-Cargo -Argumentos @('test', '--manifest-path', $Manifest) -Titulo 'Tests unitarios'
        }
        'test-live' {
            Assert-Cargo
            $null = Invoke-Cargo -Argumentos @('test', '--manifest-path', $Manifest, '--', '--ignored') -Titulo 'Tests de integracion en vivo (Mojang)'
        }
        'check' {
            Assert-Cargo
            $ok = Invoke-Cargo -Argumentos @('check', '--manifest-path', $Manifest) -Titulo 'cargo check'
            if ($ok) { $null = Invoke-Cargo -Argumentos @('clippy', '--manifest-path', $Manifest, '--all-targets', '--', '-D', 'warnings') -Titulo 'clippy' }
        }
        'build' {
            Assert-Cargo; Assert-TauriCli
            $ok = Invoke-Cargo -Argumentos @('tauri', 'build') -Titulo 'Build release'
            if ($ok) {
                $setup = Get-ChildItem -Path 'src-tauri\target\release\bundle\nsis\*-setup.exe' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
                if ($setup) { Write-Host "`nInstalador: $($setup.FullName)" -ForegroundColor Green }
            } else {
                Write-Host "`nEl build FALLO: no se genero instalador nuevo (el anterior, si existe, es de una version vieja)." -ForegroundColor Red
            }
        }
    }
}

if ($Modo) {
    Invoke-Modo $Modo
    exit 0
}

function Get-VersionActual {
    try {
        $cargo = Get-Content -LiteralPath $Manifest -Raw -Encoding utf8
        if ($cargo -match '(?m)^version\s*=\s*"([^"]+)"') { return $Matches[1] }
    } catch {}
    return 'desconocida'
}

function Invoke-CambioVersion {
    $actual = Get-VersionActual
    Write-Host "`nVersion actual: $actual" -ForegroundColor Cyan
    $nueva = Read-Host 'Nueva version (ej. 1.0.3 o 1.1.0-beta.1). Enter = cancelar'
    $nueva = $nueva.Trim()
    if (-not $nueva) { Write-Host 'Cancelado.' -ForegroundColor Yellow; return }
    # Proceso hijo: bump-version.ps1 usa exit, no debe cerrar este menu
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'bump-version.ps1') -Version $nueva
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'La version no se cambio (revisa el mensaje de arriba).' -ForegroundColor Red
    } else {
        Write-Host "Version actual ahora: $(Get-VersionActual)" -ForegroundColor Green
    }
}

while ($true) {
    Write-Host "`n--- Kurai Launcher: script de prueba ---" -ForegroundColor Green
    Write-Host '1) Ejecutar app compilada (release)'
    Write-Host '2) Modo desarrollo (cargo tauri dev)'
    Write-Host '3) Tests unitarios'
    Write-Host '4) Tests en vivo contra Mojang (internet)'
    Write-Host '5) Build release (exe + instalador)'
    Write-Host '6) Verificar codigo (check + clippy)'
    Write-Host "7) Cambiar version del launcher (actual: $(Get-VersionActual))"
    Write-Host '0) Salir'
    $op = Read-Host 'Elige una opcion'
    switch ($op) {
        '1' { Invoke-Modo 'run' }
        '2' { Invoke-Modo 'dev' }
        '3' { Invoke-Modo 'test' }
        '4' { Invoke-Modo 'test-live' }
        '5' { Invoke-Modo 'build' }
        '6' { Invoke-Modo 'check' }
        '7' { Invoke-CambioVersion }
        '0' { break }
        default { Write-Host 'Opcion no valida.' -ForegroundColor Yellow }
    }
    if ($op -eq '0') { break }
    Read-Host "`nPulsa Enter para volver al menu"
}
