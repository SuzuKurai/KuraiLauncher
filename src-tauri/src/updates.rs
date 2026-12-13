//! Comprobación de actualizaciones contra GitHub Releases,
//! respetando el canal (estable/beta) elegido por el usuario.

use anyhow::Result;
use serde::{Deserialize, Serialize};

const RELEASES_URL: &str = "https://api.github.com/repos/SuzuKurai/KuraiLauncher/releases";

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    html_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    #[serde(rename = "hasUpdate")]
    pub has_update: bool,
    pub current: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn check_for_updates(
    client: &reqwest::Client,
    current_version: &str,
    user_channel: &str,
) -> UpdateInfo {
    let allow_prereleases =
        user_channel == "beta" || current_version.to_lowercase().contains("beta");

    let releases: Vec<GhRelease> = match fetch(client).await {
        Ok(r) => r,
        Err(_) => {
            return UpdateInfo {
                has_update: false,
                current: current_version.to_string(),
                latest: Some(current_version.to_string()),
                url: None,
                message: None,
                error: Some("Error al conectar con el servidor de actualizaciones.".to_string()),
            };
        }
    };

    if releases.is_empty() {
        return UpdateInfo {
            has_update: false,
            current: current_version.to_string(),
            latest: Some(current_version.to_string()),
            url: None,
            message: Some("No se encontraron lanzamientos disponibles.".to_string()),
            error: None,
        };
    }

    let valid = releases.iter().find(|r| allow_prereleases || !r.prerelease);
    let Some(latest) = valid else {
        return UpdateInfo {
            has_update: false,
            current: current_version.to_string(),
            latest: Some(current_version.to_string()),
            url: None,
            message: Some(
                "No hay actualizaciones disponibles en el canal seleccionado.".to_string(),
            ),
            error: None,
        };
    };

    let latest_tag = latest.tag_name.trim_start_matches('v').to_string();
    if latest_tag != current_version {
        UpdateInfo {
            has_update: true,
            current: current_version.to_string(),
            latest: Some(latest_tag),
            url: Some(latest.html_url.clone().unwrap_or_else(|| {
                "https://github.com/SuzuKurai/KuraiLauncher/releases".to_string()
            })),
            message: None,
            error: None,
        }
    } else {
        UpdateInfo {
            has_update: false,
            current: current_version.to_string(),
            latest: Some(latest_tag),
            url: None,
            message: None,
            error: None,
        }
    }
}

async fn fetch(client: &reqwest::Client) -> Result<Vec<GhRelease>> {
    let resp = client
        .get(RELEASES_URL)
        .header("User-Agent", "KuraiLauncher")
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.json().await?)
}
