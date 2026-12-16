use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::util;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerEntry {
    pub name: String,
    pub address: String,
}

impl Default for ServerEntry {
    fn default() -> Self {
        Self {
            name: String::new(),
            address: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub launcher_name: String,
    pub server_address: String,
    pub minecraft_version: String,
    pub loader: String,
    pub loader_version: String,
    pub modpack_url: String,
    pub news_url: String,
    pub microsoft_client_id: String,
    pub server_status_url: String,
    pub ram_mb: u32,
    pub java_path: String,
    pub game_dir: String,
    pub language: String,
    pub theme: String,
    pub update_channel: String,
    pub discord_rpc: bool,
    pub discord_client_id: String,
    pub minimize_to_tray: bool,
    pub skin_model: String,
    pub servers: Vec<ServerEntry>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            launcher_name: "Ply Launcher".to_string(),
            server_address: "acted-tumor.tun.ply.gg".to_string(),
            minecraft_version: "1.21.1".to_string(),
            loader: "neoforge".to_string(),
            loader_version: "21.1.243".to_string(),
            modpack_url: "bundled:create-fly-high".to_string(),
            news_url: String::new(),
            microsoft_client_id: String::new(),
            server_status_url: "https://api.mcsrvstat.us/3/".to_string(),
            ram_mb: 6144,
            java_path: String::new(),
            game_dir: String::new(),
            language: "tr".to_string(),
            theme: "purple".to_string(),
            update_channel: "stable".to_string(),
            discord_rpc: true,
            discord_client_id: String::new(),
            minimize_to_tray: false,
            skin_model: "classic".to_string(),
            servers: Vec::new(),
        }
    }
}

pub fn config_path() -> PathBuf {
    util::data_root().join("config.json")
}

pub fn load_config() -> Result<LauncherConfig, String> {
    let path = config_path();
    if !path.exists() {
        return Ok(LauncherConfig::default());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("Ayarlar okunamadı ({}): {e}", path.display()))?;
    let raw = raw.trim_start_matches('\u{feff}');
    match serde_json::from_str::<LauncherConfig>(raw) {
        Ok(config) => Ok(config),
        Err(error) => {
            let backup = path.with_extension("json.bak");
            let backed_up = std::fs::copy(&path, &backup).is_ok();
            if backed_up {
                Err(format!(
                    "Ayarlar dosyası bozuk ({error}). Bozuk dosya yedeklendi: {}",
                    backup.display()
                ))
            } else {
                Err(format!("Ayarlar dosyası bozuk ({error}) ve yedeklenemedi."))
            }
        }
    }
}

pub fn save_config_to_disk(config: &LauncherConfig) -> Result<(), String> {
    util::ensure_dir(&util::data_root())?;
    let path = config_path();
    let tmp = path.with_extension("json.tmp");
    let raw = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Ayarlar serileştirilemedi: {e}"))?;
    std::fs::write(&tmp, raw).map_err(|e| format!("Ayarlar yazılamadı: {e}"))?;
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("Ayarlar güncellenemedi: {e}"))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Ayarlar kaydedilemedi: {e}")
    })
}

pub fn game_dir(config: &LauncherConfig) -> Result<PathBuf, String> {
    let dir = if config.game_dir.trim().is_empty() {
        util::data_root().join("game")
    } else {
        PathBuf::from(config.game_dir.trim())
    };
    util::ensure_dir(&dir)?;
    Ok(dir)
}
