//! Skins locales para cuentas no-premium vía CustomSkinLoader
//! (misma configuración que escribía la versión Electron).

use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::path::Path;

pub fn clean_base64(data: &str) -> Option<Vec<u8>> {
    let mut s = data.trim().to_string();
    if let Some(idx) = s.find(";base64,") {
        s = s[idx + ";base64,".len()..].to_string();
    }
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() {
        return None;
    }
    STANDARD.decode(&s).ok()
}

pub fn setup_custom_skin_loader(
    root: &Path,
    username: &str,
    base64_data: Option<&str>,
) -> Result<()> {
    let config = serde_json::json!({
        "version": 14,
        "loadlist": [
            { "name": "KuraiLocal", "type": "LocalSkin", "root": ".KuraiLauncher" },
            { "name": "Mojang", "type": "MojangAPI" }
        ]
    });
    let text = serde_json::to_string_pretty(&config)?;
    for dir in [
        root.join("CustomSkinLoader"),
        root.join("config").join("CustomSkinLoader"),
    ] {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("CustomSkinLoader.json"), &text)?;
    }

    let skins_dir = root.join(".KuraiLauncher").join("skins");
    std::fs::create_dir_all(&skins_dir)?;
    if let Some(b64) = base64_data {
        if let Some(bytes) = clean_base64(b64) {
            std::fs::write(skins_dir.join(format!("{username}.png")), bytes)?;
            eprintln!("[SKIN SYSTEM] Skin local guardada para {username}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_data_url_prefix() {
        let bytes = clean_base64("data:image/png;base64,aGVsbG8=").unwrap();
        assert_eq!(bytes, b"hello");
        assert!(clean_base64("").is_none());
        assert!(clean_base64("   ").is_none());
    }
}
