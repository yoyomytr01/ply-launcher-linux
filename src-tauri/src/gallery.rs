use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use std::time::UNIX_EPOCH;

use crate::config::{self, LauncherConfig};

#[derive(Serialize)]
pub struct ScreenshotInfo {
    pub name: String,
    pub data_url: String,
    pub modified_secs: u64,
}

pub fn list_screenshots(config: &LauncherConfig) -> Result<Vec<ScreenshotInfo>, String> {
    let game_dir = config::game_dir(config)?;
    let dir = game_dir.join("screenshots");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<(String, std::path::PathBuf, u64, u64)> = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("Ekran görüntüleri okunamadı: {e}"))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".webp")) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.len() > 15 * 1024 * 1024 {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        files.push((name, path, modified, metadata.len()));
    }
    files.sort_by(|a, b| b.2.cmp(&a.2));
    files.truncate(48);

    let mut items = Vec::new();
    for (name, path, modified, _) in files {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let mime = if name.to_lowercase().ends_with(".jpg") || name.to_lowercase().ends_with(".jpeg") {
            "image/jpeg"
        } else if name.to_lowercase().ends_with(".webp") {
            "image/webp"
        } else {
            "image/png"
        };
        items.push(ScreenshotInfo {
            name,
            data_url: format!("data:{mime};base64,{}", STANDARD.encode(&bytes)),
            modified_secs: modified,
        });
    }
    Ok(items)
}
