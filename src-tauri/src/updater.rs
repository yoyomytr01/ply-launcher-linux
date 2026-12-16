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

pub async fn check(client: &reqwest::Client, channel: &str) -> Result<UpdateInfo, String> {
    // Sürüm bilgisi doğrudan GitHub Releases API'sinden alınır.
    let beta = channel.trim().eq_ignore_ascii_case("beta");
    let release = if beta {
        // Beta kanalı: son 30 sürüm arasından en yüksek sürüm numaralı, kurulabilir dosyası olanı seç.
        let api_url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases?per_page=30");
        let releases: Vec<GitHubRelease> =
            util::fetch_json(client, &api_url, "Güncelleme bilgisi").await?;
        releases
            .into_iter()
            .filter(|item| pick_asset(&item.assets).is_some() && !item.tag_name.trim().is_empty())
            .max_by_key(|item| numeric_version(&item.tag_name))
            .ok_or_else(|| "Yayınlanmış bir sürüm bulunamadı.".to_string())?
    } else {
        let api_url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
        util::fetch_json(client, &api_url, "Güncelleme bilgisi").await?
    };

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
fn update_temp_path() -> Result<PathBuf, String> {
    let dir = util::data_root().join("updates");
    util::ensure_dir(&dir)?;
    Ok(dir.join("PlyLauncher-Setup.exe"))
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

    let destination = update_temp_path()?;
    if destination.exists() {
        let _ = std::fs::remove_file(&destination);
    }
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

    // İndirilen dosyanın gerçekten bir Windows çalıştırılabilir dosyası olduğundan emin ol.
    let mut header = [0u8; 2];
    {
        use std::io::Read;
        let mut file = std::fs::File::open(&destination)
            .map_err(|e| format!("Güncelleme dosyası açılamadı: {e}"))?;
        file.read_exact(&mut header)
            .map_err(|_| "Güncelleme dosyası geçersiz.".to_string())?;
    }
    if &header != b"MZ" {
        let _ = std::fs::remove_file(&destination);
        return Err("Güncelleme dosyası geçerli bir kurulum dosyası değil.".to_string());
    }

    util::emit_progress(app, "update", 1, 1, "Güncelleme başlatılıyor...");

    // Ekstra betik kullanmadan sessiz kurulumu doğrudan başlat.
    // Bu, antivirüs yazılımlarının betik tabanlı başlatmalara verdiği yanlış alarmları azaltır.
    std::process::Command::new(&destination)
        .arg("/S")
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
    let script_body = "#!/bin/sh\nsleep 2\nmv -f \"$1\" \"$2\" || exit 1\nchmod 755 \"$2\"\nnohup \"$2\" >/dev/null 2>&1 &\nrm -f \"$0\"\n";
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
