//! Kurai Launcher — punto de entrada Rust/Tauri.
//! Sustituye al proceso principal de Electron: comandos IPC = comandos
//! Tauri, ventanas = ventanas del sistema, sin Node ni Chromium embebido.

// Subsistema grafico en release: sin ventana de consola/terminal al abrir
// (en desarrollo se mantiene la consola para ver los logs de cargo).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auth;
mod data;
mod discord;
mod download;
mod java;
mod launcher;
mod mojang;
mod skins;
mod updates;

use data::{Account, LauncherData, PremiumAccount};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

type CmdResult<T> = Result<T, String>;

fn emit_data(app: &AppHandle, data: &LauncherData) {
    let _ = app.emit("data-updated", data.clone());
}

// ---------- Comandos ----------

#[tauri::command]
fn get_system_ram() -> u64 {
    let sys = sysinfo::System::new_all();
    let gb = sys.total_memory() / (1024 * 1024 * 1024);
    gb.max(1)
}

#[tauri::command]
async fn get_mojang_versions() -> CmdResult<Vec<mojang::ManifestEntry>> {
    match download::http_client() {
        Ok(client) => match launcher::fetch_manifest(&client).await {
            Ok(m) => Ok(m.versions),
            Err(_) => Ok(Vec::new()),
        },
        Err(_) => Ok(Vec::new()),
    }
}

#[tauri::command]
fn get_profiles() -> LauncherData {
    LauncherData::load()
}

#[tauri::command]
fn get_launcher_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command]
fn check_java_status() -> bool {
    java::has_java()
}

#[tauri::command]
fn open_external_console(app: AppHandle) -> CmdResult<()> {
    if let Some(win) = app.get_webview_window("console") {
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, "console", WebviewUrl::App("console.html".into()))
        .title("Consola de Depuración - Kurai Launcher")
        .inner_size(750.0, 480.0)
        .min_inner_size(500.0, 300.0)
        .background_color(tauri::window::Color(10, 10, 15, 255))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn open_url(url: String) -> CmdResult<()> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("URL no permitida".to_string());
    }
    open::that(url).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_profile(app: AppHandle, profile: data::Profile) -> CmdResult<()> {
    let data = LauncherData::load().save_profile(&profile);
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn delete_profile(app: AppHandle, id: String) -> CmdResult<()> {
    let data = LauncherData::mutate(|d| {
        d.list.retain(|p| p.id != id);
        if d.selected_profile == id {
            d.selected_profile.clear();
        }
    })
    .map_err(|e| e.to_string())?;
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn select_profile(app: AppHandle, id: String) -> CmdResult<()> {
    let data = LauncherData::mutate(|d| d.selected_profile = id).map_err(|e| e.to_string())?;
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Value) -> CmdResult<()> {
    let data = LauncherData::load().merge_settings(&settings);
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn save_account(app: AppHandle, username: String) -> CmdResult<()> {
    let name = username.trim().to_string();
    if name.is_empty() || name.contains("[object Object]") {
        return Ok(());
    }
    let data = LauncherData::mutate(|d| {
        if !d.accounts.iter().any(|a| a.username() == name) {
            d.accounts.push(Account::Offline(name.clone()));
        }
        d.selected_account = name;
    })
    .map_err(|e| e.to_string())?;
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn select_account(app: AppHandle, username: String) -> CmdResult<()> {
    let data =
        LauncherData::mutate(|d| d.selected_account = username).map_err(|e| e.to_string())?;
    emit_data(&app, &data);
    Ok(())
}

#[tauri::command]
fn delete_account(app: AppHandle, username: String) -> CmdResult<()> {
    let data = LauncherData::mutate(|d| {
        d.accounts.retain(|a| a.username() != username);
        if d.selected_account == username {
            d.selected_account.clear();
        }
    })
    .map_err(|e| e.to_string())?;
    emit_data(&app, &data);
    Ok(())
}

#[derive(Serialize)]
struct LoginResult {
    success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[tauri::command]
async fn login_microsoft(app: AppHandle) -> CmdResult<LoginResult> {
    let client = match download::http_client() {
        Ok(c) => c,
        Err(e) => {
            return Ok(LoginResult {
                success: false,
                username: None,
                error: Some(e.to_string()),
            })
        }
    };
    let app2 = app.clone();
    let on_code = move |uri: &str, code: &str| {
        let _ = open::that(uri);
        let _ = app2.emit(
            "status-msg",
            format!(" introduce este código en Microsoft: {code}"),
        );
    };
    match auth::login_microsoft(&client, &on_code).await {
        Ok(login) => {
            let username = login.username.clone();
            let account = Account::Premium(PremiumAccount::new(
                login.username,
                login.uuid,
                login.access_token,
                login.refresh_token,
                login.expires_at,
            ));
            let _ = LauncherData::mutate(|d| {
                match d
                    .accounts
                    .iter_mut()
                    .find(|a| a.username() == account.username())
                {
                    Some(existing) => *existing = account.clone(),
                    None => d.accounts.push(account.clone()),
                }
                d.selected_account = account.username().to_string();
            });
            let data = LauncherData::load();
            emit_data(&app, &data);
            Ok(LoginResult {
                success: true,
                username: Some(username),
                error: None,
            })
        }
        Err(e) => Ok(LoginResult {
            success: false,
            username: None,
            error: Some(e.to_string()),
        }),
    }
}

#[tauri::command]
async fn check_for_updates_manual() -> CmdResult<updates::UpdateInfo> {
    let data = LauncherData::load();
    let channel = if data.settings.update_channel.is_empty() {
        if env!("CARGO_PKG_VERSION").to_lowercase().contains("beta") {
            "beta"
        } else {
            "stable"
        }
    } else {
        data.settings.update_channel.as_str()
    };
    match download::http_client() {
        Ok(client) => {
            Ok(updates::check_for_updates(&client, env!("CARGO_PKG_VERSION"), channel).await)
        }
        Err(_) => Ok(updates::UpdateInfo {
            has_update: false,
            current: env!("CARGO_PKG_VERSION").to_string(),
            latest: Some(env!("CARGO_PKG_VERSION").to_string()),
            url: None,
            message: None,
            error: Some("Error al conectar con el servidor de actualizaciones.".to_string()),
        }),
    }
}

#[tauri::command]
async fn launch_game(
    app: AppHandle,
    discord: State<'_, discord::DiscordHandle>,
    skin_base64: Option<String>,
) -> CmdResult<()> {
    let data = LauncherData::load();
    let username = data.active_username();
    let account = data.find_account(&username).cloned();

    let auth_info = match &account {
        Some(Account::Premium(p)) if p.is_premium => {
            let client = download::http_client().map_err(|e| e.to_string())?;
            let resolved = auth::resolve_premium(
                &client,
                &p.username,
                &p.effective_uuid().unwrap_or_default(),
                p.effective_access_token(),
                p.refresh_token.clone(),
                p.expires_at,
            )
            .await
            .map_err(|e| e.to_string())?;
            match resolved {
                Some(info) => {
                    // Persistir token renovado / refresh rotado si cambió.
                    if info.rotated_refresh_token.is_some() || info.expires_at.is_some() {
                        let tok = info.access_token.clone();
                        let rt = info.rotated_refresh_token.clone();
                        let exp = info.expires_at;
                        let uuid = info.uuid.clone();
                        let _ = LauncherData::mutate(|d| {
                            if let Some(acc) =
                                d.accounts.iter_mut().find(|a| a.username() == username)
                            {
                                if let Some(prem) = acc.premium_mut() {
                                    prem.access_token = Some(tok);
                                    if rt.is_some() {
                                        prem.refresh_token = rt;
                                    }
                                    prem.expires_at = exp;
                                    if !uuid.is_empty() {
                                        prem.uuid = Some(uuid);
                                    }
                                    prem.legacy_mclc_auth = None;
                                }
                            }
                        });
                    }
                    info
                }
                None => {
                    let msg = "Tu sesión premium caducó. Vuelve a iniciar sesión con Microsoft.";
                    let _ = app.emit("status-msg", msg.to_string());
                    return Err(msg.to_string());
                }
            }
        }
        _ => auth::AuthInfo {
            username: username.clone(),
            uuid: auth::offline_uuid(&username),
            access_token: "0".to_string(),
            xuid: String::new(),
            is_premium: false,
            rotated_refresh_token: None,
            expires_at: None,
        },
    };

    discord.set(
        "Preparando Minecraft",
        format!("Cuenta: {}", auth_info.username),
    );

    match launcher::launch_game(app.clone(), discord.inner().clone(), auth_info, skin_base64).await
    {
        Ok(()) => Ok(()),
        Err(e) => {
            let msg = e.to_string();
            let _ = app.emit("status-msg", format!("Error al lanzar: {msg}"));
            discord.set("En el menú principal", "");
            Err(msg)
        }
    }
}

// ---------- Arranque ----------

fn main() {
    let discord_handle = discord::start();

    tauri::Builder::default()
        .manage(discord_handle)
        .setup(|app| {
            let _ = data::ensure_dirs();
            let handle = app.handle().clone();

            // Avisar de Java ausente al abrir (como en Electron).
            let h1 = handle.clone();
            tauri::async_runtime::spawn(async move {
                if !java::has_java() {
                    let _ = h1.emit("java-missing-error", ());
                }
            });

            // Comprobar actualizaciones en segundo plano al iniciar.
            tauri::async_runtime::spawn(async move {
                let data = LauncherData::load();
                let channel = if data.settings.update_channel.is_empty() {
                    "stable"
                } else {
                    data.settings.update_channel.as_str()
                };
                if let Ok(client) = download::http_client() {
                    let info = updates::check_for_updates(&client, env!("CARGO_PKG_VERSION"), channel).await;
                    if info.has_update {
                        let _ = handle.emit(
                            "update-available",
                            serde_json::json!({
                                "current": info.current,
                                "latest": info.latest.unwrap_or_default(),
                                "url": info.url.unwrap_or_else(|| "https://github.com/SuzuKurai/KuraiLauncher/releases".to_string()),
                            }),
                        );
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_system_ram,
            get_mojang_versions,
            get_profiles,
            get_launcher_version,
            check_java_status,
            open_external_console,
            open_url,
            save_profile,
            delete_profile,
            select_profile,
            save_settings,
            save_account,
            select_account,
            delete_account,
            login_microsoft,
            check_for_updates_manual,
            launch_game
        ])
        .run(tauri::generate_context!())
        .expect("error al ejecutar la aplicación");
}
