use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{self, LauncherConfig};
use crate::util;

#[derive(Serialize)]
pub struct BackupInfo {
    pub file_name: String,
    pub size: u64,
    pub created_secs: u64,
}

fn backups_dir() -> Result<PathBuf, String> {
    let dir = util::data_root().join("backups");
    util::ensure_dir(&dir)?;
    Ok(dir)
}

fn valid_backup_name(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".zip")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn add_dir<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    options: zip::write::SimpleFileOptions,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Klasör okunamadı ({}): {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Klasör okunamadı: {e}"))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let zip_name = format!("{prefix}/{name}");
        if path.is_dir() {
            add_dir(zip, &path, &zip_name, options)?;
        } else if path.is_file() {
            zip.start_file(zip_name, options)
                .map_err(|e| format!("Yedek dosyası eklenemedi: {e}"))?;
            let mut file = File::open(&path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let read = file.read(&mut buffer).map_err(|e| format!("Dosya okunamadı: {e}"))?;
                if read == 0 {
                    break;
                }
                zip.write_all(&buffer[..read])
                    .map_err(|e| format!("Yedek yazılamadı: {e}"))?;
            }
        }
    }
    Ok(())
}

fn add_file<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    path: &Path,
    zip_name: &str,
    options: zip::write::SimpleFileOptions,
) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    zip.start_file(zip_name, options)
        .map_err(|e| format!("Yedek dosyası eklenemedi: {e}"))?;
    let mut file = File::open(path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| format!("Dosya okunamadı: {e}"))?;
        if read == 0 {
            break;
        }
        zip.write_all(&buffer[..read])
            .map_err(|e| format!("Yedek yazılamadı: {e}"))?;
    }
    Ok(())
}

pub fn create_backup(config: &LauncherConfig) -> Result<BackupInfo, String> {
    let dir = backups_dir()?;
    let secs = now_secs();
    let mut file_name = format!("backup-{secs}.zip");
    let mut counter = 1;
    while dir.join(&file_name).exists() {
        file_name = format!("backup-{secs}-{counter}.zip");
        counter += 1;
    }
    let dest = dir.join(&file_name);
    let file = File::create(&dest).map_err(|e| format!("Yedek dosyası oluşturulamadı: {e}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let game_dir = config::game_dir(config)?;
    let saves = game_dir.join("saves");
    if saves.is_dir() {
        add_dir(&mut zip, &saves, "saves", options)?;
    }
    add_file(&mut zip, &game_dir.join("options.txt"), "options.txt", options)?;
    add_file(&mut zip, &config::config_path(), "config.json", options)?;
    zip.finish().map_err(|e| format!("Yedek tamamlanamadı: {e}"))?;

    let size = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    Ok(BackupInfo {
        file_name,
        size,
        created_secs: secs,
    })
}

pub fn list_backups() -> Result<Vec<BackupInfo>, String> {
    let dir = backups_dir()?;
    let mut items = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("Yedek klasörü okunamadı: {e}"))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !valid_backup_name(&file_name) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.is_file() {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        items.push(BackupInfo {
            file_name,
            size: metadata.len(),
            created_secs: modified,
        });
    }
    items.sort_by(|a, b| b.created_secs.cmp(&a.created_secs));
    Ok(items)
}

pub fn restore_backup(file_name: &str, config: &LauncherConfig) -> Result<(), String> {
    if !valid_backup_name(file_name) {
        return Err("Geçersiz yedek adı.".to_string());
    }
    let dir = backups_dir()?;
    let path = dir.join(file_name);
    if !path.is_file() {
        return Err("Yedek dosyası bulunamadı.".to_string());
    }
    let file = File::open(&path).map_err(|e| format!("Yedek açılamadı: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Yedek okunamadı: {e}"))?;
    let game_dir = config::game_dir(config)?;
    let saves_dir = game_dir.join("saves");
    if saves_dir.exists() {
        fs::remove_dir_all(&saves_dir).map_err(|e| format!("Eski dünyalar silinemedi: {e}"))?;
    }

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("Yedek girdisi okunamadı: {e}"))?;
        let name = entry.name().replace('\\', "/");
        if name.is_empty() || name.starts_with('/') || name.split('/').any(|part| part == "..") {
            continue;
        }
        if name.starts_with("saves/") {
            let dest = game_dir.join(&name);
            if entry.is_dir() {
                util::ensure_dir(&dest)?;
            } else {
                if let Some(parent) = dest.parent() {
                    util::ensure_dir(parent)?;
                }
                let mut out = File::create(&dest).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
                std::io::copy(&mut entry, &mut out).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
            }
        } else if name == "options.txt" {
            let dest = game_dir.join("options.txt");
            let mut out = File::create(&dest).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
        } else if name == "config.json" {
            let dest = config::config_path();
            if let Some(parent) = dest.parent() {
                util::ensure_dir(parent)?;
            }
            let mut out = File::create(&dest).map_err(|e| format!("Ayar dosyası yazılamadı: {e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("Ayar dosyası yazılamadı: {e}"))?;
        }
    }
    Ok(())
}

pub fn delete_backup(file_name: &str) -> Result<(), String> {
    if !valid_backup_name(file_name) {
        return Err("Geçersiz yedek adı.".to_string());
    }
    let path = backups_dir()?.join(file_name);
    if !path.is_file() {
        return Err("Yedek dosyası bulunamadı.".to_string());
    }
    fs::remove_file(&path).map_err(|e| format!("Yedek silinemedi: {e}"))
}
