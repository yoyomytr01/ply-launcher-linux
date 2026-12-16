use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Serialize)]
pub struct Progress {
    pub task: String,
    pub current: u64,
    pub total: u64,
    pub message: String,
}

pub fn emit_progress(app: &AppHandle, task: &str, current: u64, total: u64, message: impl Into<String>) {
    let _ = app.emit(
        "progress",
        Progress {
            task: task.to_string(),
            current,
            total,
            message: message.into(),
        },
    );
}

pub fn emit_log(app: &AppHandle, line: impl Into<String>) {
    let _ = app.emit("log", line.into());
}

pub fn data_root() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PlyLauncher")
}

pub fn runtime_dir() -> PathBuf {
    data_root().join("runtime")
}

pub fn ensure_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", path.display()))
}

pub async fn fetch_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    context: &str,
) -> Result<T, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("{context}: istek başarısız ({e})"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{context}: HTTP {status}"));
    }
    response
        .json::<T>()
        .await
        .map_err(|e| format!("{context}: yanıt çözümlenemedi ({e})"))
}

async fn write_stream(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    app: Option<&AppHandle>,
    task: &str,
    label: &str,
) -> Result<u64, String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", parent.display()))?;
    }

    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|e| format!("İndirme hatası ({label}): {e}"))?;

    let status = response.status();
    if !status.is_success() {
        return Err(format!("İndirme başarısız ({label}): HTTP {status}"));
    }

    let total = response.content_length().unwrap_or(0);
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".to_string());
    let tmp = dest.with_file_name(format!(".{file_name}.part"));

    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| format!("Dosya oluşturulamadı ({}): {e}", tmp.display()))?;
    let mut current: u64 = 0;
    let stream_result: Result<(), String> = async {
        let mut stream = response.bytes_stream();
        let mut last_emit = Instant::now();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("İndirme kesildi ({label}): {e}"))?;
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("Dosya yazılamadı ({}): {e}", tmp.display()))?;
            current += chunk.len() as u64;

            if let Some(app) = app {
                if last_emit.elapsed() > Duration::from_millis(120) {
                    emit_progress(app, task, current, total, label);
                    last_emit = Instant::now();
                }
            }
        }

        file.flush()
            .await
            .map_err(|e| format!("Dosya kapatılamadı ({}): {e}", tmp.display()))?;
        Ok(())
    }
    .await;
    if let Err(error) = stream_result {
        drop(file);
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(error);
    }
    drop(file);

    if dest.exists() {
        let _ = tokio::fs::remove_file(dest).await;
    }
    if let Err(error) = tokio::fs::rename(&tmp, dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(format!("Dosya taşınamadı ({}): {error}", dest.display()));
    }

    if let Some(app) = app {
        emit_progress(app, task, current, if total == 0 { current } else { total }, label);
    }

    Ok(current)
}

pub async fn download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    app: &AppHandle,
    task: &str,
    label: &str,
) -> Result<(), String> {
    write_stream(client, url, dest, Some(app), task, label).await?;
    Ok(())
}

pub async fn download_quiet(client: &reqwest::Client, url: &str, dest: &Path) -> Result<(), String> {
    write_stream(client, url, dest, None, "", "").await?;
    Ok(())
}

pub enum ConditionalDownload {
    NotModified,
    Downloaded {
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

pub async fn download_quiet_conditional(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<ConditionalDownload, String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", parent.display()))?;
    }

    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity");
    if let Some(etag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    if let Some(last_modified) = last_modified {
        request = request.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
    }

    let response = request
        .send()
        .await
        .map_err(|e| format!("İndirme hatası: {e}"))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(ConditionalDownload::NotModified);
    }
    if !status.is_success() {
        return Err(format!("İndirme başarısız: HTTP {status}"));
    }

    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let last_modified = response
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);

    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".to_string());
    let tmp = dest.with_file_name(format!(".{file_name}.part"));
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| format!("Dosya oluşturulamadı ({}): {e}", tmp.display()))?;

    let stream_result: Result<(), String> = async {
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("İndirme kesildi: {e}"))?;
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("Dosya yazılamadı ({}): {e}", tmp.display()))?;
        }
        file.flush()
            .await
            .map_err(|e| format!("Dosya kapatılamadı ({}): {e}", tmp.display()))?;
        Ok(())
    }
    .await;
    if let Err(error) = stream_result {
        drop(file);
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(error);
    }
    drop(file);

    if dest.exists() {
        let _ = tokio::fs::remove_file(dest).await;
    }
    if let Err(error) = tokio::fs::rename(&tmp, dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(format!("Dosya taşınamadı ({}): {error}", dest.display()));
    }

    Ok(ConditionalDownload::Downloaded {
        etag,
        last_modified,
    })
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub async fn sha1_file(path: &Path) -> Result<String, String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("Dosya okunamadı ({}): {e}", path.display()))?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|e| format!("Dosya okunamadı ({}): {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(sha1_hex(&hasher.finalize()))
}

pub async fn extract_zip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let zip_path = zip_path.to_path_buf();
    let dest = dest.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(&dest)
            .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", dest.display()))?;
        let file = std::fs::File::open(&zip_path)
            .map_err(|e| format!("Arşiv açılamadı ({}): {e}", zip_path.display()))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("Arşiv okunamadı ({}): {e}", zip_path.display()))?;

        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|e| format!("Arşiv girdisi okunamadı: {e}"))?;
            let Some(relative) = entry.enclosed_name() else {
                continue;
            };
            let out_path = dest.join(relative);

            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)
                    .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", out_path.display()))?;
                continue;
            }

            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", parent.display()))?;
            }
            let mut out = std::fs::File::create(&out_path)
                .map_err(|e| format!("Dosya oluşturulamadı ({}): {e}", out_path.display()))?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("Arşiv çıkarılamadı ({}): {e}", out_path.display()))?;
        }

        Ok(())
    })
    .await
    .map_err(|e| format!("Arşiv çıkarma görevi başarısız: {e}"))?
}

/// Linux/macOS tar.gz arşivlerini sistemdeki `tar` ile çıkarır.
/// Windows'ta kullanılmaz; çağrılmadığı sürece derleme sorunu oluşturmaz.
pub async fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), String> {
    ensure_dir(dest)?;
    let output = tokio::process::Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .arg("--strip-components=1")
        .output()
        .await
        .map_err(|e| format!("Arşiv çıkarılamadı ({}): {e}", archive.display()))?;

    if !output.status.success() {
        return Err(format!(
            "Arşiv çıkarılamadı ({}): {}",
            archive.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
