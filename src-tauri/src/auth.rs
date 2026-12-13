//! Autenticación: cuentas offline (UUID estilo Mojang, igual que Electron)
//! y cuentas Microsoft Premium (device-code -> Xbox Live -> XSTS -> Minecraft).
//! Nunca se guardan contraseñas: solo tokens OAuth con refresh token.

use anyhow::{Context, Result};
use serde::Deserialize;

pub const MICROSOFT_CLIENT_ID: &str = "249d8bd5-fbef-42a3-a443-05e94664b93e";
const TOKEN_ENDPOINT: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const DEVICECODE_ENDPOINT: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const XLIVE_AUTH: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH: &str = "https://xsts.auth.xboxlive.com/authorize";
const MC_LOGIN_XBOX: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile";

/// UUID offline idéntico al de la versión JS:
/// md5("OfflinePlayer:<nombre>") con versión 4 y variante 'a' forzadas.
pub fn offline_uuid(username: &str) -> String {
    let hash = hex::encode(md5::compute(format!("OfflinePlayer:{username}").as_bytes()).0);
    format!(
        "{}-{}-4{}-a{}-{}",
        &hash[0..8],
        &hash[8..12],
        &hash[13..16],
        &hash[17..20],
        &hash[20..32]
    )
}

#[derive(Debug, Clone, Default)]
pub struct AuthInfo {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    pub xuid: String,
    pub is_premium: bool,
    /// Si se renovó el token, el nuevo refresh token (MS los rota) a persistir.
    pub rotated_refresh_token: Option<String>,
    pub expires_at: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResp {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}
fn default_interval() -> u64 {
    5
}

#[derive(Debug, Deserialize)]
struct TokenResp {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct XboxAuthResp {
    #[serde(rename = "Token")]
    token: Option<String>,
    #[serde(rename = "DisplayClaims")]
    display_claims: Option<XboxClaims>,
}
#[derive(Debug, Deserialize)]
struct XboxClaims {
    xui: Option<Vec<XboxXui>>,
}
#[derive(Debug, Deserialize)]
struct XboxXui {
    uhs: Option<String>,
}

#[derive(Debug, Deserialize)]
struct XstsResp {
    #[serde(rename = "Token")]
    token: Option<String>,
    #[serde(rename = "XErr")]
    xerr: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct McProfile {
    id: String,
    name: String,
}

pub struct PremiumLogin {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
}

fn now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Flujo completo de login premium. `on_user_code` recibe (uri, user_code)
/// para mostrarlo/abrirlo en el navegador mientras se espera la aprobación.
pub async fn login_microsoft(
    client: &reqwest::Client,
    on_user_code: &(dyn Fn(&str, &str) + Send + Sync),
) -> Result<PremiumLogin> {
    let dc: DeviceCodeResp = client
        .post(DEVICECODE_ENDPOINT)
        .form(&[
            ("client_id", MICROSOFT_CLIENT_ID),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("solicitando código de dispositivo")?;

    on_user_code(&dc.verification_uri, &dc.user_code);

    // Polling hasta que el usuario apruebe (o expire el código).
    let deadline = now_epoch()
        + if dc.expires_in > 0 {
            dc.expires_in
        } else {
            900
        };
    let mut interval = dc.interval.max(1);
    let msa_token_resp: TokenResp = loop {
        if now_epoch() > deadline {
            anyhow::bail!("El código de inicio de sesión expiró. Inténtalo de nuevo.");
        }
        tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        let resp: TokenResp = client
            .post(TOKEN_ENDPOINT)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", MICROSOFT_CLIENT_ID),
                ("device_code", &dc.device_code),
            ])
            .send()
            .await?
            .json()
            .await
            .context("esperando autorización de Microsoft")?;
        match resp.error.as_deref() {
            Some("authorization_pending") => continue,
            Some("slow_down") => {
                interval += 5;
                continue;
            }
            Some(other) => anyhow::bail!(
                "Microsoft: {other} {}",
                resp.error_description.unwrap_or_default()
            ),
            None => break resp,
        }
    };
    let msa_token = msa_token_resp
        .access_token
        .context("Microsoft no devolvió access token")?;
    let refresh_token = msa_token_resp.refresh_token.clone();
    let (access_token, username, uuid, expires_at) = exchange_inner(client, &msa_token).await?;
    Ok(PremiumLogin {
        username,
        uuid,
        access_token,
        refresh_token,
        expires_at,
    })
}

#[derive(Debug, Deserialize)]
struct McLoginFull {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

async fn exchange_inner(
    client: &reqwest::Client,
    msa_token: &str,
) -> Result<(String, String, String, Option<u64>)> {
    // 1. Xbox Live
    let xbl: XboxAuthResp = client
        .post(XLIVE_AUTH)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={msa_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("autenticación Xbox Live")?;
    let xbl_token = xbl.token.context("Xbox Live no devolvió token")?;
    let xui = xbl
        .display_claims
        .and_then(|c| c.xui)
        .and_then(|v| v.into_iter().next())
        .context("Xbox Live sin datos de usuario")?;
    let uhs = xui.uhs.context("Xbox Live sin UHS")?;

    // 2. XSTS
    let xsts: XstsResp = client
        .post(XSTS_AUTH)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl_token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?
        .json()
        .await
        .context("autorización XSTS")?;
    if let Some(xerr) = xsts.xerr {
        let msg = match xerr {
            2148916233 => "Esta cuenta Microsoft no tiene un perfil de Xbox. Crea uno en xbox.com para poder jugar premium.",
            2148916238 => "La cuenta es menor de edad y necesita permisos familiares para Xbox Live.",
            _ => "Error de XSTS al autorizar Minecraft.",
        };
        anyhow::bail!("{msg} (XErr {xerr})");
    }
    let xsts_token = xsts.token.context("XSTS no devolvió token")?;

    // 3. Login en Minecraft
    let login: McLoginFull = client
        .post(MC_LOGIN_XBOX)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("login en Minecraft")?;
    let expires_at = if login.expires_in > 0 {
        Some(now_epoch() + login.expires_in)
    } else {
        None
    };

    // 4. Perfil
    let profile: McProfile = client
        .get(MC_PROFILE)
        .bearer_auth(&login.access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("obteniendo perfil de Minecraft")?;

    Ok((login.access_token, profile.name, profile.id, expires_at))
}

async fn refresh_with_msa(
    client: &reqwest::Client,
    refresh_token: &str,
) -> Result<(String, String, String, Option<u64>, Option<String>)> {
    let resp: TokenResp = client
        .post(TOKEN_ENDPOINT)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", MICROSOFT_CLIENT_ID),
            ("refresh_token", refresh_token),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("renovando token de Microsoft")?;
    let msa = resp.access_token.context("Microsoft no renovó el token")?;
    let new_refresh = resp.refresh_token.clone();
    let (tok, user, uuid, exp) = exchange_inner(client, &msa).await?;
    Ok((tok, user, uuid, exp, new_refresh))
}

/// Si la cuenta premium tiene refresh token y el access token caducó (o no
/// hay expiración conocida pero se puede renovar), devuelve un AuthInfo listo.
/// Devuelve None si no hay forma de obtener un token válido.
pub async fn resolve_premium(
    client: &reqwest::Client,
    username: &str,
    uuid: &str,
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_at: Option<u64>,
) -> Result<Option<AuthInfo>> {
    let expired = matches!(expires_at, Some(exp) if exp <= now_epoch() + 60);
    if !expired {
        if let Some(t) = access_token {
            if !t.is_empty() {
                return Ok(Some(AuthInfo {
                    username: username.to_string(),
                    uuid: uuid.to_string(),
                    access_token: t,
                    xuid: String::new(),
                    is_premium: true,
                    rotated_refresh_token: None,
                    expires_at,
                }));
            }
        }
    }
    if let Some(rt) = refresh_token {
        let fresh = refresh_with_msa(client, &rt).await?;
        return Ok(Some(AuthInfo {
            username: fresh.1,
            uuid: fresh.2,
            access_token: fresh.0,
            xuid: String::new(),
            is_premium: true,
            rotated_refresh_token: fresh.4,
            expires_at: fresh.3,
        }));
    }
    Ok(None)
}

pub fn dashed_uuid(uuid: &str) -> String {
    let clean: String = uuid.chars().filter(|c| *c != '-').collect();
    if clean.len() == 32 && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        format!(
            "{}-{}-{}-{}-{}",
            &clean[0..8],
            &clean[8..12],
            &clean[12..16],
            &clean[16..20],
            &clean[20..32]
        )
    } else {
        uuid.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_is_deterministic_and_shaped_like_original() {
        let u = offline_uuid("Steve");
        assert_eq!(u.len(), 36);
        assert_eq!(u, offline_uuid("Steve"));
        assert_ne!(u, offline_uuid("Alex"));
        assert_eq!(&u[14..15], "4");
        assert_eq!(&u[19..20], "a");
    }

    #[test]
    fn dashes_32_hex_uuid() {
        assert_eq!(
            dashed_uuid("0123456789abcdef0123456789abcdef"),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
        assert_eq!(dashed_uuid("ya-guionado"), "ya-guionado");
    }
}
