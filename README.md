# 🦇 Kurai Launcher
Lanzador de Minecraft **reescrito en Rust** con [Tauri](https://tauri.app): sin Electron, sin Node y sin Chromium embebido. La interfaz web se renderiza con el WebView del sistema (WebView2 en Windows), por lo que el ejecutable pesa pocos MB y consume una fracción de la RAM de la versión anterior.

## 💎 Características
*   **Ligero y rápido:** un solo binario Rust con LTO; el motor de descarga verifica los archivos por SHA-1 en paralelo y en los siguientes arranques apenas toca la red.
*   **Cuentas premium y no premium:** login con Microsoft (device code → Xbox Live → perfil de Minecraft, sin guardar contraseñas) y cuentas offline con UUID estilo Mojang. Las skins locales funcionan vía CustomSkinLoader.
*   **Perfiles compatibles:** lee y escribe el mismo `profiles.json` de la versión Electron (`%APPDATA%/.minecraft/.KuraiLauncher/`), así que tus instancias y ajustes se conservan al actualizar.
*   **Privacidad por defecto:** no se recopilan datos de uso; todo se procesa en local.
*   **Código abierto.**

## 🛠️ Compilar tu propia build
Prerrequisitos: [Rust](https://www.rust-lang.org/tools/install) (stable, toolchain MSVC), [Node.js](https://nodejs.org) LTS (solo para traer el CLI de Tauri precompilado desde npm) y, en Windows, el runtime de WebView2 (ya viene con Windows 10/11) y las Build Tools de Visual Studio con C++.

> ⚠️ En Windows Rust necesita `link.exe` (el linker de MSVC). Si al compilar ves `error: linker 'link.exe' not found`, no tienes instaladas las Build Tools: **VS Code no vale**, es un producto distinto. Instala el workload de C++ con:
>
> ```powershell
> winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --override "--add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --includeRecommended --quiet --wait --norestart"
> ```
>
> O en el instalador gráfico de Build Tools marca **«Desarrollo de escritorio con C++»**. El script `probar.bat` / `dev_test.ps1` detecta este caso y ofrece instalarlo por ti (y carga `vcvars64` para que `rustc` encuentre el linker en esa misma sesión).

```bash
git clone https://github.com/SuzuKurai/KuraiLauncher.git
cd KuraiLauncher

# Instala el Tauri CLI precompilado (NO uses 'cargo install tauri-cli':
# compilarlo desde fuentes tarda varios minutos y necesita el mismo link.exe)
npm install

# Desarrollo
npx tauri dev

# Build release (instalador NSIS en Windows)
npx tauri build
```

O usa el menú interactivo `probar.bat` (dev / tests / build release).

Sin el CLI también puedes compilar solo el binario con `cargo build --release --manifest-path src-tauri/Cargo.toml`.

> La versión se define en `src-tauri/Cargo.toml` (y coincide con `tauri.conf.json`).

## 📞 Contacto y soporte
[Discord](https://discord.gg/vzRnW6SWMv)
