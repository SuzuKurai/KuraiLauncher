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
    dev       tauri dev via npm (@tauri-apps/cli precompilado, recarga en caliente)
    test      Tests unitarios (sin red)
    test-live Tests unitarios + integracion en vivo contra Mojang (necesita internet)
    build     Build release + instalador NSIS (tauri build via npm)
    check     cargo check + clippy (con -D warnings)
.NOTES
    En Windows el toolchain MSVC de Rust necesita link.exe: hacen falta las
    "Build Tools for Visual Studio" con el componente C++ (VC Tools x86/x64).
    VS Code NO vale. Si faltan, este script ofrece instalarlas con winget.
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
$script:TauriCmd = Join-Path $PSScriptRoot 'node_modules\.bin\tauri.cmd'

# Terminales abiertas antes de instalar Rust no heredan el PATH nuevo: anade ~/.cargo/bin si existe.
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path -LiteralPath $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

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
        Write-Host 'No se encontro cargo. Instala Rust desde https://rustup.rs y reabre la terminal.' -ForegroundColor Red
        exit 1
    }
}

function Find-VsInstall {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $p = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
        if ($p -and (Test-Path -LiteralPath $p.Trim())) { return $p.Trim() }
    }
    $roots = @($env:ProgramFiles, ${env:ProgramFiles(x86)}) | Where-Object { $_ }
    foreach ($root in $roots) {
        $base = Join-Path $root 'Microsoft Visual Studio'
        if (-not (Test-Path -LiteralPath $base)) { continue }
        $found = Get-ChildItem -LiteralPath $base -Directory -ErrorAction SilentlyContinue |
            ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Directory -ErrorAction SilentlyContinue } |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'VC\Auxiliary\Build\vcvars64.bat') } |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    return $null
}

function Import-MsvcEnv {
    param([Parameter(Mandatory)][string]$VsPath)
    $vcvars = Join-Path $VsPath 'VC\Auxiliary\Build\vcvars64.bat'
    if (-not (Test-Path -LiteralPath $vcvars)) { return $false }
    Write-Host 'Cargando entorno MSVC (vcvars64) para que rustc encuentre link.exe...'
    $lines = & cmd.exe /c "`"$vcvars`" x64 >nul 2>&1 && set"
    foreach ($line in $lines) {
        $i = $line.IndexOf('=')
        if ($i -gt 0) {
            [Environment]::SetEnvironmentVariable($line.Substring(0, $i), $line.Substring($i + 1), 'Process')
        }
    }
    return $true
}

function Assert-MsvcLinker {
    $vs = Find-VsInstall
    if ($vs -and (Import-MsvcEnv $vs)) { return }

    Write-Host "`n[ERROR] link.exe no encontrado: el toolchain MSVC de Rust no puede enlazar nada." -ForegroundColor Red
    Write-Host 'VS Code NO es suficiente. Necesitas Build Tools for Visual Studio (o Visual Studio)' -ForegroundColor Yellow
    Write-Host 'con el componente "Desarrollo de escritorio con C++" (VC Tools x86/x64 + Windows SDK).' -ForegroundColor Yellow
    $resp = Read-Host 'Instalarlas ahora con winget (descarga varios GB, pedira permisos de administrador)? [s/N]'
    if ($resp -notmatch '^(s|si|y|yes)$') {
        Write-Host 'Cancelado. Instalalo a mano y repite:' -ForegroundColor Yellow
        Write-Host '  winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --override "--add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --includeRecommended --quiet --wait --norestart"'
        Write-Host '  (marca "Desarrollo de escritorio con C++" en el instalador grafico si lo prefieres)'
        exit 1
    }
    & winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --silent --accept-package-agreements --accept-source-agreements --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --includeRecommended"
    if ($LASTEXITCODE -ne 0) {
        Write-Host "`nwinget termino con codigo $LASTEXITCODE. Instalalas a mano: https://visualstudio.microsoft.com/downloads/ (Build Tools, carga C++)" -ForegroundColor Red
        exit 1
    }
    $vs = Find-VsInstall
    if (-not $vs -or -not (Import-MsvcEnv $vs)) {
        Write-Host 'Build Tools instaladas, pero aun no encuentro VC Tools. Reabre el script; si sigue, revisa que marcaste la carga C++.' -ForegroundColor Red
        exit 1
    }
}

function Assert-TauriCli {
    # CLI de Tauri desde npm (@tauri-apps/cli): binario precompilado.
    # NO usar "cargo install tauri-cli": compilarlo desde fuentes tarda minutos
    # y ademas necesita el mismo link.exe de MSVC.
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        Write-Host 'No se encontro npm. Instala Node.js LTS desde https://nodejs.org' -ForegroundColor Red
        exit 1
    }
    if (-not (Test-Path -LiteralPath $script:TauriCmd)) {
        Write-Host "`nInstalando @tauri-apps/cli con npm..." -ForegroundColor Cyan
        & npm install
        if ($LASTEXITCODE -ne 0) {
            Write-Host "`n[ERROR] npm install termino con codigo $LASTEXITCODE" -ForegroundColor Red
            exit 1
        }
    }
}

function Invoke-Tauri {
    param([Parameter(Mandatory)][string[]]$Argumentos, [string]$Titulo = '')
    if ($Titulo) { Write-Host "`n=== $Titulo ===" -ForegroundColor Cyan }
    & $script:TauriCmd @Argumentos
    if ($LASTEXITCODE -ne 0) {
        Write-Host "`n[ERROR] El comando termino con codigo $LASTEXITCODE" -ForegroundColor Red
        return $false
    }
    return $true
}

function Invoke-Modo([string]$m) {
    switch ($m) {
        'run' {
            if (-not (Test-Path -LiteralPath $ExePath)) {
                Write-Host "No existe el ejecutable: $ExePath" -ForegroundColor Yellow
                Write-Host 'Compilalo primero con la opcion "Build release"'
                return
            }
            Write-Host "=== Ejecutando Kurai Launcher ===" -ForegroundColor Cyan
            & $ExePath
        }
        'dev' {
            Assert-Cargo; Assert-MsvcLinker; Assert-TauriCli
            $null = Invoke-Tauri -Argumentos @('dev') -Titulo 'Modo desarrollo (Ctrl+C para salir)'
        }
        'test' {
            Assert-Cargo; Assert-MsvcLinker
            $null = Invoke-Cargo -Argumentos @('test', '--manifest-path', $Manifest) -Titulo 'Tests unitarios'
        }
        'test-live' {
            Assert-Cargo; Assert-MsvcLinker
            $null = Invoke-Cargo -Argumentos @('test', '--manifest-path', $Manifest, '--', '--ignored') -Titulo 'Tests de integracion en vivo (Mojang)'
        }
        'check' {
            Assert-Cargo; Assert-MsvcLinker
            $ok = Invoke-Cargo -Argumentos @('check', '--manifest-path', $Manifest) -Titulo 'cargo check'
            if ($ok) { $null = Invoke-Cargo -Argumentos @('clippy', '--manifest-path', $Manifest, '--all-targets', '--', '-D', 'warnings') -Titulo 'clippy' }
        }
        'build' {
            Assert-Cargo; Assert-MsvcLinker; Assert-TauriCli
            $ok = Invoke-Tauri -Argumentos @('build') -Titulo 'Build release'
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
    Write-Host '2) Modo desarrollo (tauri dev via npm)'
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
