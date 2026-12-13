//! Persistencia en `%APPDATA%/.minecraft/.KuraiLauncher/profiles.json`.
//!
//! Formato idéntico al de la versión Electron para que los perfiles, cuentas
//! y ajustes del usuario se conserven al actualizar. Las cuentas offline se
//! guardan como string (como antes) y las premium como objeto.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn kurai_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join(".minecraft").join(".KuraiLauncher")
}

pub fn profiles_path() -> PathBuf {
    kurai_dir().join("profiles.json")
}

pub fn logs_dir() -> PathBuf {
    kurai_dir().join("logs")
}

pub fn cache_dir() -> PathBuf {
    kurai_dir().join("cache")
}

pub fn ensure_dirs() -> Result<()> {
    for d in [kurai_dir(), logs_dir(), cache_dir()] {
        std::fs::create_dir_all(&d).context("creando directorios del launcher")?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ram: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PremiumAccount {
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(rename = "isPremium", default = "default_true")]
    pub is_premium: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "accessToken"
    )]
    pub access_token: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "refreshToken"
    )]
    pub refresh_token: Option<String>,
    /// Epoch (segundos) en el que caduca el access token de Minecraft.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "expiresAt")]
    pub expires_at: Option<u64>,
    /// Compatibilidad: cuentas guardadas por la versión Electron traían el
    /// objeto `mclcAuth`; el token se rescata de ahí al cargar.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "mclcAuth")]
    pub legacy_mclc_auth: Option<Value>,
}

fn default_true() -> bool {
    true
}

impl PremiumAccount {
    pub fn new(
        username: String,
        uuid: String,
        access_token: String,
        refresh_token: Option<String>,
        expires_at: Option<u64>,
    ) -> Self {
        Self {
            username,
            uuid: Some(uuid),
            is_premium: true,
            access_token: Some(access_token),
            refresh_token,
            expires_at,
            legacy_mclc_auth: None,
        }
    }

    pub fn effective_access_token(&self) -> Option<String> {
        if let Some(t) = &self.access_token {
            if !t.is_empty() {
                return Some(t.clone());
            }
        }
        let m = self.legacy_mclc_auth.as_ref()?;
        for key in ["access_token", "accessToken"] {
            if let Some(s) = m.get(key).and_then(Value::as_str) {
                if !s.is_empty() && s != "0" {
                    return Some(s.to_string());
                }
            }
        }
        None
    }

    pub fn effective_uuid(&self) -> Option<String> {
        if let Some(u) = &self.uuid {
            if !u.is_empty() {
                return Some(u.clone());
            }
        }
        let m = self.legacy_mclc_auth.as_ref()?;
        m.get("uuid").and_then(Value::as_str).map(str::to_string)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Account {
    Offline(String),
    Premium(PremiumAccount),
}

impl Account {
    pub fn username(&self) -> &str {
        match self {
            Account::Offline(s) => s.as_str(),
            Account::Premium(p) => p.username.as_str(),
        }
    }
    pub fn premium_mut(&mut self) -> Option<&mut PremiumAccount> {
        match self {
            Account::Premium(p) => Some(p),
            Account::Offline(_) => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(rename = "maxMemory", default = "default_max_memory")]
    pub max_memory: String,
    #[serde(rename = "minMemory", default = "default_min_memory")]
    pub min_memory: String,
    #[serde(rename = "gamePath", default)]
    pub game_path: String,
    #[serde(rename = "launcherBehavior", default)]
    pub launcher_behavior: String,
    #[serde(rename = "jvmArgs", default)]
    pub jvm_args: String,
    #[serde(rename = "saveLogs", default)]
    pub save_logs: bool,
    #[serde(rename = "updateChannel", default)]
    pub update_channel: String,
    #[serde(rename = "snowEffect", default)]
    pub snow_effect: Option<bool>,
    /// Claves desconocidas/futuras: se conservan tal cual al guardar.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn default_max_memory() -> String {
    "4G".to_string()
}
fn default_min_memory() -> String {
    "2G".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_memory: default_max_memory(),
            min_memory: default_min_memory(),
            game_path: String::new(),
            launcher_behavior: String::new(),
            jvm_args: String::new(),
            save_logs: false,
            update_channel: String::new(),
            snow_effect: None,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LauncherData {
    #[serde(default)]
    pub list: Vec<Profile>,
    #[serde(rename = "selectedProfile", default)]
    pub selected_profile: String,
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// Siempre string (nombre de usuario) al salir hacia el frontend.
    #[serde(
        rename = "selectedAccount",
        default,
        deserialize_with = "de_selected_account"
    )]
    pub selected_account: String,
    #[serde(default)]
    pub settings: Settings,
}

fn de_selected_account<'de, D>(d: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::String(s) => s,
        Value::Object(m) => m
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    })
}

impl LauncherData {
    pub fn sanitize(mut self) -> Self {
        self.accounts.retain(|a| {
            let n = a.username();
            !n.is_empty() && !n.contains("[object Object]")
        });
        // Las cuentas premium heredadas de Electron pueden no traer
        // isPremium explícito si el objeto venía incompleto; no tocamos nada más.
        self
    }

    pub fn load() -> Self {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Self::load_unlocked()
    }

    fn load_unlocked() -> Self {
        if let Err(e) = ensure_dirs() {
            eprintln!("[Perfiles] No se pudieron crear carpetas: {e}");
        }
        let path = profiles_path();
        match std::fs::read_to_string(&path) {
            Ok(txt) => match serde_json::from_str::<LauncherData>(&txt) {
                Ok(mut data) => {
                    data = data.sanitize();
                    // Si la cuenta seleccionada ya no existe, limpiar la selección.
                    if !data.selected_account.is_empty()
                        && !data
                            .accounts
                            .iter()
                            .any(|a| a.username() == data.selected_account)
                    {
                        data.selected_account.clear();
                    }
                    data
                }
                Err(e) => {
                    eprintln!("[Perfiles] profiles.json corrupto, empezando desde cero: {e}");
                    LauncherData::default()
                }
            },
            Err(_) => LauncherData::default(),
        }
    }

    pub fn save(&self) -> Result<()> {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        self.save_unlocked()
    }

    fn save_unlocked(&self) -> Result<()> {
        ensure_dirs()?;
        let path = profiles_path();
        let tmp = path.with_extension("json.tmp");
        let txt = serde_json::to_string_pretty(&self.clone().sanitize())?;
        std::fs::write(&tmp, txt).context("escribiendo profiles.json")?;
        // Rename atómico: un corte de luz no deja el archivo a medias.
        std::fs::rename(&tmp, &path).context("guardando profiles.json")?;
        Ok(())
    }

    pub fn mutate<F: FnOnce(&mut LauncherData)>(f: F) -> Result<Self> {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut data = Self::load_unlocked();
        f(&mut data);
        data.save_unlocked()?;
        Ok(data)
    }

    pub fn save_profile(&self, incoming: &Profile) -> Self {
        let mut data = self.clone();
        match data.list.iter_mut().find(|p| p.id == incoming.id) {
            Some(existing) => {
                if !incoming.name.is_empty() {
                    existing.name = incoming.name.clone();
                }
                if !incoming.version.is_empty() {
                    existing.version = incoming.version.clone();
                }
                if !incoming.ram.is_empty() {
                    existing.ram = incoming.ram.clone();
                }
                if !incoming.path.is_empty() {
                    existing.path = incoming.path.clone();
                }
            }
            None => data.list.push(incoming.clone()),
        }
        if data.selected_profile.is_empty() {
            data.selected_profile = incoming.id.clone();
        }
        let _ = data.save();
        data
    }

    pub fn merge_settings(&self, patch: &Value) -> Self {
        let mut data = self.clone();
        if let Value::Object(patch_map) = patch {
            let mut merged = serde_json::to_value(&data.settings).unwrap_or_else(|_| json!({}));
            if let Value::Object(ref mut m) = merged {
                for (k, v) in patch_map {
                    m.insert(k.clone(), v.clone());
                }
            }
            if let Ok(s) = serde_json::from_value::<Settings>(merged) {
                data.settings = s;
            }
        }
        let _ = data.save();
        data
    }

    pub fn find_account(&self, username: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.username() == username)
    }

    pub fn active_username(&self) -> String {
        if !self.selected_account.is_empty() {
            return self.selected_account.clone();
        }
        self.accounts
            .first()
            .map(|a| a.username().to_string())
            .unwrap_or_else(|| "KuraiUser".to_string())
    }

    pub fn selected_profile_obj(&self) -> Option<&Profile> {
        self.list.iter().find(|p| p.id == self.selected_profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_profiles_json() {
        let txt = r#"{
            "list": [{"id":"prof_1","name":"Vanilla","version":"1.21","ram":"","path":""}],
            "selectedProfile": "prof_1",
            "accounts": ["Steve", {"username":"Alex","uuid":"abc","isPremium":true,"mclcAuth":{"access_token":"tok123","uuid":"abc"}}],
            "selectedAccount": {"username":"Alex"},
            "settings": {"maxMemory":"8G","snowEffect":false,"customFutureKey":42}
        }"#;
        let data: LauncherData = serde_json::from_str(txt).expect("parse");
        assert_eq!(data.selected_account, "Alex");
        assert_eq!(data.accounts.len(), 2);
        assert!(matches!(
            data.accounts[1],
            Account::Premium(ref p) if p.is_premium
        ));
        assert_eq!(
            match &data.accounts[1] {
                Account::Premium(p) => p.effective_access_token().unwrap(),
                Account::Offline(_) => panic!("debe ser premium"),
            },
            "tok123"
        );
        assert_eq!(
            data.settings
                .extra
                .get("customFutureKey")
                .and_then(Value::as_i64),
            Some(42)
        );
    }

    #[test]
    fn filters_object_object_accounts() {
        let txt = r#"{"list":[],"selectedProfile":"","accounts":["[object Object]","Steve"],"selectedAccount":"","settings":{}}"#;
        let data: LauncherData = serde_json::from_str::<LauncherData>(txt)
            .unwrap()
            .sanitize();
        assert_eq!(data.accounts.len(), 1);
        assert_eq!(data.accounts[0].username(), "Steve");
    }
}
