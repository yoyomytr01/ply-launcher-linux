mod accounts;
mod auth;
mod config;
mod game;
mod java;
mod modpack;
mod news;
mod updater;
mod util;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, State};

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
) -> Result<(), String> {
    let slot = game_state.0.clone();
    game::launch(&app, &http.0, &slot).await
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
    updater::check(&http.0).await
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    http: State<'_, HttpState>,
    url: String,
) -> Result<(), String> {
    updater::install(&app, &http.0, &url).await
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
            install_update
        ])
        .run(tauri::generate_context!())
        .expect("Ply Launcher başlatılamadı");
}
