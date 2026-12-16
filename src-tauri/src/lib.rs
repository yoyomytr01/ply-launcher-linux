mod accounts;
mod auth;
mod backup;
mod config;
mod discord;
mod gallery;
mod game;
mod java;
mod modpack;
mod modrinth;
mod news;
mod updater;
mod util;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State};

struct HttpState(reqwest::Client);
struct AuthState(Arc<AtomicBool>);
struct GameState(game::GameSlot);

#[tauri::command]
fn get_config() -> Result<config::LauncherConfig, String> {
    config::load_config()
}

#[tauri::command]
fn save_config(config: config::LauncherConfig) -> Result<(), String> {
    config::save_config_to_disk(&config)
}

#[tauri::command]
fn get_current_account() -> Result<Option<accounts::Account>, String> {
    accounts::load_current()
}

#[tauri::command]
fn offline_login(username: String) -> Result<accounts::Account, String> {
    let username = username.trim();
    if !accounts::is_valid_username(username) {
        return Err(
            "Kullanıcı adı 3-16 karakter olmalı ve yalnızca harf, rakam ve alt çizgi içermelidir."
                .to_string(),
        );
    }
    let account = accounts::offline_account(username);
    accounts::save_current(&account)?;
    Ok(account)
}

#[tauri::command]
async fn microsoft_login(
    app: AppHandle,
    auth_state: State<'_, AuthState>,
    http: State<'_, HttpState>,
) -> Result<accounts::Account, String> {
    let config = config::load_config()?;
    let client_id = config.microsoft_client_id.trim().to_string();
    if client_id.is_empty() {
        return Err(
            "Microsoft Client ID ayarlarda tanımlı değil. Ayarlar > Microsoft Client ID alanını doldur."
                .to_string(),
        );
    }

    let cancelled = auth_state.0.clone();
    cancelled.store(false, Ordering::SeqCst);
    let account = auth::device_code_login(&app, &http.0, &client_id, &cancelled).await?;
    accounts::save_current(&account)?;
    util::emit_log(&app, format!("[auth] {} olarak giriş yapıldı.", account.username));
    Ok(account)
}

#[tauri::command]
fn cancel_ms_login(auth_state: State<'_, AuthState>) -> Result<(), String> {
    auth_state.0.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
fn logout() -> Result<(), String> {
    accounts::clear()
}

#[tauri::command]
async fn refresh_account(
    app: AppHandle,
    http: State<'_, HttpState>,
) -> Result<accounts::Account, String> {
    let config = config::load_config()?;
    let mut account = accounts::load_current()?
        .ok_or_else(|| "Oturum açmış bir hesap yok.".to_string())?;
    auth::ensure_valid_account(&app, &http.0, &config, &mut account).await?;
    accounts::save_current(&account)?;
    Ok(account)
}

#[tauri::command]
async fn get_news(http: State<'_, HttpState>) -> Result<news::NewsFeed, String> {
    let config = config::load_config()?;
    Ok(news::fetch_news(&http.0, &config).await)
}

#[tauri::command]
async fn get_server_status(http: State<'_, HttpState>) -> Result<news::ServerStatus, String> {
    let config = config::load_config()?;
    news::fetch_server_status(&http.0, &config).await
}

#[tauri::command]
async fn get_modpack_info(
    app: AppHandle,
    http: State<'_, HttpState>,
) -> Result<modpack::ModpackInfo, String> {
    let config = config::load_config()?;
    modpack::info(&app, &http.0, &config).await
}

#[tauri::command]
async fn sync_modpack(
    app: AppHandle,
    http: State<'_, HttpState>,
) -> Result<modpack::SyncResult, String> {
    let config = config::load_config()?;
    let game_dir = config::game_dir(&config)?;
    modpack::sync(&app, &http.0, &config, &game_dir).await
}

#[tauri::command]
async fn launch_game(
    app: AppHandle,
    http: State<'_, HttpState>,
    game_state: State<'_, GameState>,
    server: Option<String>,
) -> Result<(), String> {
    let slot = game_state.0.clone();
    game::launch(&app, &http.0, &slot, server.as_deref()).await
}

#[tauri::command]
fn kill_game(app: AppHandle, game_state: State<'_, GameState>) -> Result<(), String> {
    let mut guard = game_state
        .0
        .lock()
        .map_err(|_| "Oyun durumu kilidi alınamadı.".to_string())?;
    if let Some(child) = guard.as_mut() {
        child
            .start_kill()
            .map_err(|e| format!("Oyun kapatılamadı: {e}"))?;
        util::emit_log(&app, "[launch] Oyun kapatma isteği gönderildi.");
    }
    Ok(())
}

fn system_opener() -> &'static str {
    if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

#[tauri::command]
fn open_game_folder() -> Result<(), String> {
    let config = config::load_config()?;
    let game_dir = config::game_dir(&config)?;
    std::process::Command::new(system_opener())
        .arg(&game_dir)
        .spawn()
        .map_err(|e| format!("Klasör açılamadı: {e}"))?;
    Ok(())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Yalnızca http/https adresleri açılabilir.".to_string());
    }
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(target_os = "windows"))]
    let mut command = std::process::Command::new(system_opener());

    command
        .arg(url)
        .spawn()
        .map_err(|e| format!("Adres açılamadı: {e}"))?;
    Ok(())
}

#[tauri::command]
fn get_launcher_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
async fn check_update(http: State<'_, HttpState>) -> Result<updater::UpdateInfo, String> {
    let config = config::load_config()?;
    updater::check(&http.0, &config.update_channel).await
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    http: State<'_, HttpState>,
    url: String,
) -> Result<(), String> {
    updater::install(&app, &http.0, &url).await
}

// ---------- Modrinth & mod yönetimi ----------

#[tauri::command]
async fn modrinth_search(
    http: State<'_, HttpState>,
    query: String,
    kind: String,
) -> Result<Vec<modrinth::SearchHit>, String> {
    modrinth::search(&http.0, &query, &kind).await
}

#[tauri::command]
async fn modrinth_install_mod(
    app: AppHandle,
    http: State<'_, HttpState>,
    project_id: String,
) -> Result<modrinth::InstalledMod, String> {
    let config = config::load_config()?;
    modrinth::install_mod(&http.0, &app, &config, &project_id).await
}

#[tauri::command]
async fn modrinth_install_modpack(
    http: State<'_, HttpState>,
    project_id: String,
) -> Result<modrinth::ModpackSelection, String> {
    let config = config::load_config()?;
    modrinth::install_modpack(&http.0, &config, &project_id).await
}

#[tauri::command]
fn list_installed_mods() -> Result<Vec<modrinth::InstalledMod>, String> {
    let config = config::load_config()?;
    modrinth::list_installed(&config)
}

#[tauri::command]
fn set_mod_enabled(file_name: String, enabled: bool) -> Result<(), String> {
    let config = config::load_config()?;
    modrinth::set_mod_enabled(&config, &file_name, enabled)
}

#[tauri::command]
fn delete_mod(file_name: String) -> Result<(), String> {
    let config = config::load_config()?;
    modrinth::delete_mod(&config, &file_name)
}

#[tauri::command]
async fn check_mod_updates(
    http: State<'_, HttpState>,
) -> Result<Vec<modrinth::ModUpdate>, String> {
    let config = config::load_config()?;
    modrinth::check_mod_updates(&http.0, &config).await
}

#[tauri::command]
async fn apply_mod_update(
    app: AppHandle,
    http: State<'_, HttpState>,
    url: String,
    file_name: String,
    sha1: Option<String>,
    old_file_name: Option<String>,
) -> Result<(), String> {
    let config = config::load_config()?;
    modrinth::apply_mod_update(&http.0, &app, &config, &url, &file_name, sha1, old_file_name).await
}

// ---------- Yedekleme ----------

#[tauri::command]
fn create_backup() -> Result<backup::BackupInfo, String> {
    let config = config::load_config()?;
    backup::create_backup(&config)
}

#[tauri::command]
fn list_backups() -> Result<Vec<backup::BackupInfo>, String> {
    backup::list_backups()
}

#[tauri::command]
fn restore_backup(file_name: String) -> Result<(), String> {
    let config = config::load_config()?;
    backup::restore_backup(&file_name, &config)
}

#[tauri::command]
fn delete_backup(file_name: String) -> Result<(), String> {
    backup::delete_backup(&file_name)
}

// ---------- Ekran görüntüleri ----------

#[tauri::command]
fn list_screenshots() -> Result<Vec<gallery::ScreenshotInfo>, String> {
    let config = config::load_config()?;
    gallery::list_screenshots(&config)
}

// ---------- Skin ----------

#[derive(serde::Serialize)]
struct SkinInfo {
    data_url: String,
    model: String,
    has_skin: bool,
}

fn skin_path() -> std::path::PathBuf {
    util::data_root().join("skin.png")
}

fn skin_info(config: &config::LauncherConfig) -> Result<SkinInfo, String> {
    let model = if config.skin_model.trim().eq_ignore_ascii_case("slim") {
        "slim".to_string()
    } else {
        "classic".to_string()
    };
    let path = skin_path();
    if path.is_file() {
        let bytes = std::fs::read(&path).map_err(|e| format!("Skin okunamadı: {e}"))?;
        Ok(SkinInfo {
            data_url: format!("data:image/png;base64,{}", STANDARD.encode(bytes)),
            model,
            has_skin: true,
        })
    } else {
        Ok(SkinInfo {
            data_url: String::new(),
            model,
            has_skin: false,
        })
    }
}

#[tauri::command]
fn get_skin() -> Result<SkinInfo, String> {
    let config = config::load_config()?;
    skin_info(&config)
}

#[tauri::command]
fn save_skin(data_base64: String, model: String) -> Result<SkinInfo, String> {
    let raw = data_base64
        .trim()
        .split_once(',')
        .map(|(_, data)| data)
        .unwrap_or(data_base64.trim());
    let bytes = STANDARD
        .decode(raw)
        .map_err(|e| format!("Skin dosyası çözümlenemedi: {e}"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Skin dosyası çok büyük (en fazla 4 MB).".to_string());
    }
    const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("Yalnızca PNG formatında skin yükleyebilirsin.".to_string());
    }
    util::ensure_dir(&util::data_root())?;
    std::fs::write(skin_path(), &bytes).map_err(|e| format!("Skin kaydedilemedi: {e}"))?;
    let mut config = config::load_config()?;
    config.skin_model = if model.trim().eq_ignore_ascii_case("slim") {
        "slim".to_string()
    } else {
        "classic".to_string()
    };
    config::save_config_to_disk(&config)?;
    skin_info(&config)
}

#[tauri::command]
fn clear_skin() -> Result<SkinInfo, String> {
    let path = skin_path();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("Skin silinemedi: {e}"))?;
    }
    let config = config::load_config()?;
    skin_info(&config)
}

// ---------- Discord Rich Presence ----------

#[tauri::command]
fn discord_set_activity(
    state: State<'_, discord::DiscordState>,
    details: String,
    state_text: String,
) -> Result<bool, String> {
    let config = config::load_config()?;
    if !config.discord_rpc {
        return Ok(false);
    }
    discord::set_activity(state.inner(), &config.discord_client_id, &details, &state_text)
}

#[tauri::command]
fn discord_clear(state: State<'_, discord::DiscordState>) -> Result<(), String> {
    discord::clear(state.inner())
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let client = reqwest::Client::builder()
        .user_agent(format!("PlyLauncher/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP istemcisi oluşturulamadı");

    tauri::Builder::default()
        .manage(HttpState(client))
        .manage(AuthState(Arc::new(AtomicBool::new(false))))
        .manage(GameState(Arc::new(Mutex::new(None))))
        .manage(discord::DiscordState(Mutex::new(None)))
        .setup(|app| {
            let show_item = MenuItem::with_id(app, "show", "Göster", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Çıkış", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or("Uygulama simgesi bulunamadı")?;
            TrayIconBuilder::new()
                .icon(icon)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    let id = event.id().as_ref();
                    if id == "show" {
                        show_main_window(app);
                    } else if id == "quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let minimize = config::load_config()
                    .map(|config| config.minimize_to_tray)
                    .unwrap_or(false);
                if minimize {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            get_current_account,
            offline_login,
            microsoft_login,
            cancel_ms_login,
            logout,
            refresh_account,
            get_news,
            get_server_status,
            get_modpack_info,
            sync_modpack,
            launch_game,
            kill_game,
            open_game_folder,
            open_url,
            get_launcher_version,
            check_update,
            install_update,
            modrinth_search,
            modrinth_install_mod,
            modrinth_install_modpack,
            list_installed_mods,
            set_mod_enabled,
            delete_mod,
            check_mod_updates,
            apply_mod_update,
            create_backup,
            list_backups,
            restore_backup,
            delete_backup,
            list_screenshots,
            get_skin,
            save_skin,
            clear_skin,
            discord_set_activity,
            discord_clear
        ])
        .run(tauri::generate_context!())
        .expect("Ply Launcher başlatılamadı");
}
