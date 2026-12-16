use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use tauri::Manager;

use crate::config::LauncherConfig;
use crate::util::{self, ConditionalDownload};

#[derive(Serialize, Deserialize, Default)]
struct PackCacheMeta {
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
}

const BUNDLED_PREFIX: &str = "bundled:";
const BUNDLED_FILE: &str = "resources/create-fly-high-4.0.0.mrpack";

#[derive(Deserialize, Default)]
struct PackManifest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    minecraft: Option<String>,
    #[serde(default)]
    neoforge: Option<String>,
    #[serde(default)]
    forge: Option<String>,
    #[serde(default)]
    mods: Vec<ModEntry>,
    #[serde(default)]
    delete_obsolete: Option<bool>,
}

#[derive(Deserialize, Clone, Default)]
struct ModEntry {
    #[serde(default, alias = "filename", alias = "file")]
    name: String,
    #[serde(default, alias = "download")]
    url: String,
    #[serde(default)]
    sha1: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawManifest {
    Pack(PackManifest),
    List(Vec<ModEntry>),
}

struct Manifest {
    name: String,
    version: String,
    minecraft: Option<String>,
    neoforge: Option<String>,
    mods: Vec<ModEntry>,
    delete_obsolete: bool,
}

#[derive(Deserialize, Default, Clone)]
struct MrHashes {
    #[serde(default)]
    sha1: Option<String>,
}

#[derive(Deserialize, Default, Clone)]
struct MrEnv {
    #[serde(default)]
    client: Option<String>,
}

#[derive(Deserialize, Clone)]
struct MrFile {
    path: String,
    #[serde(default)]
    hashes: MrHashes,
    #[serde(default)]
    env: MrEnv,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(rename = "fileSize", default)]
    file_size: Option<u64>,
}

#[derive(Deserialize, Default)]
struct MrDependencies {
    #[serde(default)]
    minecraft: Option<String>,
    #[serde(default)]
    neoforge: Option<String>,
    #[serde(default)]
    forge: Option<String>,
}

#[derive(Deserialize)]
struct MrIndex {
    #[serde(default)]
    name: String,
    #[serde(rename = "versionId", default)]
    version_id: String,
    #[serde(default)]
    files: Vec<MrFile>,
    #[serde(default)]
    dependencies: MrDependencies,
}

struct MrPack {
    index: MrIndex,
    archive: PathBuf,
}

enum PackSource {
    Modrinth(MrPack),
    Legacy(String),
}

#[derive(Serialize, Clone)]
pub struct ModItem {
    pub name: String,
    pub url: String,
    pub sha1: Option<String>,
}

#[derive(Serialize)]
pub struct ModpackInfo {
    pub name: String,
    pub version: String,
    pub minecraft: Option<String>,
    pub neoforge: Option<String>,
    pub mods: Vec<ModItem>,
}

#[derive(Serialize, Clone)]
pub struct SyncItem {
    pub name: String,
    pub status: String,
}

#[derive(Serialize)]
pub struct SyncResult {
    pub name: String,
    pub version: String,
    pub total: usize,
    pub downloaded: usize,
    pub skipped: usize,
    pub removed: usize,
    pub mods: Vec<SyncItem>,
}

#[derive(Serialize, Deserialize, Default)]
struct ModpackState {
    #[serde(default)]
    version: String,
    #[serde(default)]
    files: Vec<String>,
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_string()
}

fn safe_relative(path: &str) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return Err(format!("Mod paketi geçersiz dosya yolu içeriyor: {path}")),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("Mod paketi boş dosya yolu içeriyor.".to_string());
    }
    Ok(clean)
}

fn notify_progress(
    app: Option<&tauri::AppHandle>,
    task: &str,
    current: u64,
    total: u64,
    message: impl Into<String>,
) {
    if let Some(app) = app {
        util::emit_progress(app, task, current, total, message);
    }
}

fn notify_log(app: Option<&tauri::AppHandle>, line: impl Into<String>) {
    match app {
        Some(app) => util::emit_log(app, line),
        None => println!("{}", line.into()),
    }
}

fn bundled_pack_path(app: Option<&tauri::AppHandle>) -> Result<PathBuf, String> {
    let relative = PathBuf::from(BUNDLED_FILE);
    if let Some(app) = app {
        if let Ok(dir) = app.path().resource_dir() {
            let installed = dir.join(&relative);
            if installed.is_file() {
                return Ok(installed);
            }
        }
    }

    let development = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(&relative);
    if development.is_file() {
        return Ok(development);
    }

    let expected = app
        .and_then(|app| app.path().resource_dir().ok())
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        .join(&relative);
    Err(format!(
        "Gömülü mod paketi bulunamadı: {}",
        expected.display()
    ))
}

fn open_mrpack(path: &Path) -> Result<MrPack, String> {
    let file = File::open(path)
        .map_err(|e| format!("Mod paketi açılamadı ({}): {e}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Mod paketi geçersiz: {e}"))?;
    let mut entry = archive
        .by_name("modrinth.index.json")
        .map_err(|_| "Mod paketinde modrinth.index.json yok.".to_string())?;
    let mut raw = String::new();
    entry
        .read_to_string(&mut raw)
        .map_err(|e| format!("Mod paketi indeksi okunamadı: {e}"))?;
    drop(entry);

    let index: MrIndex =
        serde_json::from_str(&raw).map_err(|e| format!("Mod paketi indeksi geçersiz: {e}"))?;
    if index.files.is_empty() {
        return Err("Mod paketinde indirilecek dosya listesi boş.".to_string());
    }

    Ok(MrPack {
        index,
        archive: path.to_path_buf(),
    })
}

async fn resolve_source(
    app: Option<&tauri::AppHandle>,
    client: &reqwest::Client,
    config: &LauncherConfig,
) -> Result<PackSource, String> {
    let source = config.modpack_url.trim();
    if source.is_empty() {
        return Err("Mod paketi kaynağı ayarlanmamış.".to_string());
    }

    if source.starts_with(BUNDLED_PREFIX) {
        let path = bundled_pack_path(app)?;
        return Ok(PackSource::Modrinth(open_mrpack(&path)?));
    }

    let is_mrpack = source
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .ends_with(".mrpack");

    if is_mrpack {
        let path = if source.starts_with("http://") || source.starts_with("https://") {
            let cache_dir = util::data_root().join("modpack");
            util::ensure_dir(&cache_dir)?;
            let cache = cache_dir.join("pack.mrpack");
            let meta_path = cache_dir.join("pack.mrpack.meta");
            let cached_meta: Option<PackCacheMeta> = std::fs::read_to_string(&meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).ok());
            let (etag, last_modified) = if cache.is_file() {
                cached_meta
                    .map(|meta| (meta.etag, meta.last_modified))
                    .unwrap_or((None, None))
            } else {
                (None, None)
            };
            match util::download_quiet_conditional(
                client,
                source,
                &cache,
                etag.as_deref(),
                last_modified.as_deref(),
            )
            .await?
            {
                ConditionalDownload::NotModified => {}
                ConditionalDownload::Downloaded {
                    etag,
                    last_modified,
                } => {
                    let meta = PackCacheMeta {
                        etag,
                        last_modified,
                    };
                    if let Ok(raw) = serde_json::to_string(&meta) {
                        let _ = std::fs::write(&meta_path, raw);
                    }
                }
            }
            cache
        } else {
            let local = PathBuf::from(source);
            if !local.is_file() {
                return Err(format!("Mod paketi dosyası bulunamadı: {}", local.display()));
            }
            local
        };
        return Ok(PackSource::Modrinth(open_mrpack(&path)?));
    }

    Ok(PackSource::Legacy(source.to_string()))
}

async fn fetch_manifest(client: &reqwest::Client, url: &str) -> Result<Manifest, String> {
    let raw: RawManifest = util::fetch_json(client, url, "Mod paketi manifesti").await?;
    let (name, version, minecraft, neoforge, mods, delete_obsolete) = match raw {
        RawManifest::Pack(pack) => (
            pack.name,
            pack.version,
            pack.minecraft,
            pack.neoforge.or(pack.forge),
            pack.mods,
            pack.delete_obsolete.unwrap_or(true),
        ),
        RawManifest::List(list) => (
            "Mod Paketi".to_string(),
            String::new(),
            None,
            None,
            list,
            true,
        ),
    };

    for entry in &mods {
        if !(entry.url.starts_with("http://") || entry.url.starts_with("https://")) {
            return Err(format!(
                "Manifestte geçersiz mod adresi var: {}",
                if entry.name.is_empty() { "?" } else { &entry.name }
            ));
        }
    }

    Ok(Manifest {
        name: if name.trim().is_empty() {
            "Mod Paketi".to_string()
        } else {
            name
        },
        version,
        minecraft,
        neoforge,
        mods,
        delete_obsolete,
    })
}

fn mod_file_name(entry: &ModEntry) -> Result<String, String> {
    let raw = if entry.name.trim().is_empty() {
        entry
            .url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string()
    } else {
        entry.name.trim().to_string()
    };

    let file = Path::new(&raw)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("Geçersiz mod dosya adı: {raw}"))?
        .to_string();

    if file.is_empty() || file == "." || file == ".." {
        return Err(format!("Geçersiz mod dosya adı: {raw}"));
    }

    let mut file = file;
    if !(file.ends_with(".jar") || file.ends_with(".jar.disabled")) {
        file.push_str(".jar");
    }
    Ok(file)
}

fn mrpack_info(pack: &MrPack) -> ModpackInfo {
    let mods = pack
        .index
        .files
        .iter()
        .filter(|file| file.env.client.as_deref() != Some("unsupported"))
        .map(|file| ModItem {
            name: file_name(&file.path),
            url: file.downloads.first().cloned().unwrap_or_default(),
            sha1: file.hashes.sha1.clone(),
        })
        .collect();

    ModpackInfo {
        name: if pack.index.name.trim().is_empty() {
            "Mod Paketi".to_string()
        } else {
            pack.index.name.clone()
        },
        version: pack.index.version_id.clone(),
        minecraft: pack.index.dependencies.minecraft.clone(),
        neoforge: pack
            .index
            .dependencies
            .neoforge
            .clone()
            .or_else(|| pack.index.dependencies.forge.clone()),
        mods,
    }
}

pub async fn info(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    config: &LauncherConfig,
) -> Result<ModpackInfo, String> {
    match resolve_source(Some(app), client, config).await? {
        PackSource::Modrinth(pack) => Ok(mrpack_info(&pack)),
        PackSource::Legacy(url) => {
            let manifest = fetch_manifest(client, &url).await?;
            let mods = manifest
                .mods
                .iter()
                .map(|entry| ModItem {
                    name: mod_file_name(entry).unwrap_or_else(|_| entry.name.clone()),
                    url: entry.url.clone(),
                    sha1: entry.sha1.clone(),
                })
                .collect();

            Ok(ModpackInfo {
                name: manifest.name,
                version: manifest.version,
                minecraft: manifest.minecraft,
                neoforge: manifest.neoforge,
                mods,
            })
        }
    }
}

fn state_path(game_dir: &Path) -> PathBuf {
    game_dir.join(".ply").join("modpack-state.json")
}

fn load_state(game_dir: &Path) -> ModpackState {
    let path = state_path(game_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_state(game_dir: &Path, version: &str, files: &[String]) -> Result<(), String> {
    let path = state_path(game_dir);
    if let Some(parent) = path.parent() {
        util::ensure_dir(parent)?;
    }
    let state = ModpackState {
        version: version.to_string(),
        files: files.to_vec(),
    };
    let raw = serde_json::to_string_pretty(&state)
        .map_err(|e| format!("Mod paketi durumu serileştirilemedi: {e}"))?;
    std::fs::write(&path, raw).map_err(|e| format!("Mod paketi durumu yazılamadı: {e}"))
}

async fn file_matches(path: &Path, file: &MrFile) -> bool {
    if !path.is_file() {
        return false;
    }
    if let Some(expected) = file
        .hashes
        .sha1
        .as_deref()
        .map(str::trim)
        .filter(|sha| !sha.is_empty())
    {
        return util::sha1_file(path)
            .await
            .map(|actual| actual.eq_ignore_ascii_case(expected))
            .unwrap_or(false);
    }
    if let Some(size) = file.file_size {
        return std::fs::metadata(path)
            .map(|meta| meta.len() == size)
            .unwrap_or(false);
    }
    true
}

fn extract_from_zip(archive_path: &Path, game_dir: &Path) -> Result<Vec<String>, String> {
    let file = File::open(archive_path)
        .map_err(|e| format!("Mod paketi açılamadı ({}): {e}", archive_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Mod paketi geçersiz: {e}"))?;
    let mut installed = Vec::new();

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("Mod paketi okunamadı: {e}"))?;
        if entry.is_dir() {
            continue;
        }

        let name = entry.name().to_string();
        let relative = name
            .strip_prefix("overrides/")
            .or_else(|| name.strip_prefix("client-overrides/"));

        let Some(relative) = relative else {
            continue;
        };
        if relative.is_empty() {
            continue;
        }

        let clean = safe_relative(relative)?;
        let dest = game_dir.join(&clean);
        if let Some(parent) = dest.parent() {
            util::ensure_dir(parent)?;
        }
        let mut output =
            File::create(&dest).map_err(|e| format!("Dosya yazılamadı ({}): {e}", dest.display()))?;
        std::io::copy(&mut entry, &mut output)
            .map_err(|e| format!("Dosya çıkarılamadı ({}): {e}", dest.display()))?;
        output
            .flush()
            .map_err(|e| format!("Dosya yazılamadı ({}): {e}", dest.display()))?;

        installed.push(clean.to_string_lossy().replace('\\', "/"));
    }

    Ok(installed)
}

fn is_pack_content(path: &str) -> bool {
    path.starts_with("mods/")
        || path.starts_with("shaderpacks/")
        || path.starts_with("resourcepacks/")
}

async fn sync_mrpack(
    app: Option<&tauri::AppHandle>,
    client: &reqwest::Client,
    pack: &MrPack,
    game_dir: &Path,
) -> Result<SyncResult, String> {
    let name = if pack.index.name.trim().is_empty() {
        "Mod Paketi".to_string()
    } else {
        pack.index.name.clone()
    };
    let version = pack.index.version_id.clone();
    let total = pack.index.files.len();
    let previous = load_state(game_dir);
    let pack_changed = previous.version != version;

    notify_log(
        app,
        format!(
            "[modpack] {name} v{version}: {total} dosya kontrol ediliyor ({}).",
            if pack_changed { "yeni sürüm" } else { "güncel" }
        ),
    );
    notify_progress(app, "modpack", 0, total as u64, "Mod paketi hazırlanıyor...");

    let mut expected: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut downloaded = 0usize;
    let mut skipped = 0usize;
    let mut statuses: Vec<SyncItem> = Vec::with_capacity(total);

    for (index, file) in pack.index.files.iter().enumerate() {
        let clean = safe_relative(&file.path)?;
        if !seen.insert(file.path.clone()) {
            return Err(format!(
                "Mod paketinde aynı dosya birden fazla kez var: {}",
                file.path
            ));
        }
        if file.env.client.as_deref() == Some("unsupported") {
            continue;
        }

        let display = file_name(&file.path);
        let dest = game_dir.join(&clean);
        expected.push(file.path.clone());

        if file_matches(&dest, file).await {
            skipped += 1;
            statuses.push(SyncItem {
                name: display,
                status: "güncel".to_string(),
            });
        } else {
            let url = file
                .downloads
                .first()
                .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
                .ok_or_else(|| format!("Dosya için geçerli indirme adresi yok: {}", file.path))?;
            if let Some(parent) = dest.parent() {
                util::ensure_dir(parent)?;
            }
            notify_progress(
                app,
                "modpack",
                index as u64,
                total as u64,
                format!("İndiriliyor: {display}"),
            );
            util::download_quiet(client, url, &dest).await?;

            if !file_matches(&dest, file).await {
                let _ = std::fs::remove_file(&dest);
                return Err(format!("Dosya doğrulanamadı (SHA1 uyuşmuyor): {}", file.path));
            }

            downloaded += 1;
            statuses.push(SyncItem {
                name: display,
                status: "indirildi".to_string(),
            });
        }

        notify_progress(
            app,
            "modpack",
            (index + 1) as u64,
            total as u64,
            format!("{}/{} dosya hazır", index + 1, total),
        );
    }

    let mut state_files: HashSet<String> = expected.iter().cloned().collect();
    if pack_changed {
        let archive = pack.archive.clone();
        let root = game_dir.to_path_buf();
        let overrides = tokio::task::spawn_blocking(move || extract_from_zip(&archive, &root))
            .await
            .map_err(|e| format!("Mod paketi çıkarma görevi başarısız: {e}"))??;
        notify_log(
            app,
            format!("[modpack] {} ek dosya çıkarıldı.", overrides.len()),
        );
        state_files.extend(overrides);
    } else {
        for old in &previous.files {
            let old_path = if old.contains('/') || old.contains('\\') {
                old.clone()
            } else {
                format!("mods/{old}")
            };
            if !is_pack_content(&old_path) {
                state_files.insert(old_path);
            }
        }
    }

    let mut removed = 0usize;
    if pack_changed {
        for old in &previous.files {
            let old_path = if old.contains('/') || old.contains('\\') {
                old.clone()
            } else {
                format!("mods/{old}")
            };
            if state_files.contains(old) || state_files.contains(&old_path) || !is_pack_content(&old_path) {
                continue;
            }
            let Ok(clean) = safe_relative(&old_path) else {
                continue;
            };
            let path = game_dir.join(clean);
            if path.is_file() && std::fs::remove_file(&path).is_ok() {
                removed += 1;
                notify_log(app, format!("[modpack] Kaldırıldı: {old_path}"));
            }
        }
    }

    let mut files: Vec<String> = state_files.into_iter().collect();
    files.sort();
    save_state(game_dir, &version, &files)?;

    notify_log(
        app,
        format!(
            "[modpack] Tamamlandı: {downloaded} indirildi, {skipped} güncel, {removed} kaldırıldı."
        ),
    );

    Ok(SyncResult {
        name,
        version,
        total,
        downloaded,
        skipped,
        removed,
        mods: statuses,
    })
}

async fn sync_legacy(
    app: Option<&tauri::AppHandle>,
    client: &reqwest::Client,
    manifest: &Manifest,
    game_dir: &Path,
) -> Result<SyncResult, String> {
    let mods_dir = game_dir.join("mods");
    util::ensure_dir(&mods_dir)?;

    let total = manifest.mods.len();
    let mut downloaded = 0usize;
    let mut skipped = 0usize;
    let mut statuses: Vec<SyncItem> = Vec::new();
    let mut expected: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    notify_log(
        app,
        format!(
            "[modpack] {} v{}: {total} mod kontrol ediliyor.",
            manifest.name, manifest.version
        ),
    );

    for entry in &manifest.mods {
        let file = mod_file_name(entry)?;
        if !seen.insert(file.clone()) {
            return Err(format!(
                "Manifestte aynı dosya birden fazla kez var: {file}"
            ));
        }
        expected.push(file.clone());
        let dest = mods_dir.join(&file);

        let mut needs_download = true;
        if dest.exists() {
            match entry
                .sha1
                .as_deref()
                .map(str::trim)
                .filter(|sha| !sha.is_empty())
            {
                Some(expected_sha) => {
                    if let Ok(actual) = util::sha1_file(&dest).await {
                        if actual.eq_ignore_ascii_case(expected_sha) {
                            needs_download = false;
                        }
                    }
                }
                None => needs_download = false,
            }
        }

        if needs_download {
            notify_progress(
                app,
                "modpack",
                (downloaded + skipped) as u64,
                total as u64,
                format!("Mod indiriliyor: {file}"),
            );
            match app {
                Some(app) => {
                    util::download(
                        client,
                        &entry.url,
                        &dest,
                        app,
                        "modpack",
                        &format!("Mod: {file}"),
                    )
                    .await?;
                }
                None => {
                    util::download_quiet(client, &entry.url, &dest).await?;
                }
            }

            if let Some(expected_sha) = entry
                .sha1
                .as_deref()
                .map(str::trim)
                .filter(|sha| !sha.is_empty())
            {
                let actual = util::sha1_file(&dest).await?;
                if !actual.eq_ignore_ascii_case(expected_sha) {
                    let _ = std::fs::remove_file(&dest);
                    return Err(format!("Mod doğrulanamadı (SHA1 uyuşmuyor): {file}"));
                }
            }

            downloaded += 1;
            statuses.push(SyncItem {
                name: file,
                status: "indirildi".to_string(),
            });
        } else {
            skipped += 1;
            statuses.push(SyncItem {
                name: file,
                status: "güncel".to_string(),
            });
        }
    }

    let previous = load_state(game_dir);
    let mut removed = 0usize;
    if manifest.delete_obsolete {
        for old in &previous.files {
            let old_name = if let Some(rest) = old.strip_prefix("mods/") {
                rest.to_string()
            } else if old.contains('/') || old.contains('\\') {
                continue;
            } else {
                old.clone()
            };
            if expected.iter().any(|name| name == &old_name) {
                continue;
            }
            let path = mods_dir.join(&old_name);
            if path.exists() && std::fs::remove_file(&path).is_ok() {
                removed += 1;
                notify_log(app, format!("[modpack] Kaldırıldı: {old_name}"));
            }
        }
    }
    save_state(game_dir, &manifest.version, &expected)?;

    notify_log(
        app,
        format!(
            "[modpack] Tamamlandı: {downloaded} indirildi, {skipped} güncel, {removed} kaldırıldı."
        ),
    );

    Ok(SyncResult {
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        total,
        downloaded,
        skipped,
        removed,
        mods: statuses,
    })
}

pub async fn sync(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    config: &LauncherConfig,
    game_dir: &Path,
) -> Result<SyncResult, String> {
    match resolve_source(Some(app), client, config).await? {
        PackSource::Modrinth(pack) => sync_mrpack(Some(app), client, &pack, game_dir).await,
        PackSource::Legacy(url) => {
            let manifest = fetch_manifest(client, &url).await?;
            sync_legacy(Some(app), client, &manifest, game_dir).await
        }
    }
}
