use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::AppHandle;

use crate::config::{self, LauncherConfig};
use crate::util;

#[derive(Deserialize)]
struct RawSearchHit {
    project_id: String,
    #[serde(default)]
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    project_type: String,
}

#[derive(Deserialize)]
struct RawSearchResponse {
    #[serde(default)]
    hits: Vec<RawSearchHit>,
}

#[derive(Serialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub project_type: String,
}

#[derive(Clone, Deserialize)]
struct MrHashes {
    #[serde(default)]
    sha1: Option<String>,
}

#[derive(Clone, Deserialize)]
struct MrFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    hashes: Option<MrHashes>,
}

#[derive(Clone, Deserialize)]
struct MrVersion {
    #[serde(default)]
    version_number: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    files: Vec<MrFile>,
}

#[derive(Serialize)]
pub struct InstalledMod {
    pub file_name: String,
    pub name: String,
    pub enabled: bool,
    pub size: u64,
}

#[derive(Serialize)]
pub struct ModpackSelection {
    pub url: String,
    pub file_name: String,
    pub version_number: String,
    pub sha1: Option<String>,
}

#[derive(Serialize)]
pub struct ModUpdate {
    pub file_name: String,
    pub name: String,
    pub new_file_name: String,
    pub version_number: String,
    pub url: String,
    pub sha1: Option<String>,
}

fn mods_dir(config: &LauncherConfig) -> Result<PathBuf, String> {
    let game_dir = config::game_dir(config)?;
    let dir = game_dir.join("mods");
    util::ensure_dir(&dir)?;
    Ok(dir)
}

fn valid_basename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name != "."
}

fn display_name(file_name: &str) -> String {
    file_name
        .strip_suffix(".disabled")
        .unwrap_or(file_name)
        .strip_suffix(".jar")
        .unwrap_or(file_name.strip_suffix(".disabled").unwrap_or(file_name))
        .to_string()
}

fn has_sha1(file: &MrFile) -> Option<String> {
    file.hashes
        .as_ref()
        .and_then(|hashes| hashes.sha1.clone())
        .filter(|value| !value.is_empty())
}

fn choose_version<'a>(versions: &'a [MrVersion], config: &LauncherConfig) -> Option<&'a MrVersion> {
    let mc = config.minecraft_version.trim();
    let loader = config.loader.trim().to_ascii_lowercase();
    let matching_mc: Vec<&MrVersion> = versions
        .iter()
        .filter(|version| version.game_versions.iter().any(|item| item == mc))
        .collect();
    if matching_mc.is_empty() {
        return None;
    }
    if let Some(found) = matching_mc
        .iter()
        .find(|version| version.loaders.iter().any(|item| item.eq_ignore_ascii_case(&loader)))
    {
        return Some(found);
    }
    if loader == "neoforge" {
        if let Some(found) = matching_mc
            .iter()
            .find(|version| version.loaders.iter().any(|item| item.eq_ignore_ascii_case("forge")))
        {
            return Some(found);
        }
    }
    matching_mc.first().copied()
}

pub async fn search(
    client: &reqwest::Client,
    query: &str,
    kind: &str,
) -> Result<Vec<SearchHit>, String> {
    let project_type = if kind == "modpack" { "modpack" } else { "mod" };
    let facets = format!("[[\"project_type:{project_type}\"]]");
    let response = client
        .get("https://api.modrinth.com/v2/search")
        .query(&[
            ("query", query.trim().to_string()),
            ("limit", "24".to_string()),
            ("facets", facets),
        ])
        .send()
        .await
        .map_err(|e| format!("Modrinth araması başarısız: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Modrinth araması başarısız: HTTP {status}"));
    }
    let parsed: RawSearchResponse = response
        .json()
        .await
        .map_err(|e| format!("Modrinth yanıtı çözümlenemedi: {e}"))?;
    Ok(parsed
        .hits
        .into_iter()
        .map(|hit| SearchHit {
            project_id: hit.project_id,
            slug: hit.slug,
            title: hit.title,
            description: hit.description,
            icon_url: hit.icon_url,
            downloads: hit.downloads,
            project_type: if hit.project_type.is_empty() {
                project_type.to_string()
            } else {
                hit.project_type
            },
        })
        .collect())
}

async fn fetch_versions(
    client: &reqwest::Client,
    project_id: &str,
) -> Result<Vec<MrVersion>, String> {
    let project_id = project_id.trim();
    if project_id.is_empty() || !project_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("Geçersiz Modrinth proje kimliği.".to_string());
    }
    let url = format!("https://api.modrinth.com/v2/project/{project_id}/version");
    util::fetch_json(client, &url, "Modrinth sürümleri").await
}

fn pick_primary_file(version: &MrVersion) -> Option<&MrFile> {
    version
        .files
        .iter()
        .find(|file| file.primary)
        .or_else(|| version.files.first())
}

pub async fn install_mod(
    client: &reqwest::Client,
    app: &AppHandle,
    config: &LauncherConfig,
    project_id: &str,
) -> Result<InstalledMod, String> {
    let versions = fetch_versions(client, project_id).await?;
    let selected = choose_version(&versions, config)
        .ok_or_else(|| format!("Bu mod {} / {} için uygun bir sürüm bulunamadı.", config.minecraft_version, config.loader))?;
    let file = pick_primary_file(selected)
        .ok_or_else(|| "Modrinth sürümünde indirilebilir dosya yok.".to_string())?;
    if !valid_basename(&file.filename) {
        return Err("Mod dosya adı geçersiz.".to_string());
    }
    if !(file.url.starts_with("https://") || file.url.starts_with("http://")) {
        return Err("Mod indirme adresi geçersiz.".to_string());
    }

    let dir = mods_dir(config)?;
    let dest = dir.join(&file.filename);
    util::emit_progress(app, "mod", 0, 0, format!("{} indiriliyor...", file.filename));
    util::download(client, &file.url, &dest, app, "mod", &file.filename).await?;

    if let Some(expected) = has_sha1(file) {
        let actual = util::sha1_file(&dest).await?;
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("{}: SHA-1 doğrulaması başarısız.", file.filename));
        }
    }

    let (name, enabled) = if file.filename.ends_with(".disabled") {
        (display_name(&file.filename), false)
    } else {
        (display_name(&file.filename), true)
    };
    Ok(InstalledMod {
        file_name: file.filename.clone(),
        name,
        enabled,
        size: std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0),
    })
}

pub async fn install_modpack(
    client: &reqwest::Client,
    config: &LauncherConfig,
    project_id: &str,
) -> Result<ModpackSelection, String> {
    let versions = fetch_versions(client, project_id).await?;
    let selected = choose_version(&versions, config)
        .ok_or_else(|| format!("Bu mod paketi {} için uygun bir sürüm bulunamadı.", config.minecraft_version))?;
    let file = pick_primary_file(selected)
        .ok_or_else(|| "Mod paketi sürümünde indirilebilir dosya yok.".to_string())?;
    if !(file.url.starts_with("https://") || file.url.starts_with("http://")) {
        return Err("Mod paketi indirme adresi geçersiz.".to_string());
    }
    Ok(ModpackSelection {
        url: file.url.clone(),
        file_name: file.filename.clone(),
        version_number: selected.version_number.clone(),
        sha1: has_sha1(file),
    })
}

pub fn list_installed(config: &LauncherConfig) -> Result<Vec<InstalledMod>, String> {
    let game_dir = config::game_dir(config)?;
    let dir = game_dir.join("mods");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut mods = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("Mod klasörü okunamadı: {e}"))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        let enabled = file_name.ends_with(".jar");
        let disabled = file_name.ends_with(".jar.disabled");
        if !enabled && !disabled {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        mods.push(InstalledMod {
            name: display_name(&file_name),
            file_name,
            enabled,
            size,
        });
    }
    mods.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(mods)
}

pub fn set_mod_enabled(config: &LauncherConfig, file_name: &str, enabled: bool) -> Result<(), String> {
    if !valid_basename(file_name) {
        return Err("Geçersiz dosya adı.".to_string());
    }
    let dir = mods_dir(config)?;
    let path = dir.join(file_name);
    if !path.is_file() {
        return Err("Mod dosyası bulunamadı.".to_string());
    }
    let target_name = if enabled {
        if file_name.ends_with(".jar") {
            return Ok(());
        }
        if let Some(stripped) = file_name.strip_suffix(".disabled") {
            stripped.to_string()
        } else {
            return Err("Bu dosya etkinleştirilemez.".to_string());
        }
    } else {
        if file_name.ends_with(".disabled") {
            return Ok(());
        }
        format!("{file_name}.disabled")
    };
    let target = dir.join(&target_name);
    if target.exists() {
        return Err("Hedef dosya zaten mevcut.".to_string());
    }
    std::fs::rename(&path, &target).map_err(|e| format!("Mod durumu değiştirilemedi: {e}"))
}

pub fn delete_mod(config: &LauncherConfig, file_name: &str) -> Result<(), String> {
    if !valid_basename(file_name) {
        return Err("Geçersiz dosya adı.".to_string());
    }
    let dir = mods_dir(config)?;
    let path = dir.join(file_name);
    if !path.is_file() {
        return Err("Mod dosyası bulunamadı.".to_string());
    }
    std::fs::remove_file(&path).map_err(|e| format!("Mod silinemedi: {e}"))
}

pub async fn check_mod_updates(
    client: &reqwest::Client,
    config: &LauncherConfig,
) -> Result<Vec<ModUpdate>, String> {
    let mods = list_installed(config)?;
    if mods.is_empty() {
        return Ok(Vec::new());
    }
    let dir = mods_dir(config)?;
    let mut hash_to_file: HashMap<String, String> = HashMap::new();
    for item in &mods {
        let path = dir.join(&item.file_name);
        if let Ok(hash) = util::sha1_file(&path).await {
            hash_to_file.insert(hash, item.file_name.clone());
        }
    }
    if hash_to_file.is_empty() {
        return Ok(Vec::new());
    }
    let hashes: Vec<String> = hash_to_file.keys().cloned().collect();
    let response = client
        .post("https://api.modrinth.com/v2/version_files/update")
        .json(&serde_json::json!({ "hashes": hashes, "algorithm": "sha1" }))
        .send()
        .await
        .map_err(|e| format!("Mod güncellemeleri kontrol edilemedi: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Mod güncellemeleri kontrol edilemedi: HTTP {status}"));
    }
    let updates: HashMap<String, MrVersion> = response
        .json()
        .await
        .map_err(|e| format!("Mod güncelleme yanıtı çözümlenemedi: {e}"))?;

    let mc = config.minecraft_version.trim();
    let loader = config.loader.trim().to_ascii_lowercase();
    let mut result = Vec::new();
    for (hash, version) in updates {
        let Some(old_file) = hash_to_file.get(&hash) else {
            continue;
        };
        let compatible_mc = version.game_versions.is_empty()
            || version.game_versions.iter().any(|item| item == mc);
        // Yeni sürüm mevcut Minecraft sürümüyle uyumlu değilse dokunma.
        if !compatible_mc {
            continue;
        }
        if !version.loaders.is_empty()
            && !version.loaders.iter().any(|item| item.eq_ignore_ascii_case(&loader))
        {
            continue;
        }
        let Some(file) = pick_primary_file(&version) else {
            continue;
        };
        if !valid_basename(&file.filename) {
            continue;
        }
        if has_sha1(file).as_deref().map(|h| h.eq_ignore_ascii_case(&hash)).unwrap_or(false) {
            continue;
        }
        result.push(ModUpdate {
            file_name: old_file.clone(),
            name: display_name(old_file),
            new_file_name: file.filename.clone(),
            version_number: version.version_number.clone(),
            url: file.url.clone(),
            sha1: has_sha1(file),
        });
    }
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(result)
}

pub async fn apply_mod_update(
    client: &reqwest::Client,
    app: &AppHandle,
    config: &LauncherConfig,
    url: &str,
    file_name: &str,
    sha1: Option<String>,
    old_file_name: Option<String>,
) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Geçersiz güncelleme adresi.".to_string());
    }
    if !valid_basename(file_name) {
        return Err("Geçersiz dosya adı.".to_string());
    }
    if let Some(old) = &old_file_name {
        if !valid_basename(old) {
            return Err("Geçersiz eski dosya adı.".to_string());
        }
    }
    let dir = mods_dir(config)?;
    let dest = dir.join(file_name);
    util::emit_progress(app, "mod", 0, 0, format!("{file_name} güncelleniyor..."));
    util::download(client, url, &dest, app, "mod", file_name).await?;
    if let Some(expected) = sha1.filter(|value| !value.is_empty()) {
        let actual = util::sha1_file(&dest).await?;
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("{file_name}: SHA-1 doğrulaması başarısız."));
        }
    }
    if let Some(old) = old_file_name {
        if old != file_name {
            let old_path = dir.join(&old);
            if old_path.is_file() {
                let _ = std::fs::remove_file(&old_path);
            }
            // Eski devre dışı sürümü de temizle.
            let old_disabled = dir.join(format!("{old}.disabled"));
            if old_disabled.is_file() {
                let _ = std::fs::remove_file(&old_disabled);
            }
        }
    }
    Ok(())
}
