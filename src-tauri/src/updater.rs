use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::AppHandle;

use crate::util;

#[cfg(target_os = "linux")]
const GITHUB_REPO: &str = "yoyomytr01/ply-launcher-linux";
#[cfg(not(target_os = "linux"))]
const GITHUB_REPO: &str = "yoyomytr01/ply-launcher";

#[derive(Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

fn pick_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    assets.iter().find(|asset| {
        let name = asset.name.to_ascii_lowercase();
        if name.is_empty() || asset.browser_download_url.is_empty() {
            return false;
        }
        #[cfg(target_os = "windows")]
        {
            name.ends_with("setup.exe")
        }
        #[cfg(target_os = "linux")]
        {
            name.ends_with(".appimage")
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            false
        }
    })
}

#[derive(Serialize)]
pub struct UpdateInfo {
    pub available: bool,
    pub version: String,
    pub notes: String,
    pub url: String,
}

fn numeric_version(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            part.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        })
        .collect()
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    let remote_version = numeric_version(remote);
    let current_version = numeric_version(current);
    let len = remote_version.len().max(current_version.len());
    for index in 0..len {
        let remote_part = remote_version.get(index).copied().unwrap_or(0);
        let current_part = current_version.get(index).copied().unwrap_or(0);
        if remote_part > current_part {
            return true;
        }
        if remote_part < current_part {
            return false;
        }
    }
    false
}

pub async fn check(client: &reqwest::Client) -> Result<UpdateInfo, String> {
    // Sürüm bilgisi doğrudan GitHub Releases API'sinden alınır.
    let api_url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let release: GitHubRelease =
        util::fetch_json(client, &api_url, "Güncelleme bilgisi").await?;

    let version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let asset = pick_asset(&release.assets);
    let available = !version.is_empty()
        && is_newer(&version, env!("CARGO_PKG_VERSION"))
        && asset.is_some();

    Ok(UpdateInfo {
        available,
        version,
        notes: release.body,
        url: asset
            .map(|item| item.browser_download_url.clone())
            .unwrap_or_default(),
    })
}

#[cfg(target_os = "windows")]
fn update_temp_path() -> PathBuf {
    std::env::temp_dir().join(format!("ply-launcher-update-{}.exe", uuid::Uuid::new_v4()))
}

#[cfg(target_os = "windows")]
pub async fn install(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Geçersiz güncelleme adresi.".to_string());
    }

    let destination = update_temp_path();
    util::emit_progress(
        app,
        "update",
        0,
        0,
        "Güncelleme indiriliyor...",
    );
    util::download(
        client,
        url,
        &destination,
        app,
        "update",
        "Güncelleme indiriliyor...",
    )
    .await?;

    util::emit_progress(app, "update", 1, 1, "Güncelleme başlatılıyor...");

    // Kurulumun çalışan uygulama dosyasını kilitlememesi için kısa bir gecikmeyle
    // ayrı bir toplu iş dosyasından çalıştır.
    let script = std::env::temp_dir().join(format!(
        "ply-launcher-update-{}.bat",
        uuid::Uuid::new_v4()
    ));
    let script_body = format!(
        "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nstart \"\" \"{}\" /S\r\ndel \"%~f0\"\r\n",
        destination.display()
    );
    std::fs::write(&script, script_body)
        .map_err(|e| format!("Güncelleme betiği yazılamadı: {e}"))?;

    std::process::Command::new("cmd")
        .args(["/C", &script.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Güncelleme başlatılamadı: {e}"))?;

    app.exit(0);
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn install(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Geçersiz güncelleme adresi.".to_string());
    }

    // Paket yöneticisiyle kurulan sürümlerde dosya değiştirmek güvenli değildir.
    // Yalnızca AppImage olarak çalışıyorsak kendini güncelleyebiliriz.
    let target = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let is_appimage = exe
                .extension()
                .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("AppImage"))
                .unwrap_or(false);
            if is_appimage {
                Some(exe)
            } else {
                None
            }
        });

    let Some(target) = target else {
        return Err(
            "Linux'ta otomatik güncelleme yalnızca AppImage sürümünde kullanılabilir. \
             Arch Linux'ta paketi `sudo pacman -Syu` veya AUR üzerinden güncelleyin."
                .to_string(),
        );
    };

    let destination = std::env::temp_dir().join(format!(
        "ply-launcher-update-{}.AppImage",
        uuid::Uuid::new_v4()
    ));
    util::emit_progress(app, "update", 0, 0, "Güncelleme indiriliyor...");
    util::download(
        client,
        url,
        &destination,
        app,
        "update",
        "Güncelleme indiriliyor...",
    )
    .await?;

    let mut permissions = std::fs::metadata(&destination)
        .map_err(|e| format!("Güncelleme dosyası okunamadı: {e}"))?
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&destination, permissions)
        .map_err(|e| format!("Güncelleme dosyası çalıştırılabilir yapılamadı: {e}"))?;

    util::emit_progress(app, "update", 1, 1, "Güncelleme başlatılıyor...");

    let script = std::env::temp_dir().join(format!(
        "ply-launcher-update-{}.sh",
        uuid::Uuid::new_v4()
    ));
    let script_body = "#!/bin/sh\nsleep 2\ninstall -m 755 \"$1\" \"$2\" || exit 1\nnohup \"$2\" >/dev/null 2>&1 &\nrm -f \"$1\" \"$0\"\n";
    std::fs::write(&script, script_body)
        .map_err(|e| format!("Güncelleme betiği yazılamadı: {e}"))?;
    let mut script_permissions = std::fs::metadata(&script)
        .map_err(|e| format!("Güncelleme betiği okunamadı: {e}"))?
        .permissions();
    script_permissions.set_mode(0o755);
    std::fs::set_permissions(&script, script_permissions)
        .map_err(|e| format!("Güncelleme betiği çalıştırılabilir yapılamadı: {e}"))?;

    std::process::Command::new("/bin/sh")
        .arg(&script)
        .arg(&destination)
        .arg(&target)
        .spawn()
        .map_err(|e| format!("Güncelleme başlatılamadı: {e}"))?;

    app.exit(0);
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub async fn install(
    _app: &AppHandle,
    _client: &reqwest::Client,
    _url: &str,
) -> Result<(), String> {
    Err("Bu platformda otomatik güncelleme desteklenmiyor.".to_string())
}
