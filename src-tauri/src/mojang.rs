//! Tipos del manifiesto de Mojang y del JSON de cada versión,
//! más la evaluación de reglas (OS/features) que usa Minecraft.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const RESOURCES_BASE: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    #[serde(default)]
    pub versions: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub id: String,
    #[serde(rename = "type", default)]
    pub type_: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub url: String,
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibDownloads {
    #[serde(default)]
    pub artifact: Option<Artifact>,
    #[serde(default)]
    pub classifiers: BTreeMap<String, Artifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub action: String,
    #[serde(default)]
    pub features: Option<BTreeMap<String, bool>>,
    #[serde(default)]
    pub os: Option<OsRule>,
}

impl Rule {
    fn matches(&self) -> bool {
        if let Some(os) = &self.os {
            if let Some(name) = &os.name {
                if name != current_os_name() {
                    return false;
                }
            }
            if let Some(arch) = &os.arch {
                if arch != current_arch() {
                    return false;
                }
            }
            // La versión del SO (regex tipo "^10\.") no se comprueba: en la
            // práctica solo distingue Windows 7/10 antiguos y el resto de
            // reglas ya filtran por nombre. Tratarla como coincidente evita
            // descartar librerías necesarias en Windows 11.
            let _ = &os.version;
        }
        if let Some(features) = &self.features {
            for (key, wanted) in features {
                // El launcher no activa ninguna feature opcional (resolución
                // personalizada, demo, etc.): su valor efectivo es false.
                let _ = (key, wanted);
                if *wanted {
                    return false;
                }
            }
        }
        true
    }
}

/// Semántica Mojang: sin reglas -> incluido; si hay reglas, gana la última
/// coincidente (allow/disallow).
pub fn rules_allow(rules: &Option<Vec<Rule>>) -> bool {
    let Some(rules) = rules else { return true };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule.matches() {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<LibDownloads>,
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    /// Formato moderno: mapa clasificador->presente. Legado: string.
    #[serde(default)]
    pub natives: Option<Value>,
    #[serde(default)]
    pub extract: Option<ExtractSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractSpec {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgValue {
    Single(String),
    List(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleArg {
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    pub value: ArgValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    Str(String),
    Rule(RuleArg),
}

impl Arg {
    pub fn values(&self) -> Vec<String> {
        match self {
            Arg::Str(s) => vec![s.clone()],
            Arg::Rule(r) if rules_allow(&r.rules) => match &r.value {
                ArgValue::Single(s) => vec![s.clone()],
                ArgValue::List(v) => v.clone(),
            },
            Arg::Rule(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GameArguments {
    #[serde(default)]
    pub jvm: Vec<Arg>,
    #[serde(default)]
    pub game: Vec<Arg>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndexRef {
    pub url: String,
    #[serde(default)]
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndex {
    #[serde(default)]
    pub objects: BTreeMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDownloads {
    #[serde(default)]
    pub client: Option<Artifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogFile {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogConfig {
    #[serde(default)]
    pub argument: Option<String>,
    #[serde(default)]
    pub file: Option<LogFile>,
    #[serde(rename = "type", default)]
    pub type_: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Logging {
    #[serde(default)]
    pub client: Option<LogConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaVersionSpec {
    #[serde(rename = "majorVersion", default)]
    pub major_version: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDetail {
    pub id: String,
    #[serde(rename = "type", default)]
    pub type_: String,
    #[serde(rename = "mainClass", default)]
    pub main_class: String,
    #[serde(rename = "assetIndex", default)]
    pub asset_index: Option<AssetIndexRef>,
    /// Índice de assets en versiones antiguas (solo el id).
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default)]
    pub downloads: Option<VersionDownloads>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub arguments: Option<GameArguments>,
    #[serde(rename = "minecraftArguments", default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub logging: Option<Logging>,
    #[serde(rename = "javaVersion", default)]
    pub java_version: Option<JavaVersionSpec>,
}

pub fn current_os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "osx",
        other => other,
    }
}

pub fn current_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "x86" => "x86",
        "aarch64" => "arm64",
        other => other,
    }
}

/// "release:1.21", "snapshot:24w01a", "beta/alpha:..." -> "1.21"
pub fn clean_version(v: &str) -> String {
    let v = v.trim();
    for prefix in ["release:", "snapshot:", "beta/alpha:", "beta:", "alpha:"] {
        let lower = v.to_lowercase();
        if lower.starts_with(prefix) {
            return v[prefix.len()..].trim().to_string();
        }
    }
    // Formato "release/1.21" en algunos manifiestos antiguos
    if let Some((_, rest)) = v.split_once('/') {
        if !rest.is_empty()
            && rest
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        {
            return rest.trim().to_string();
        }
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_version_prefixes() {
        assert_eq!(clean_version("1.21.4"), "1.21.4");
        assert_eq!(clean_version("release:1.21"), "1.21");
        assert_eq!(clean_version("snapshot:24w46a"), "24w46a");
    }

    #[test]
    fn rule_arg_parses_like_mojang() {
        let txt = r#"{"rules":[{"action":"allow","os":{"name":"windows"}}],"value":["-XX:HeapDumpPath=x"]}"#;
        let arg: Arg = serde_json::from_str(txt).unwrap();
        let vals = arg.values();
        if current_os_name() == "windows" {
            assert_eq!(vals, vec!["-XX:HeapDumpPath=x".to_string()]);
        } else {
            assert!(vals.is_empty());
        }
    }
}
