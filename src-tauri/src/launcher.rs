//! Motor de lanzamiento de Minecraft (equivalente a minecraft-launcher-core):
//! manifiesto -> JSON de versión -> cliente/librerías/assets/natives en
//! paralelo con verificación SHA-1 -> argumentos vanilla -> proceso Java.

use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

use crate::auth::{dashed_uuid, AuthInfo};
use crate::data::{self, LauncherData};
use crate::discord::DiscordHandle;
use crate::download::{self, DownloadTask};
use crate::mojang::{
    clean_version, current_arch, current_os_name, rules_allow, Artifact, AssetIndex, Library,
    VersionDetail, VersionManifest, MANIFEST_URL, RESOURCES_BASE,
};

const CONCURRENCY: usize = 16;

fn emit_status(app: &AppHandle, msg: &str) {
    let _ = app.emit("status-msg", msg.to_string());
}

#[derive(Serialize, Clone)]
struct Progress {
    task: String,
    #[serde(rename = "type")]
    type_: String,
    current: u64,
    total: u64,
}

fn emit_progress(app: &AppHandle, task: &str, current: u64, total: u64) {
    let _ = app.emit(
        "progress",
        Progress {
            task: task.to_string(),
            type_: "download".to_string(),
            current,
            total,
        },
    );
}

/// Parsea "4G", "2G", "4096M", "4096" como hacía la versión JS.
pub fn parse_ram_to_mb(s: &str, default_mb: u32) -> u32 {
    let s = s.trim().to_lowercase();
    if s.is_empty() {
        return default_mb;
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(num) = digits.parse::<u32>() else {
        return default_mb;
    };
    if num == 0 {
        return default_mb;
    }
    if s.contains('t') {
        num.saturating_mul(1024 * 1024)
    } else if s.contains('g') {
        num.saturating_mul(1024)
    } else {
        num
    }
}

/// División de argumentos con comillas simples/dobles (para minecraftArguments
/// legado y para los JVM args personalizados del usuario).
pub fn split_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();
    let mut has_token = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if !in_single => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    has_token = true;
                }
            }
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn maven_path(lib_name: &str) -> Option<PathBuf> {
    // group:artifact:version[:classifier][@ext]
    let (coords, ext) = match lib_name.split_once('@') {
        Some((c, e)) => (c, e.to_string()),
        None => (lib_name, "jar".to_string()),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let classifier = if parts.len() >= 4 {
        format!("-{}", parts[3])
    } else {
        String::new()
    };
    Some(
        PathBuf::from(group.replace('.', "/"))
            .join(artifact)
            .join(version)
            .join(format!("{artifact}-{version}{classifier}.{ext}")),
    )
}

/// Elige el clasificador de natives correcto para este SO/arquitectura.
fn select_native_classifier(lib: &Library) -> Option<(String, Artifact)> {
    let downloads = lib.downloads.as_ref()?;
    if downloads.classifiers.is_empty() {
        return None;
    }
    let os = current_os_name();
    let arch = current_arch();
    let os_aliases: &[&str] = if os == "osx" {
        &["osx", "macos"]
    } else {
        &[os]
    };

    let mut best: Option<(i32, String, Artifact)> = None;
    for (key, artifact) in &downloads.classifiers {
        let k = key.to_lowercase();
        if !k.contains("natives") && !k.starts_with(os) && !os_aliases.iter().any(|a| k.contains(a))
        {
            continue;
        }
        // Debe mencionar nuestro SO y no otro.
        if !os_aliases.iter().any(|a| k.contains(a)) {
            continue;
        }
        let other_os = ["windows", "linux", "osx", "macos"].iter().any(|o| {
            *o != os
                && !(*o == "macos" && os == "osx")
                && !(*o == "osx" && os == "osx")
                && k.contains(o)
        });
        if other_os {
            continue;
        }
        // Arquitectura incompatible -> descartar.
        if k.contains("arm64") && arch != "arm64" {
            continue;
        }
        if k.contains("arm32") && arch != "arm" {
            continue;
        }
        if (k.contains("x86_64") || k.ends_with("-64")) && arch == "x86" {
            continue;
        }
        if k.contains("-x86") && !k.contains("x86_64") && arch != "x86" {
            continue;
        }

        let mut score = 10;
        if k == format!("natives-{os}-{arch}")
            || os_aliases
                .iter()
                .any(|a| k == format!("natives-{a}-{arch}"))
        {
            score += 100;
        } else if k == format!("natives-{os}")
            || os_aliases.iter().any(|a| k == format!("natives-{a}"))
        {
            score += 80;
        }
        if k.contains(arch) {
            score += 40;
        }
        if best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
            best = Some((score, key.clone(), artifact.clone()));
        }
    }
    best.map(|(_, k, a)| (k, a))
}

/// Clasificador de una entrada de natives separada, si la librería lo es:
/// `org.lwjgl:lwjgl:3.3.1:natives-windows` -> "natives-windows".
/// (Formato actual de Mojang; el antiguo usaba el mapa `classifiers`.)
fn native_entry_classifier(lib: &Library) -> Option<String> {
    let coords = lib.name.split('@').next().unwrap_or(&lib.name);
    let classifier = coords.split(':').nth(3)?.to_lowercase();
    if classifier.starts_with("natives") {
        Some(classifier)
    } else {
        None
    }
}

/// ¿El clasificador sirve para este SO/arquitectura? Devuelve puntuación
/// (mayor = mejor) o None si hay que descartarlo. Las entradas separadas
/// de Mojang a veces no restringen por arquitectura en `rules`
/// (p.ej. `natives-windows` y `natives-windows-arm64` conviven), así que
/// hay que filtrar también aquí para no extraer DLLs ARM en un PC x86_64.
fn classifier_score(classifier: &str) -> Option<i32> {
    let os = current_os_name();
    let arch = current_arch();
    let k = classifier.to_lowercase();
    let os_aliases: &[&str] = if os == "osx" {
        &["osx", "macos"]
    } else {
        &[os]
    };
    if !os_aliases.iter().any(|a| k.contains(a)) {
        return None;
    }
    let other_os = ["windows", "linux", "osx", "macos"].iter().any(|o| {
        *o != os
            && !(*o == "macos" && os == "osx")
            && !(*o == "osx" && os == "osx")
            && k.contains(o)
    });
    if other_os {
        return None;
    }
    if k.contains("arm64") && arch != "arm64" {
        return None;
    }
    if k.contains("arm32") && arch != "arm" {
        return None;
    }
    if (k.contains("x86_64") || k.ends_with("-64")) && arch == "x86" {
        return None;
    }
    if k.contains("-x86") && !k.contains("x86_64") && arch != "x86" {
        return None;
    }
    let mut score = 10;
    if os_aliases
        .iter()
        .any(|a| k == format!("natives-{a}-{arch}"))
    {
        score += 100;
    } else if os_aliases.iter().any(|a| k == format!("natives-{a}")) {
        score += 80;
    }
    if k.contains(arch) {
        score += 40;
    }
    Some(score)
}

fn extract_natives(jar_path: &Path, out_dir: &Path, exclude: &[String]) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    // Diseño de carpetas según la versión de Minecraft:
    // - antiguo: -Djava.library.path=${natives_directory}          -> DLLs en la raíz
    // - 26.x:    -Djava.library.path=${natives_directory}/java     -> DLLs en java/
    //            (-Djna.tmpdir=.../jna, -Dorg.lwjgl...ExtractPath=.../lwjgl y
    //             -Dio.netty.native.workdir=.../netty los crea/gestiona el juego)
    // Se escriben en ambos sitios para que funcione con cualquier versión.
    let java_dir = out_dir.join("java");
    std::fs::create_dir_all(&java_dir)?;
    let bytes =
        std::fs::read(jar_path).with_context(|| format!("leyendo {}", jar_path.display()))?;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).context("abriendo jar de natives")?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).context("leyendo entrada del zip")?;
        let name = entry.name().to_string();
        if name.ends_with('/') {
            continue;
        }
        if exclude
            .iter()
            .any(|p| !p.is_empty() && name.starts_with(p.as_str()))
        {
            continue;
        }
        if name.starts_with("META-INF/") || name.contains(".git/") {
            continue;
        }
        let lower = name.to_lowercase();
        if !(lower.ends_with(".dll")
            || lower.ends_with(".so")
            || lower.ends_with(".dylib")
            || lower.ends_with(".jnilib"))
        {
            continue;
        }
        // Solo el nombre de archivo (las natives no van en subcarpetas del
        // propio JAR: p.ej. lwjgl trae windows/x64/org/lwjgl/lwjgl.dll).
        let file_name = Path::new(&name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or(name.clone());
        // Leer una sola vez y escribir en raíz y en java/ (copia barata, <50 MB).
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        std::fs::write(out_dir.join(&file_name), &buf)?;
        std::fs::write(java_dir.join(&file_name), &buf)?;
    }
    Ok(())
}

pub(crate) async fn fetch_manifest(client: &reqwest::Client) -> Result<VersionManifest> {
    let cache = data::cache_dir().join("version_manifest_v2.json");
    match download::fetch_json::<VersionManifest>(client, MANIFEST_URL).await {
        Ok(m) => {
            if let Ok(txt) = serde_json::to_string(&m) {
                let _ = tokio::fs::write(&cache, txt).await;
            }
            Ok(m)
        }
        Err(e) => {
            // Sin red: usar la copia en caché si existe.
            let txt = tokio::fs::read_to_string(&cache)
                .await
                .context("sin conexión y sin manifiesto en caché")?;
            serde_json::from_str(&txt)
                .context("manifiesto en caché corrupto")
                .map_err(|_| e)
        }
    }
}

async fn fetch_version_detail(
    client: &reqwest::Client,
    root: &Path,
    version_id: &str,
    url: &str,
) -> Result<VersionDetail> {
    let dir = root.join("versions").join(version_id);
    tokio::fs::create_dir_all(&dir).await?;
    let file = dir.join(format!("{version_id}.json"));
    if !url.is_empty() {
        if let Ok(detail) = download::fetch_json::<VersionDetail>(client, url).await {
            if let Ok(txt) = serde_json::to_string(&detail) {
                let _ = tokio::fs::write(&file, txt).await;
            }
            return Ok(detail);
        }
    }
    // Fallback offline: JSON ya en disco.
    let txt = tokio::fs::read_to_string(&file).await.with_context(|| {
        format!("no se pudo descargar la versión {version_id} ni está en disco")
    })?;
    Ok(serde_json::from_str(&txt)?)
}

fn substitute(arg: &str, vars: &HashMap<String, String>) -> String {
    let mut out = arg.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("${{{k}}}"), v);
    }
    out
}

/// Punto de entrada del comando `launch-game`.
pub async fn launch_game(
    app: AppHandle,
    discord: DiscordHandle,
    auth: AuthInfo,
    skin_base64: Option<String>,
) -> Result<()> {
    let data = LauncherData::load();
    let settings = data.settings.clone();
    let profile = data
        .selected_profile_obj()
        .cloned()
        .context("Error: Selecciona o crea un perfil primero.")?;

    let clean = clean_version(&profile.version);
    if clean.is_empty() {
        anyhow::bail!("Error: el perfil no tiene una versión válida.");
    }

    discord.set("Preparando Minecraft", format!("Cuenta: {}", auth.username));
    emit_status(&app, &format!("Iniciando Minecraft versión {clean}..."));

    // Raíz del juego (misma prioridad que en Electron).
    let default_root = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".minecraft");
    let root: PathBuf = if !settings.game_path.trim().is_empty() {
        PathBuf::from(settings.game_path.trim())
    } else if !profile.path.trim().is_empty() {
        PathBuf::from(profile.path.trim())
    } else {
        default_root
    };
    tokio::fs::create_dir_all(&root).await?;
    tokio::fs::create_dir_all(root.join("versions")).await?;

    // Skin local solo para cuentas no-premium.
    if !auth.is_premium {
        if let Err(e) =
            crate::skins::setup_custom_skin_loader(&root, &auth.username, skin_base64.as_deref())
        {
            eprintln!("[SKIN SYSTEM] Error: {e}");
        }
    }

    let client = download::http_client()?;
    emit_status(&app, "Consultando versiones de Mojang...");
    let manifest = fetch_manifest(&client).await?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == clean)
        .with_context(|| format!("Versión de Minecraft no encontrada: {clean}"))?;

    emit_status(
        &app,
        &format!("Descargando/actualizando Minecraft {clean}..."),
    );
    let version = fetch_version_detail(&client, &root, &clean, &entry.url).await?;
    let version_type = if version.type_.is_empty() {
        "release".to_string()
    } else {
        version.type_.clone()
    };
    let main_class = if version.main_class.is_empty() {
        "net.minecraft.client.main.Main".to_string()
    } else {
        version.main_class.clone()
    };

    let version_dir = root.join("versions").join(&clean);
    let natives_dir = version_dir.join(format!("{clean}-natives"));
    tokio::fs::create_dir_all(&natives_dir).await?;

    // ---- Tareas de descarga: cliente + librerías ----
    let mut tasks: Vec<DownloadTask> = Vec::new();
    let mut classpath: Vec<PathBuf> = Vec::new();

    if let Some(client_art) = version.downloads.as_ref().and_then(|d| d.client.clone()) {
        let p = version_dir.join(format!("{clean}.jar"));
        classpath.push(p.clone());
        tasks.push(DownloadTask {
            url: client_art.url.clone(),
            path: p,
            sha1: client_art.sha1.clone(),
            size: client_art.size,
            verify_sha: true,
        });
    } else {
        classpath.push(version_dir.join(format!("{clean}.jar")));
    }

    let mut native_jars: Vec<(PathBuf, String, Vec<String>)> = Vec::new(); // (jar, marcador sha, excludes)

    // Entradas de natives separadas (formato actual): por cada librería base
    // (`grupo:artefacto:versión`) puede haber varias entradas
    // (`:natives-windows`, `:natives-windows-arm64`, ...) que las `rules`
    // no siempre distinguen por arquitectura. Se elige la mejor para este
    // equipo y el resto se ignora (ni descarga ni classpath).
    let native_base = |lib: &Library| -> String {
        let coords = lib.name.split('@').next().unwrap_or(&lib.name);
        coords.split(':').take(3).collect::<Vec<_>>().join(":")
    };
    let mut best_native_entry: HashMap<String, (i32, usize)> = HashMap::new();
    for (idx, lib) in version.libraries.iter().enumerate() {
        if !rules_allow(&lib.rules) {
            continue;
        }
        if let Some(cl) = native_entry_classifier(lib) {
            if let Some(score) = classifier_score(&cl) {
                let base = native_base(lib);
                match best_native_entry.get(&base) {
                    Some((best_score, _)) if *best_score >= score => {}
                    _ => {
                        best_native_entry.insert(base, (score, idx));
                    }
                }
            }
        }
    }

    for (idx, lib) in version.libraries.iter().enumerate() {
        if !rules_allow(&lib.rules) {
            continue;
        }
        // Entrada de natives separada: su artefacto es el jar de natives.
        // Se descarga, se extrae Y va al classpath: desde 1.21.9/26.x el
        // propio juego (NativeLibrariesBootstrap/LWJGL) extrae las DLLs
        // desde el JAR del classpath; en versiones antiguas el JAR de
        // natives en el classpath es inocuo (solo contiene binarios).
        if native_entry_classifier(lib).is_some() {
            let base = native_base(lib);
            let is_best = best_native_entry
                .get(&base)
                .map(|(_, i)| *i == idx)
                .unwrap_or(false);
            if is_best {
                if let Some(art) = lib.downloads.as_ref().and_then(|d| d.artifact.clone()) {
                    if let Some(rel) = maven_path(&lib.name) {
                        let p = root.join("libraries").join(rel);
                        if !classpath.contains(&p) {
                            classpath.push(p.clone());
                        }
                        let excludes = lib
                            .extract
                            .as_ref()
                            .map(|e| e.exclude.clone())
                            .unwrap_or_default();
                        native_jars.push((p.clone(), art.sha1.clone(), excludes));
                        tasks.push(DownloadTask {
                            url: art.url.clone(),
                            path: p,
                            sha1: art.sha1.clone(),
                            size: art.size,
                            verify_sha: true,
                        });
                    }
                }
            }
            continue;
        }
        if let Some(dl) = &lib.downloads {
            if let Some(art) = &dl.artifact {
                if let Some(rel) = maven_path(&lib.name) {
                    let p = root.join("libraries").join(rel);
                    if !classpath.contains(&p) {
                        classpath.push(p.clone());
                    }
                    tasks.push(DownloadTask {
                        url: art.url.clone(),
                        path: p,
                        sha1: art.sha1.clone(),
                        size: art.size,
                        verify_sha: true,
                    });
                }
            }
        }
        if let Some((classifier, art)) = select_native_classifier(lib) {
            if let Some(rel) = maven_path(&lib.name) {
                // Nombre real del jar de natives: el basename de su URL
                // (p.ej. lwjgl-3.3.1-natives-windows.jar). Nunca coincide
                // con el artefacto principal, así no se sobrescribe.
                let url_name = art
                    .url
                    .rsplit('/')
                    .next()
                    .map(|s| s.split('?').next().unwrap_or(s).to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        let stem = rel
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        format!("{stem}-{classifier}.jar")
                    });
                let p = root.join("libraries").join(rel.with_file_name(url_name));
                if !classpath.contains(&p) {
                    classpath.push(p.clone());
                }
                let excludes = lib
                    .extract
                    .as_ref()
                    .map(|e| e.exclude.clone())
                    .unwrap_or_default();
                native_jars.push((p.clone(), art.sha1.clone(), excludes));
                tasks.push(DownloadTask {
                    url: art.url.clone(),
                    path: p,
                    sha1: art.sha1.clone(),
                    size: art.size,
                    verify_sha: true,
                });
            }
        }
    }

    let total1 = tasks.len() as u64;
    download::download_all(&client, tasks, CONCURRENCY, |done, total| {
        emit_progress(
            &app,
            &format!("Verificando archivos {done}/{total}"),
            done,
            total,
        );
    })
    .await
    .context("descargando cliente/librerías")?;
    let _ = total1;

    // ---- Assets ----
    let assets_index_id = version
        .asset_index
        .as_ref()
        .map(|a| {
            if a.id.is_empty() {
                clean.clone()
            } else {
                a.id.clone()
            }
        })
        .or_else(|| version.assets.clone())
        .unwrap_or_else(|| "legacy".to_string());
    let assets_root = root.join("assets");
    let index_path = assets_root
        .join("indexes")
        .join(format!("{assets_index_id}.json"));

    let asset_index: Option<AssetIndex> = if let Some(ai) = &version.asset_index {
        if !ai.url.is_empty() {
            match download::fetch_json::<AssetIndex>(&client, &ai.url).await {
                Ok(idx) => {
                    if let Ok(txt) = serde_json::to_string(&idx) {
                        let _ = tokio::fs::create_dir_all(assets_root.join("indexes")).await;
                        let _ = tokio::fs::write(&index_path, txt).await;
                    }
                    Some(idx)
                }
                Err(_) => read_asset_index(&index_path).await,
            }
        } else {
            read_asset_index(&index_path).await
        }
    } else {
        read_asset_index(&index_path).await
    };

    if let Some(idx) = &asset_index {
        let mut atasks: Vec<DownloadTask> = Vec::with_capacity(idx.objects.len());
        for obj in idx.objects.values() {
            if obj.hash.len() < 2 {
                continue;
            }
            atasks.push(DownloadTask {
                url: format!("{}/{}/{}", RESOURCES_BASE, &obj.hash[0..2], obj.hash),
                path: assets_root
                    .join("objects")
                    .join(&obj.hash[0..2])
                    .join(&obj.hash),
                sha1: obj.hash.clone(),
                size: obj.size,
                verify_sha: false, // miles de archivos: basta el tamaño
            });
        }
        emit_status(&app, &format!("Verificando {} assets...", atasks.len()));
        download::download_all(&client, atasks, CONCURRENCY, |done, total| {
            if done % 25 == 0 || done == total {
                emit_progress(&app, &format!("Assets {done}/{total}"), done, total);
            }
        })
        .await
        .context("descargando assets")?;
    }

    // ---- Logging config (opcional) ----
    let mut logging_arg: Option<String> = None;
    if let Some(log_cfg) = version.logging.as_ref().and_then(|l| l.client.clone()) {
        if let (Some(arg), Some(file)) = (log_cfg.argument.clone(), log_cfg.file.clone()) {
            let dest = assets_root.join("log_configs").join(&file.id);
            let task = DownloadTask {
                url: file.url.clone(),
                path: dest.clone(),
                sha1: file.sha1.clone(),
                size: file.size,
                verify_sha: true,
            };
            if download::ensure_file(&client, &task).await.is_ok() {
                logging_arg = Some(arg.replace("${path}", &dest.to_string_lossy()));
                if let Some(t) = log_cfg.type_.as_deref() {
                    let _ = t;
                }
            }
        }
    }

    // ---- Natives ----
    emit_status(&app, "Preparando librerías nativas...");
    // Subdirectorios que referencian los JVM args en versiones nuevas
    // (java/ se rellena en la extracción; jna/, lwjgl/ y netty/ los
    // gestionan JNA/LWJGL/Netty en tiempo de ejecución).
    for sub in ["java", "jna", "lwjgl", "netty"] {
        let _ = tokio::fs::create_dir_all(natives_dir.join(sub)).await;
    }
    for (jar, marker, excludes) in &native_jars {
        // Marcador por jar (no uno global): cada librería se extrae solo
        // cuando su SHA cambia.
        let stem = jar
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let marker_path = natives_dir.join(format!(".kurai-v2-{stem}.ok"));
        let already = !marker.is_empty()
            && std::fs::read_to_string(&marker_path)
                .map(|s| s.trim() == *marker)
                .unwrap_or(false);
        if already {
            continue;
        }
        if let Err(e) = extract_natives(jar, &natives_dir, excludes) {
            eprintln!("[Natives] Error extrayendo {}: {e}", jar.display());
        } else if !marker.is_empty() {
            let _ = std::fs::write(&marker_path, marker);
        }
    }

    // ---- Argumentos ----
    let sep = if cfg!(windows) { ";" } else { ":" };
    let classpath_str = classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(sep);

    let uuid_dashed = dashed_uuid(&auth.uuid);
    let mut vars: HashMap<String, String> = HashMap::new();
    vars.insert(
        "natives_directory".into(),
        natives_dir.to_string_lossy().to_string(),
    );
    vars.insert("launcher_name".into(), "KuraiLauncher".into());
    vars.insert(
        "launcher_version".into(),
        env!("CARGO_PKG_VERSION").to_string(),
    );
    vars.insert("version_name".into(), clean.clone());
    vars.insert("version_type".into(), version_type.clone());
    vars.insert("game_directory".into(), root.to_string_lossy().to_string());
    vars.insert(
        "assets_root".into(),
        assets_root.to_string_lossy().to_string(),
    );
    vars.insert("assets_index_name".into(), assets_index_id.clone());
    vars.insert("auth_player_name".into(), auth.username.clone());
    vars.insert("auth_uuid".into(), uuid_dashed.clone());
    vars.insert("auth_access_token".into(), auth.access_token.clone());
    vars.insert("auth_xuid".into(), auth.xuid.clone());
    vars.insert(
        "auth_session".into(),
        format!(
            "token:{}:{}",
            auth.access_token,
            uuid_dashed.replace('-', "")
        ),
    );
    vars.insert("clientid".into(), String::new());
    vars.insert("classpath".into(), classpath_str.clone());
    vars.insert("classpath_separator".into(), sep.to_string());
    vars.insert(
        "user_type".into(),
        if auth.is_premium { "msa" } else { "legacy" }.into(),
    );
    vars.insert("quick_play_path".into(), String::new());
    vars.insert("quick_play_singleplayer".into(), String::new());
    vars.insert("quick_play_multiplayer".into(), String::new());
    vars.insert("quick_play_realms".into(), String::new());

    let mut jvm_args: Vec<String> = Vec::new();
    let mut game_args: Vec<String> = Vec::new();

    if let Some(args) = &version.arguments {
        for a in &args.jvm {
            jvm_args.extend(a.values().into_iter().map(|v| substitute(&v, &vars)));
        }
        for a in &args.game {
            game_args.extend(a.values().into_iter().map(|v| substitute(&v, &vars)));
        }
    } else if let Some(legacy) = &version.minecraft_arguments {
        jvm_args = vec![
            "-Djava.library.path=${natives_directory}".to_string(),
            "-Dminecraft.launcher.brand=${launcher_name}".to_string(),
            "-Dminecraft.launcher.version=${launcher_version}".to_string(),
            "-cp".to_string(),
            "${classpath}".to_string(),
        ]
        .into_iter()
        .map(|v| substitute(&v, &vars))
        .collect();
        game_args = split_args(legacy)
            .into_iter()
            .map(|v| substitute(&v, &vars))
            .collect();
    } else {
        // Sin arguments ni minecraftArguments: mínimos seguros.
        game_args = vec![
            "--username".into(),
            auth.username.clone(),
            "--version".into(),
            clean.clone(),
            "--gameDir".into(),
            root.to_string_lossy().to_string(),
            "--assetsDir".into(),
            assets_root.to_string_lossy().to_string(),
            "--assetIndex".into(),
            assets_index_id.clone(),
            "--uuid".into(),
            uuid_dashed.clone(),
            "--accessToken".into(),
            auth.access_token.clone(),
            "--userType".into(),
            if auth.is_premium { "msa" } else { "legacy" }.into(),
            "--versionType".into(),
            version_type.clone(),
        ];
    }

    if let Some(la) = logging_arg {
        // El argumento de logging va antes del main class.
        jvm_args.push(la);
    }

    // Memoria + args personalizados del usuario (después de -cp no: estos
    // van antes del main class pero el orden entre flags JVM no importa).
    let max_mb = parse_ram_to_mb(&settings.max_memory, 4096);
    let min_mb = parse_ram_to_mb(&settings.min_memory, 2048);
    let mut final_jvm: Vec<String> = vec![format!("-Xms{min_mb}m"), format!("-Xmx{max_mb}m")];
    final_jvm.extend(jvm_args);
    if !settings.jvm_args.trim().is_empty() {
        final_jvm.extend(split_args(settings.jvm_args.trim()));
    }

    // ---- Lanzar ----
    let java_exe = crate::java::java_executable();
    emit_status(&app, "Lanzando Minecraft...");
    discord.set(
        format!("Jugando a Minecraft {clean}"),
        format!("Jugador: {}", auth.username),
    );

    let log_file: Option<Arc<Mutex<std::fs::File>>> = if settings.save_logs {
        let dir = data::logs_dir();
        let _ = std::fs::create_dir_all(&dir);
        let now = chrono::Local::now();
        let name = now.format("%Y.%m.%d-%H%M%S.txt").to_string();
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(name))
            .ok()
            .map(|f| Arc::new(Mutex::new(f)))
    } else {
        None
    };

    let mut cmd = std::process::Command::new(&java_exe);
    cmd.args(&final_jvm)
        .arg(&main_class)
        .args(&game_args)
        .current_dir(&root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("no se pudo ejecutar Java en {}", java_exe.display()))?;

    let java_error_reported = Arc::new(AtomicBool::new(false));
    if let Some(out) = child.stdout.take() {
        spawn_output_thread(
            app.clone(),
            out,
            "info",
            log_file.clone(),
            java_error_reported.clone(),
        );
    }
    if let Some(err) = child.stderr.take() {
        spawn_output_thread(
            app.clone(),
            err,
            "error",
            log_file.clone(),
            java_error_reported.clone(),
        );
    }
    // El hijo queda desacoplado: si el launcher se cierra (comportamiento
    // "close"), el juego sigue corriendo como un proceso independiente.
    std::mem::drop(child);

    let behavior = settings.launcher_behavior.trim();
    match behavior {
        "hide" | "minimize" => {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.minimize();
            }
        }
        "close" => {
            // Pequeña pausa para que Discord alcance a publicar el estado.
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            app.exit(0);
        }
        _ => {}
    }
    Ok(())
}

async fn read_asset_index(path: &Path) -> Option<AssetIndex> {
    let txt = tokio::fs::read_to_string(path).await.ok()?;
    serde_json::from_str(&txt).ok()
}

fn spawn_output_thread(
    app: AppHandle,
    reader: impl Read + Send + 'static,
    level: &'static str,
    log_file: Option<Arc<Mutex<std::fs::File>>>,
    java_error_reported: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut lines = BufReader::new(reader).lines();
        while let Some(Ok(line)) = lines.next() {
            let text = format!("[{}] {}", level.to_uppercase(), line);
            if let Some(f) = &log_file {
                if let Ok(mut f) = f.lock() {
                    let _ = writeln!(f, "{text}");
                }
            }
            let _ = app.emit(
                "console-tick-log",
                serde_json::json!({ "level": level, "text": text }),
            );
            if !java_error_reported.load(Ordering::SeqCst)
                && (line.contains("UnsupportedClassVersionError")
                    || line.contains("class file version 69.0")
                    || line.contains("LinkageError")
                    || line.contains("has been compiled by a more recent version"))
            {
                java_error_reported.store(true, Ordering::SeqCst);
                let _ = app.emit(
                    "status-msg",
                    "Error: Versión de Java incompatible.".to_string(),
                );
                let _ = app.emit("java-missing-error", ());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ram_like_original() {
        assert_eq!(parse_ram_to_mb("4G", 4096), 4096);
        assert_eq!(parse_ram_to_mb("2G", 4096), 2048);
        assert_eq!(parse_ram_to_mb("4096M", 0), 4096);
        assert_eq!(parse_ram_to_mb("8192", 0), 8192);
        assert_eq!(parse_ram_to_mb("", 4096), 4096);
        assert_eq!(parse_ram_to_mb("basura", 2048), 2048);
    }

    #[test]
    fn splits_args_with_quotes() {
        assert_eq!(
            split_args("-XX:+UseG1GC -Dfoo=\"a b\""),
            vec!["-XX:+UseG1GC", "-Dfoo=a b"]
        );
        assert_eq!(split_args("  --width   800 "), vec!["--width", "800"]);
    }

    #[test]
    fn native_classifier_arch_filtering() {
        let lib: Library = serde_json::from_value(serde_json::json!({
            "name": "org.lwjgl:lwjgl:3.3.1:natives-windows"
        }))
        .unwrap();
        assert_eq!(
            native_entry_classifier(&lib).as_deref(),
            Some("natives-windows")
        );
        #[cfg(target_arch = "x86_64")]
        {
            assert!(classifier_score("natives-windows-arm64").is_none());
            assert!(classifier_score("natives-windows").is_some());
            assert!(classifier_score("natives-linux").is_none());
        }
    }

    #[test]
    fn maven_paths() {
        let p = maven_path("org.lwjgl:lwjgl:3.3.1").unwrap();
        assert!(p.ends_with("org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar"));
        let p2 = maven_path("com.example:lib:1.0:sources@zip").unwrap();
        assert!(p2.ends_with("lib-1.0-sources.zip"));
    }

    /// Integración real contra Mojang (red): manifiesto -> última release ->
    /// JSON de versión parseable con cliente, librerías y argumento natives.
    #[tokio::test]
    #[ignore = "requiere conexión a piston-meta.mojang.com"]
    async fn live_manifest_latest_release_parses() {
        let client = crate::download::http_client().unwrap();
        let manifest = fetch_manifest(&client).await.unwrap();
        let entry = manifest
            .versions
            .iter()
            .find(|v| v.type_ == "release")
            .expect("debe haber releases");
        let dir = std::env::temp_dir().join("kurai-test-launch");
        let detail = fetch_version_detail(&client, &dir, &entry.id, &entry.url)
            .await
            .unwrap();
        assert!(!detail.main_class.is_empty());
        assert!(!detail.libraries.is_empty());
        assert!(detail.downloads.and_then(|d| d.client).is_some());
        assert!(
            detail.arguments.is_some() || detail.minecraft_arguments.is_some(),
            "la versión debe traer argumentos de juego"
        );
        let natives = detail
            .libraries
            .iter()
            .filter(|l| {
                select_native_classifier(l).is_some()
                    || native_entry_classifier(l).is_some_and(|c| classifier_score(&c).is_some())
            })
            .count();
        assert!(natives > 0, "debe haber librerías con natives para este SO");
    }

    /// Descarga y extracción reales de un jar de natives de 1.21.4.
    #[tokio::test]
    #[ignore = "requiere red (descarga ~decenas de MB)"]
    async fn live_download_and_extract_natives() {
        let client = crate::download::http_client().unwrap();
        let manifest = fetch_manifest(&client).await.unwrap();
        for vid in ["1.21.4", "1.16.5"] {
            let entry = manifest
                .versions
                .iter()
                .find(|v| v.id == vid)
                .unwrap_or_else(|| panic!("{vid} en el manifiesto"));
            let dir = std::env::temp_dir().join("kurai-test-launch");
            let detail = fetch_version_detail(&client, &dir, vid, &entry.url)
                .await
                .unwrap();
            // Debe haber natives seleccionables en ambos formatos
            // (entradas separadas en 1.21.x, mapa classifiers en 1.16.x).
            let natives: Vec<_> = detail
                .libraries
                .iter()
                .filter(|l| {
                    select_native_classifier(l).is_some()
                        || native_entry_classifier(l)
                            .is_some_and(|c| classifier_score(&c).is_some())
                })
                .collect();
            assert!(!natives.is_empty(), "{vid} debe tener natives para este SO");
        }

        // Descarga real del primer jar de natives de 1.21.4 + extracción.
        let entry = manifest.versions.iter().find(|v| v.id == "1.21.4").unwrap();
        let dir = std::env::temp_dir().join("kurai-test-launch");
        let detail = fetch_version_detail(&client, &dir, "1.21.4", &entry.url)
            .await
            .unwrap();
        let lib = detail
            .libraries
            .iter()
            .find(|l| native_entry_classifier(l).is_some_and(|c| classifier_score(&c).is_some()))
            .expect("entrada natives en 1.21.4");
        let art = lib.downloads.as_ref().unwrap().artifact.clone().unwrap();
        let rel = maven_path(&lib.name).unwrap();
        let jar_path = dir.join("libraries").join(rel);
        crate::download::ensure_file(
            &client,
            &DownloadTask {
                url: art.url.clone(),
                path: jar_path.clone(),
                sha1: art.sha1.clone(),
                size: art.size,
                verify_sha: true,
            },
        )
        .await
        .unwrap();
        let out = dir.join("natives-test-out");
        extract_natives(&jar_path, &out, &[]).unwrap();
        let dlls = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .map(|x| x == "dll" || x == "so" || x == "dylib")
                    .unwrap_or(false)
            })
            .count();
        assert!(dlls > 0, "la extracción debe producir librerías nativas");
        // Compatibilidad 26.x: también en la subcarpeta java/
        // (-Djava.library.path=${natives_directory}/java).
        let java_dlls = std::fs::read_dir(out.join("java"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .map(|x| x == "dll" || x == "so" || x == "dylib")
                    .unwrap_or(false)
            })
            .count();
        assert!(java_dlls > 0, "debe haber DLLs en natives/java/ para 26.x");
    }
}
