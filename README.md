# 🦇 Kurai Launcher
Lanzador de Minecraft **reescrito en Rust** con [Tauri](https://tauri.app): sin Electron, sin Node y sin Chromium embebido. La interfaz web se renderiza con el WebView del sistema (WebView2 en Windows), por lo que el ejecutable pesa pocos MB y consume una fracción de la RAM de la versión anterior.

## 💎 Características
*   **Ligero y rápido:** un solo binario Rust con LTO; el motor de descarga verifica los archivos por SHA-1 en paralelo y en los siguientes arranques apenas toca la red.
*   **Cuentas premium y no premium:** login con Microsoft (device code → Xbox Live → perfil de Minecraft, sin guardar contraseñas) y cuentas offline con UUID estilo Mojang. Las skins locales funcionan vía CustomSkinLoader.
*   **Perfiles compatibles:** lee y escribe el mismo `profiles.json` de la versión Electron (`%APPDATA%/.minecraft/.KuraiLauncher/`), así que tus instancias y ajustes se conservan al actualizar.
*   **Privacidad por defecto:** no se recopilan datos de uso; todo se procesa en local.
*   **Código abierto.**

## 🛠️ Compilar tu propia build
Prerrequisitos: [Rust](https://www.rust-lang.org/tools/install) (stable), el CLI de Tauri y, en Windows, el runtime de WebView2 (ya viene con Windows 10/11) y las Build Tools de Visual Studio.

```bash
git clone https://github.com/SuzuKurai/KuraiLauncher.git
cd KuraiLauncher

# Desarrollo
cargo install tauri-cli --version "^2"
cargo tauri dev

# Build release (instalador NSIS en Windows)
cargo tauri build
```

Sin el CLI también puedes compilar solo el binario con `cargo build --release --manifest-path src-tauri/Cargo.toml`.

> La versión se define en `src-tauri/Cargo.toml` (y coincide con `tauri.conf.json`).

## 📞 Contacto y soporte
[Discord](https://discord.gg/vzRnW6SWMv)
