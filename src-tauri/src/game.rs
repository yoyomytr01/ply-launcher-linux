use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};

use crate::accounts::{self, Account};
use crate::auth;
use crate::config::{self, LauncherConfig};
use crate::java;
use crate::modpack;
use crate::util;

const VERSION_MANIFEST_URL: &str =
    "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";

pub type GameSlot = Arc<Mutex<Option<Child>>>;

#[derive(Deserialize)]
struct VersionManifest {
    versions: Vec<VersionRef>,
}

#[derive(Deserialize)]
struct VersionRef {
    id: String,
    url: String,
}

#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct VersionJson {
    #[serde(default)]
    inherits_from: Option<String>,
    #[serde(default)]
    main_class: Option<String>,
    #[serde(default)]
    arguments: Option<Arguments>,
    #[serde(default)]
    minecraft_arguments: Option<String>,
    #[serde(default)]
    libraries: Vec<Library>,
    #[serde(default)]
    asset_index: Option<AssetIndexRef>,
    #[serde(default)]
    downloads: Option<VersionDownloads>,
    #[serde(default)]
    logging: Option<LoggingConfig>,
}

#[derive(Clone, Deserialize, Default)]
struct LoggingConfig {
    #[serde(default)]
    client: Option<LoggingClient>,
}

#[derive(Clone, Deserialize, Default)]
struct LoggingClient {
    #[serde(default)]
    argument: String,
    #[serde(default)]
    file: Option<LoggingFile>,
}

#[derive(Clone, Deserialize, Default)]
struct LoggingFile {
    #[serde(default)]
    id: String,
    #[serde(default)]
    sha1: String,
    #[serde(default)]
    url: String,
}

#[derive(Clone, Deserialize, Default)]
struct Arguments {
    #[serde(default)]
    game: Vec<Argument>,
    #[serde(default)]
    jvm: Vec<Argument>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Argument {
    Plain(String),
    Conditional {
        #[serde(default)]
        rules: Vec<Rule>,
        value: ArgValue,
    },
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum ArgValue {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Deserialize, Default)]
struct Rule {
    #[serde(default)]
    action: String,
    #[serde(default)]
    os: Option<OsRule>,
    #[serde(default)]
    features: Option<HashMap<String, bool>>,
}

#[derive(Clone, Deserialize, Default)]
struct OsRule {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arch: Option<String>,
}

#[derive(Clone, Deserialize, Default)]
struct Library {
    #[serde(default)]
    name: String,
    #[serde(default)]
    downloads: Option<LibDownloads>,
    #[serde(default)]
    natives: Option<HashMap<String, String>>,
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Clone, Deserialize, Default)]
struct LibDownloads {
    #[serde(default)]
    artifact: Option<Artifact>,
    #[serde(default)]
    classifiers: Option<HashMap<String, Artifact>>,
}

#[derive(Clone, Deserialize, Default)]
struct Artifact {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    sha1: String,
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Deserialize, Default)]
struct VersionDownloads {
    #[serde(default)]
    client: Option<Artifact>,
}

#[derive(Clone, Deserialize, Default)]
struct AssetIndexRef {
    #[serde(default)]
    id: String,
    #[serde(default)]
    url: String,
}

struct ResolvedVersion {
    id: String,
    main_class: String,
    libraries: Vec<Library>,
    arguments: Arguments,
    minecraft_arguments: Option<String>,
    asset_index: AssetIndexRef,
    client_jar: PathBuf,
    logging: Option<LoggingClient>,
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("Dosya okunamadı ({}): {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("Dosya çözümlenemedi ({}): {e}", path.display()))
}

fn current_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn current_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "arm64"
    }
}

fn classpath_separator() -> &'static str {
    if cfg!(target_os = "windows") {
        ";"
    } else {
        ":"
    }
}

fn rule_matches(rule: &Rule, features: &HashMap<String, bool>) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != current_os() {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if arch != current_arch() {
                return false;
            }
        }
    }
    if let Some(required) = &rule.features {
        for (key, expected) in required {
            if features.get(key).copied().unwrap_or(false) != *expected {
                return false;
            }
        }
    }
    true
}

fn rules_allow(rules: &[Rule], features: &HashMap<String, bool>) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, features) {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

fn evaluate_arguments(arguments: &[Argument], features: &HashMap<String, bool>) -> Vec<String> {
    let mut out = Vec::new();
    for argument in arguments {
        match argument {
            Argument::Plain(value) => out.push(value.clone()),
            Argument::Conditional { rules, value } => {
                if rules_allow(rules, features) {
                    match value {
                        ArgValue::One(one) => out.push(one.clone()),
                        ArgValue::Many(many) => out.extend(many.iter().cloned()),
                    }
                }
            }
        }
    }
    out
}

fn maven_path(name: &str, classifier: Option<&str>) -> Option<String> {
    let (coords, extension) = match name.split_once('@') {
        Some((coords, ext)) => (coords, ext.to_string()),
        None => (name, "jar".to_string()),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0];
    let artifact = parts[1];
    let version = parts[2];
    let classifier = classifier.or_else(|| parts.get(3).copied());
    let file = match classifier {
        Some(value) if !value.is_empty() => format!("{artifact}-{version}-{value}.{extension}"),
        _ => format!("{artifact}-{version}.{extension}"),
    };
    Some(format!(
        "{}/{}/{}/{}",
        group.replace('.', "/"),
        artifact,
        version,
        file
    ))
}

struct ArtifactInfo {
    rel: String,
    url: String,
    sha1: String,
    size: u64,
}

fn resolve_artifact(lib: &Library, classifier: Option<&str>) -> Option<ArtifactInfo> {
    if let Some(downloads) = &lib.downloads {
        let artifact = match classifier {
            Some(key) => downloads.classifiers.as_ref().and_then(|map| map.get(key)),
            None => downloads.artifact.as_ref(),
        };
        if let Some(artifact) = artifact {
            let rel = artifact
                .path
                .clone()
                .or_else(|| maven_path(&lib.name, classifier))?;
            let url = match artifact.url.as_deref() {
                Some(url) if !url.is_empty() => url.to_string(),
                _ => {
                    let base = lib.url.as_deref()?;
                    format!("{}/{}", base.trim_end_matches('/'), rel)
                }
            };
            return Some(ArtifactInfo {
                rel,
                url,
                sha1: artifact.sha1.clone(),
                size: artifact.size,
            });
        }
    }

    if classifier.is_none() {
        if let Some(base) = &lib.url {
            let rel = maven_path(&lib.name, None)?;
            return Some(ArtifactInfo {
                url: format!("{}/{}", base.trim_end_matches('/'), rel),
                rel,
                sha1: String::new(),
                size: 0,
            });
        }
    }
    None
}

/// İndirilen bir dosyanın sağlam olup olmadığını doğrular.
/// Boyut biliniyorsa birebir boyut, sha1 biliniyorsa hash kontrol edilir;
/// ikisi de yoksa en azından var ve boş olmayan bir dosya aranır.
/// Böylece yarım kalmış (kesilmiş) indirmeler "var" sayılıp oyunu
/// bozuk jarlarla açmaya çalışmak yerine yeniden indirilir.
async fn artifact_file_valid(path: &Path, sha1: &str, size: u64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() == 0 {
        return false;
    }
    if size > 0 && meta.len() != size {
        return false;
    }
    if !sha1.is_empty() {
        return match util::sha1_file(path).await {
            Ok(actual) => actual.eq_ignore_ascii_case(sha1),
            Err(_) => false,
        };
    }
    true
}

/// Kurulum sırasında üretilen jar'ların (NeoForge client/universal ve
/// yamalı Minecraft "slim" jar'ı) sağlam görünüp görünmediğini kontrol eder.
/// Bu dosyalar sürüm JSON'undaki indirilecekler listesinde olmadığı için
/// kütüphane indirme adımıyla onarılamazlar; sadece yükleyici kurulumunu
/// yeniden çalıştırmak düzeltir. Kesilmiş bir jar, zip merkezi dizini
/// okunamadığı için geçersiz sayılır.
fn produced_jar_looks_valid(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() < 1_000_000 {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    archive.len() > 10
}

/// NeoForge kurulumunun eksiksiz tamamlanıp tamamlanmadığını doğrular.
/// Yükleyici JSON'u kurulumun başında yazabildiği için yalnızca JSON'un
/// varlığı yeterli değildir; üretilen çekirdek jar'lar da eksiksiz olmalıdır.
fn loader_install_complete(game_dir: &Path, config: &LauncherConfig, version_id: &str) -> bool {
    let json_path = game_dir
        .join("versions")
        .join(version_id)
        .join(format!("{version_id}.json"));
    if read_json::<VersionJson>(&json_path).is_err() {
        return false;
    }

    // Forge için üretilen jar denetimi NeoForge'a özgü yollara dayanır;
    // eski davranış korunur (yalnızca JSON denetimi).
    if config.loader != "neoforge" {
        return true;
    }

    let loader_version = config.loader_version.trim();
    let neoforge_dir = game_dir
        .join("libraries")
        .join("net/neoforged/neoforge")
        .join(loader_version);
    let client_jar = neoforge_dir.join(format!("neoforge-{loader_version}-client.jar"));
    let universal_jar = neoforge_dir.join(format!("neoforge-{loader_version}-universal.jar"));
    if !produced_jar_looks_valid(&client_jar) || !produced_jar_looks_valid(&universal_jar) {
        return false;
    }

    // Yamalı Minecraft istemcisi: libraries/net/minecraft/client/<sürüm>-<zaman>/*-slim.jar
    let mc_client_root = game_dir.join("libraries/net/minecraft/client");
    let Ok(entries) = std::fs::read_dir(&mc_client_root) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(inner) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for file in inner.flatten() {
            let name = file.file_name().to_string_lossy().to_string();
            if name.ends_with("-slim.jar") && produced_jar_looks_valid(&file.path()) {
                return true;
            }
        }
    }
    false
}

fn is_native_only(lib: &Library) -> bool {
    if lib
        .downloads
        .as_ref()
        .map(|d| d.artifact.is_none())
        .unwrap_or(false)
        && lib
            .downloads
            .as_ref()
            .and_then(|d| d.classifiers.as_ref())
            .is_some()
    {
        return true;
    }
    lib.name
        .split(':')
        .nth(3)
        .map(|classifier| classifier.contains("natives"))
        .unwrap_or(false)
}

fn native_classifier(lib: &Library) -> Option<String> {
    lib.natives
        .as_ref()
        .and_then(|natives| natives.get(current_os()).cloned())
}

fn merge_libraries(base: &mut Vec<Library>, extra: Vec<Library>) {
    for lib in extra {
        if let Some(index) = base.iter().position(|existing| existing.name == lib.name) {
            base[index] = lib;
        } else {
            base.push(lib);
        }
    }
}

fn find_loader_version(game_dir: &Path, config: &LauncherConfig) -> Option<String> {
    let prefix = if config.loader == "forge" {
        format!("{}-forge-", config.minecraft_version)
    } else {
        "neoforge-".to_string()
    };
    let versions_dir = game_dir.join("versions");
    let entries = std::fs::read_dir(&versions_dir).ok()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        if !name.starts_with(&prefix) || !name.contains(&config.loader_version) {
            continue;
        }
        if !path.join(format!("{name}.json")).exists() {
            continue;
        }
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best
            .as_ref()
            .map(|(time, _)| modified > *time)
            .unwrap_or(true)
        {
            best = Some((modified, name));
        }
    }

    best.map(|(_, name)| name)
}

async fn ensure_vanilla(
    app: &AppHandle,
    client: &reqwest::Client,
    config: &LauncherConfig,
    game_dir: &Path,
) -> Result<(), String> {
    let version = config.minecraft_version.trim().to_string();
    let version_dir = game_dir.join("versions").join(&version);
    util::ensure_dir(&version_dir)?;
    let json_path = version_dir.join(format!("{version}.json"));

    let mut version_json: Option<VersionJson> = if json_path.exists() {
        read_json(&json_path).ok()
    } else {
        None
    };

    if version_json.is_none() {
        util::emit_progress(app, "minecraft", 0, 0, "Minecraft sürüm bilgisi alınıyor...");
        let manifest: VersionManifest =
            util::fetch_json(client, VERSION_MANIFEST_URL, "Minecraft sürüm listesi").await?;
        let entry = manifest
            .versions
            .iter()
            .find(|item| item.id == version)
            .ok_or_else(|| format!("Minecraft {version} sürümü bulunamadı."))?;
        util::download(
            client,
            &entry.url,
            &json_path,
            app,
            "minecraft",
            &format!("Minecraft {version} sürüm bilgisi"),
        )
        .await?;
        version_json = Some(read_json(&json_path)?);
    }

    let version_json = version_json.unwrap();
    let jar_path = version_dir.join(format!("{version}.jar"));
    let client_artifact = version_json
        .downloads
        .as_ref()
        .and_then(|downloads| downloads.client.clone());
    let (expected_sha1, expected_size) = match &client_artifact {
        Some(artifact) => (artifact.sha1.clone(), artifact.size),
        None => (String::new(), 0),
    };
    // Yarım kalmış indirme (örn. 0 byte) "var" sayılıp kullanılmasın diye
    // boyut/hash doğrulanır; bozuksa silinip yeniden indirilir.
    if !artifact_file_valid(&jar_path, &expected_sha1, expected_size).await {
        if jar_path.exists() {
            let _ = std::fs::remove_file(&jar_path);
            util::emit_log(
                app,
                format!("[minecraft] Bozuk/eksik istemci jar'ı yeniden indiriliyor: {version}.jar"),
            );
        }
        let url = client_artifact
            .and_then(|artifact| artifact.url.clone())
            .ok_or("Minecraft istemci indirme adresi bulunamadı.".to_string())?;
        util::download(
            client,
            &url,
            &jar_path,
            app,
            "minecraft",
            &format!("Minecraft {version} istemcisi"),
        )
        .await?;
    }
    Ok(())
}

fn loader_installer_url(config: &LauncherConfig) -> Result<String, String> {
    let version = config.loader_version.trim();
    let mc = config.minecraft_version.trim();
    if version.is_empty() || mc.is_empty() {
        return Err("Minecraft veya yükleyici sürümü ayarlarda boş.".to_string());
    }
    match config.loader.as_str() {
        "forge" => Ok(format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{version}/forge-{mc}-{version}-installer.jar"
        )),
        "neoforge" => Ok(format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar"
        )),
        other => Err(format!("Bilinmeyen mod yükleyici: {other}")),
    }
}

async fn ensure_loader(
    app: &AppHandle,
    client: &reqwest::Client,
    config: &LauncherConfig,
    game_dir: &Path,
    java: &Path,
) -> Result<String, String> {
    if let Some(version) = find_loader_version(game_dir, config) {
        if loader_install_complete(game_dir, config, &version) {
            return Ok(version);
        }
        // Kurulum yarım kalmış: sürüm JSON'u var ama yükleyicinin ürettiği
        // çekirdek jar'lar (neoforge client/universal, yamalı minecraft slim)
        // eksik/bozuk. Bu durumda oyun "... [MISSING]" hatasıyla çıkış kodu 1
        // vererek kapanır. Yarım kurulum izlerini temizleyip aşağıda
        // yükleyici yeniden çalıştırılır; mods/config/saves korunur.
        util::emit_log(
            app,
            "[loader] Kurulu sürüm eksik/yarım görünüyor; yükleyici yeniden çalıştırılacak...".to_string(),
        );
        let _ = std::fs::remove_dir_all(game_dir.join("versions").join(&version));
        if config.loader == "neoforge" {
            let loader_version = config.loader_version.trim().to_string();
            let _ = std::fs::remove_dir_all(
                game_dir
                    .join("libraries/net/neoforged/neoforge")
                    .join(&loader_version),
            );
            let _ = std::fs::remove_dir_all(game_dir.join("libraries/net/minecraft/client"));
        }
    }

    let url = loader_installer_url(config)?;
    let runtime_dir = util::runtime_dir();
    util::ensure_dir(&runtime_dir)?;
    let installer = runtime_dir.join(format!("installer-{}.jar", config.loader_version.trim()));
    let installer_valid = std::fs::metadata(&installer)
        .map(|meta| meta.len() >= 1_000_000)
        .unwrap_or(false);
    if !installer_valid {
        util::download(
            client,
            &url,
            &installer,
            app,
            "loader",
            &format!("{} yükleyicisi", config.loader),
        )
        .await?;
    }

    let profiles = game_dir.join("launcher_profiles.json");
    if !profiles.exists() {
        std::fs::write(
            &profiles,
            r#"{"profiles":{},"settings":{},"version":3}"#,
        )
        .map_err(|e| format!("launcher_profiles.json yazılamadı: {e}"))?;
    }

    util::emit_progress(
        app,
        "loader",
        0,
        0,
        "Mod yükleyici kuruluyor (ilk kurulum birkaç dakika sürebilir)...",
    );
    util::emit_log(
        app,
        format!(
            "[loader] {} {} kurulumu başlatılıyor...",
            config.loader, config.loader_version
        ),
    );

    let output = Command::new(java)
        .arg("-jar")
        .arg(&installer)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .output()
        .await
        .map_err(|e| format!("Mod yükleyici çalıştırılamadı: {e}"))?;

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));

    if !output.status.success() {
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(15);
        return Err(format!(
            "Mod yükleyici kurulumu başarısız oldu. Son çıktı:\n{}",
            lines[start..].join("\n")
        ));
    }

    util::emit_log(app, format!("[loader] {} kurulumu tamamlandı.", config.loader));
    let installed = find_loader_version(game_dir, config).ok_or_else(|| {
        "Kurulum tamamlandı ancak yükleyici sürümü bulunamadı. Ayarlardaki sürüm numarasını kontrol et."
            .to_string()
    })?;
    if !loader_install_complete(game_dir, config, &installed) {
        // Yükleyici başarıyla çalıştığını bildirmesine rağmen üretilen
        // çekirdek jar'lar eksikse yarım kurulumu temizle; sonraki
        // denemede baştan kurulum yapılır.
        let _ = std::fs::remove_dir_all(game_dir.join("versions").join(&installed));
        return Err(
            "Mod yükleyici kurulumu yarım tamamlandı (çekirdek dosyalar eksik). Lütfen tekrar Oyna'ya bas; kurulum baştan yapılacak."
                .to_string(),
        );
    }
    Ok(installed)
}

fn resolve_version(game_dir: &Path, id: &str, depth: u32) -> Result<ResolvedVersion, String> {
    if depth > 5 {
        return Err("Sürüm devralma zinciri çok derin.".to_string());
    }
    let json_path = game_dir
        .join("versions")
        .join(id)
        .join(format!("{id}.json"));
    let version_json: VersionJson = read_json(&json_path)
        .map_err(|e| format!("Sürüm dosyası okunamadı ({id}): {e}"))?;

    let mut libraries = Vec::new();
    let mut arguments = Arguments::default();
    let mut minecraft_arguments = None;
    let mut asset_index = None;
    let mut main_class = None;
    let mut logging = None;
    let mut parent_jar: Option<PathBuf> = None;

    if let Some(parent) = &version_json.inherits_from {
        let resolved_parent = resolve_version(game_dir, parent, depth + 1)?;
        libraries = resolved_parent.libraries;
        arguments = resolved_parent.arguments;
        minecraft_arguments = resolved_parent.minecraft_arguments;
        asset_index = Some(resolved_parent.asset_index);
        main_class = Some(resolved_parent.main_class);
        logging = resolved_parent.logging;
        parent_jar = Some(resolved_parent.client_jar);
    }

    merge_libraries(&mut libraries, version_json.libraries);
    if let Some(child_arguments) = version_json.arguments {
        arguments.game.extend(child_arguments.game);
        arguments.jvm.extend(child_arguments.jvm);
    }
    if let Some(value) = version_json.minecraft_arguments {
        minecraft_arguments = Some(value);
    }
    if let Some(value) = version_json.asset_index {
        asset_index = Some(value);
    }
    if let Some(value) = version_json.main_class {
        main_class = Some(value);
    }
    if let Some(value) = version_json.logging.and_then(|logging| logging.client) {
        logging = Some(value);
    }

    let asset_index =
        asset_index.ok_or_else(|| format!("{id} için varlık indeksi bulunamadı."))?;
    let main_class = main_class.ok_or_else(|| format!("{id} için ana sınıf bulunamadı."))?;
    let client_jar_id = id.to_string();
    let client_jar = game_dir
        .join("versions")
        .join(&client_jar_id)
        .join(format!("{client_jar_id}.jar"));

    // Forge/NeoForge sürümlerinde kendi client jar'ı üretilmez. Resmi launcher
    // davranışında olduğu gibi temel sürümün vanilla jar'ı bu sürümün adıyla
    // kopyalanır; FML `ignoreList` sayesinde bu girdiyi yok sayıp gerçek
    // (patched) client'ı kütüphanelerden yükler.
    if version_json.inherits_from.is_some() && !client_jar.exists() {
        if let Some(source) = parent_jar {
            if source.exists() {
                if let Some(parent) = client_jar.parent() {
                    util::ensure_dir(parent)?;
                }
                std::fs::copy(&source, &client_jar).map_err(|e| {
                    format!(
                        "Sürüm jar'ı oluşturulamadı ({} -> {}): {e}",
                        source.display(),
                        client_jar.display()
                    )
                })?;
            }
        }
    }

    Ok(ResolvedVersion {
        id: id.to_string(),
        main_class,
        libraries,
        arguments,
        minecraft_arguments,
        asset_index,
        client_jar,
        logging,
    })
}

async fn ensure_libraries(
    app: &AppHandle,
    client: &reqwest::Client,
    game_dir: &Path,
    version: &ResolvedVersion,
) -> Result<(), String> {
    let libraries_dir = game_dir.join("libraries");
    let features = HashMap::new();
    let mut missing: Vec<(PathBuf, String, String)> = Vec::new();
    // Var olup boyutu/hash'i tutmadığı için silinip yeniden indirilecek dosyalar.
    let mut repaired: usize = 0;
    let mut seen: HashSet<String> = HashSet::new();
    let mut native_seen: HashSet<String> = HashSet::new();
    let mut native_jars: Vec<PathBuf> = Vec::new();

    for lib in &version.libraries {
        if !rules_allow(&lib.rules, &features) {
            continue;
        }

        // Native kütüphaneler iki biçimde gelebilir:
        // 1) `natives` map'i + downloads.classifiers (eski stil)
        // 2) name içinde 4. parça olarak classifier (1.19+ LWJGL)
        let classifier = native_classifier(lib);
        let classifier_in_name = lib
            .name
            .split(':')
            .nth(3)
            .map(|value| value.contains("natives"))
            .unwrap_or(false);

        let native_artifact = match classifier.as_deref() {
            Some(value) => resolve_artifact(lib, Some(value)),
            None if classifier_in_name => resolve_artifact(lib, None),
            None => None,
        };

        if let Some(artifact) = native_artifact {
            let dest = libraries_dir.join(&artifact.rel);
            let native_key = dest.to_string_lossy().to_string();
            if native_seen.insert(native_key.clone()) {
                if !artifact_file_valid(&dest, &artifact.sha1, artifact.size).await {
                    if dest.exists() {
                        let _ = std::fs::remove_file(&dest);
                        repaired += 1;
                    }
                    missing.push((
                        dest.clone(),
                        artifact.url.clone(),
                        format!("{} (native)", lib.name),
                    ));
                }
                native_jars.push(dest);
            }
        }

        if !is_native_only(lib) {
            if let Some(artifact) = resolve_artifact(lib, None) {
                let dest = libraries_dir.join(&artifact.rel);
                let key = dest.to_string_lossy().to_string();
                if seen.insert(key)
                    && !artifact_file_valid(&dest, &artifact.sha1, artifact.size).await
                {
                    if dest.exists() {
                        let _ = std::fs::remove_file(&dest);
                        repaired += 1;
                    }
                    missing.push((dest, artifact.url.clone(), lib.name.clone()));
                }
            }
        }
    }

    let total = missing.len();
    if total > 0 {
        util::emit_log(app, format!("[libs] {total} kütüphane indirilecek."));
    }
    if repaired > 0 {
        util::emit_log(
            app,
            format!("[libs] {repaired} bozuk/eksik kütüphane onarılıyor (yeniden indiriliyor)."),
        );
    }
    for (index, (dest, url, label)) in missing.into_iter().enumerate() {
        let short = label.split(':').take(2).collect::<Vec<_>>().join(":");
        util::emit_progress(
            app,
            "libraries",
            index as u64,
            total as u64,
            format!("Kütüphane: {short}"),
        );
        util::download(client, &url, &dest, app, "libraries", &format!("Kütüphane: {short}"))
            .await?;
    }
    util::emit_progress(
        app,
        "libraries",
        total as u64,
        total as u64,
        "Kütüphaneler hazır.",
    );

    let natives_dir = game_dir.join("natives").join(&version.id);
    if natives_dir.exists() {
        let _ = std::fs::remove_dir_all(&natives_dir);
    }
    util::ensure_dir(&natives_dir)?;
    for jar in native_jars {
        if jar.exists() {
            util::extract_zip(&jar, &natives_dir).await?;
        }
    }

    Ok(())
}

async fn ensure_assets(
    app: &AppHandle,
    client: &reqwest::Client,
    game_dir: &Path,
    index: &AssetIndexRef,
) -> Result<(), String> {
    if index.id.is_empty() || index.url.is_empty() {
        return Err("Varlık indeksi bilgisi eksik.".to_string());
    }
    let assets_dir = game_dir.join("assets");
    let indexes_dir = assets_dir.join("indexes");
    util::ensure_dir(&indexes_dir)?;
    let index_path = indexes_dir.join(format!("{}.json", index.id));

    let cached_index = std::fs::read_to_string(&index_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(|value| value.get("objects").and_then(|item| item.as_object()).is_some());

    let data = match cached_index {
        Some(value) => value,
        None => {
            if index_path.exists() {
                let _ = std::fs::remove_file(&index_path);
            }
            util::download(
                client,
                &index.url,
                &index_path,
                app,
                "assets",
                "Varlık indeksi",
            )
            .await?;
            let value: Value = read_json(&index_path)?;
            if value.get("objects").and_then(|item| item.as_object()).is_none() {
                return Err("Varlık indeksi geçersiz.".to_string());
            }
            value
        }
    };
    let Some(objects) = data.get("objects").and_then(|value| value.as_object()) else {
        return Err("Varlık indeksi geçersiz.".to_string());
    };

    let mut missing: Vec<(String, u64)> = Vec::new();
    let mut hashes: HashSet<String> = HashSet::new();
    for object in objects.values() {
        let Some(hash) = object.get("hash").and_then(|value| value.as_str()) else {
            continue;
        };
        if hash.len() < 2 || !hashes.insert(hash.to_string()) {
            continue;
        }
        let size = object.get("size").and_then(|value| value.as_u64()).unwrap_or(0);
        let dest = assets_dir
            .join("objects")
            .join(&hash[..2])
            .join(hash);
        let needs_download = if !dest.exists() {
            true
        } else if size > 0
            && std::fs::metadata(&dest)
                .map(|meta| meta.len() != size)
                .unwrap_or(true)
        {
            true
        } else {
            util::sha1_file(&dest)
                .await
                .map(|actual| !actual.eq_ignore_ascii_case(hash))
                .unwrap_or(true)
        };
        if needs_download {
            if dest.exists() {
                let _ = std::fs::remove_file(&dest);
            }
            missing.push((hash.to_string(), size));
        }
    }

    let total = missing.len() as u64;
    if total > 0 {
        util::emit_log(app, format!("[assets] {total} varlık indirilecek."));
    }
    util::emit_progress(app, "assets", 0, total, "Varlıklar kontrol ediliyor...");

    let objects_dir = assets_dir.join("objects");
    let done = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let results: Vec<Result<(), String>> = stream::iter(missing.into_iter().map(|(hash, _size)| {
        let client = client.clone();
        let app = app.clone();
        let objects_dir = objects_dir.clone();
        let done = done.clone();
        async move {
            let dest = objects_dir.join(&hash[..2]).join(&hash);
            let url = format!(
                "https://resources.download.minecraft.net/{}/{}",
                &hash[..2],
                hash
            );
            util::download_quiet(&client, &url, &dest).await?;
            let completed = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if completed % 25 == 0 || completed == total {
                util::emit_progress(
                    &app,
                    "assets",
                    completed,
                    total,
                    format!("Varlıklar ({completed}/{total})"),
                );
            }
            Ok(())
        }
    }))
    .buffer_unordered(16)
    .collect()
    .await;

    for result in results {
        result?;
    }
    if total == 0 {
        util::emit_progress(app, "assets", 0, 0, "Varlıklar hazır.");
    }
    Ok(())
}

async fn ensure_logging(
    app: &AppHandle,
    client: &reqwest::Client,
    game_dir: &Path,
    logging: &Option<LoggingClient>,
) -> Result<Option<PathBuf>, String> {
    let Some(logging) = logging else {
        return Ok(None);
    };
    let Some(file) = &logging.file else {
        return Ok(None);
    };
    if file.url.is_empty() {
        return Ok(None);
    }

    let name = if file.id.trim().is_empty() {
        "client-log4j.xml".to_string()
    } else {
        file.id.trim().to_string()
    };
    let dest = game_dir.join("assets").join("log_configs").join(&name);
    let sha1 = file.sha1.trim();

    let hash_ok = if dest.exists() && !sha1.is_empty() {
        util::sha1_file(&dest)
            .await
            .map(|actual| actual.eq_ignore_ascii_case(sha1))
            .unwrap_or(false)
    } else {
        dest.exists()
    };

    if !hash_ok {
        if dest.exists() {
            let _ = std::fs::remove_file(&dest);
        }
        util::download(
            client,
            &file.url,
            &dest,
            app,
            "stage",
            "Oyun log ayarları indiriliyor",
        )
        .await?;
        if !sha1.is_empty() {
            let actual = util::sha1_file(&dest).await?;
            if !actual.eq_ignore_ascii_case(sha1) {
                let _ = std::fs::remove_file(&dest);
                return Err("Oyun log ayarları doğrulanamadı (SHA1 uyuşmuyor).".to_string());
            }
        }
    }

    Ok(Some(dest))
}

fn substitute(template: &str, values: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let key = &after[..end];
            if let Some(value) = values.get(key) {
                out.push_str(value);
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn build_classpath(game_dir: &Path, version: &ResolvedVersion) -> Result<String, String> {
    let features = HashMap::new();
    let mut entries: Vec<PathBuf> = Vec::new();

    for lib in &version.libraries {
        if !rules_allow(&lib.rules, &features) {
            continue;
        }
        if is_native_only(lib) {
            continue;
        }
        if lib
            .name
            .split(':')
            .nth(3)
            .map(|classifier| classifier.contains("natives"))
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(artifact) = resolve_artifact(lib, None) {
            entries.push(game_dir.join("libraries").join(artifact.rel));
        }
    }
    entries.push(version.client_jar.clone());

    if let Some(missing) = entries.iter().find(|path| !path.exists()) {
        return Err(format!(
            "Kütüphane dosyası eksik: {}",
            missing.display()
        ));
    }

    Ok(entries
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(classpath_separator()))
}

fn build_launch_arguments(
    game_dir: &Path,
    version: &ResolvedVersion,
    account: &Account,
    config: &LauncherConfig,
    logging_path: Option<&Path>,
    server_override: Option<&str>,
) -> Result<(Vec<String>, PathBuf), String> {
    let classpath = build_classpath(game_dir, version)?;
    let natives_dir = game_dir.join("natives").join(&version.id);
    let assets_dir = game_dir.join("assets");
    let libraries_dir = game_dir.join("libraries");
    let user_type = if account.kind == "microsoft" {
        "msa"
    } else {
        "legacy"
    };
    let client_id = if config.microsoft_client_id.trim().is_empty() {
        "0"
    } else {
        config.microsoft_client_id.trim()
    };
    let uuid = account.uuid.replace('-', "");

    let mut values: HashMap<String, String> = HashMap::new();
    let mut set = |key: &str, value: &str| {
        values.insert(key.to_string(), value.to_string());
    };
    set("auth_player_name", &account.username);
    set("version_name", &version.id);
    set("game_directory", &game_dir.to_string_lossy());
    set("assets_root", &assets_dir.to_string_lossy());
    set("assets_index_name", &version.asset_index.id);
    set("auth_uuid", &uuid);
    set("auth_access_token", &account.access_token);
    set("clientid", client_id);
    set("auth_xuid", account.xuid.as_deref().unwrap_or("0"));
    set("user_type", user_type);
    set("version_type", "release");
    set("natives_directory", &natives_dir.to_string_lossy());
    set("launcher_name", &config.launcher_name);
    set("launcher_version", env!("CARGO_PKG_VERSION"));
    set("classpath", &classpath);
    set("classpath_separator", classpath_separator());
    set("library_directory", &libraries_dir.to_string_lossy());
    set("resolution_width", "1280");
    set("resolution_height", "720");
    set("user_properties", "{}");
    set("quickPlayPath", "");
    set("game_assets", "");
    if let Some(path) = logging_path {
        set("path", &path.to_string_lossy());
    }

    let features = HashMap::new();
    let jvm_templates = evaluate_arguments(&version.arguments.jvm, &features);

    let mut args: Vec<String> = vec![
        format!("-Xmx{}M", config.ram_mb.max(1024)),
        format!("-Xms{}M", (config.ram_mb / 2).clamp(512, 2048)),
    ];
    let mut has_classpath = false;
    let mut has_natives = false;
    for template in jvm_templates {
        let rendered = substitute(&template, &values);
        if rendered.is_empty() {
            continue;
        }
        if rendered == "-cp" || rendered == "-classpath" {
            has_classpath = true;
        }
        if rendered.starts_with("-Djava.library.path=") {
            has_natives = true;
        }
        args.push(rendered);
    }
    if let Some(logging) = &version.logging {
        if logging_path.is_some() && !logging.argument.trim().is_empty() {
            args.push(substitute(&logging.argument, &values));
        }
    }
    if !has_classpath {
        args.push("-cp".to_string());
        args.push(classpath);
    }
    if !has_natives {
        args.push(format!("-Djava.library.path={}", natives_dir.display()));
    }
    args.push(version.main_class.clone());

    let game_templates: Vec<String> = if version.arguments.game.is_empty() {
        version
            .minecraft_arguments
            .as_deref()
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_string)
            .collect()
    } else {
        evaluate_arguments(&version.arguments.game, &features)
    };
    for template in game_templates {
        let rendered = substitute(&template, &values);
        if !rendered.is_empty() {
            args.push(rendered);
        }
    }

    let server = server_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| config.server_address.trim());
    if !server.is_empty() {
        args.push("--quickPlayMultiplayer".to_string());
        args.push(server.to_string());
    }

    Ok((args, game_dir.to_path_buf()))
}

async fn pipe_output<R: AsyncRead + Unpin + Send + 'static>(reader: R, app: AppHandle) {
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let _ = app.emit("game-log", line);
    }
}

pub async fn launch(
    app: &AppHandle,
    client: &reqwest::Client,
    slot: &GameSlot,
    server_override: Option<&str>,
) -> Result<(), String> {
    {
        let mut guard = slot
            .lock()
            .map_err(|_| "Oyun durumu kilidi alınamadı.".to_string())?;
        if let Some(child) = guard.as_mut() {
            if child
                .try_wait()
                .map_err(|e| format!("Oyun durumu okunamadı: {e}"))?
                .is_none()
            {
                return Err("Oyun zaten çalışıyor.".to_string());
            }
            *guard = None;
        }
    }

    let config = config::load_config()?;
    let mut account = accounts::load_current()?
        .ok_or_else(|| "Önce bir hesapla giriş yapmalısın.".to_string())?;
    let game_dir = config::game_dir(&config)?;
    let game_dir = game_dir.as_path();

    auth::ensure_valid_account(app, client, &config, &mut account).await?;

    util::emit_progress(app, "stage", 0, 0, "Java kontrol ediliyor...");
    let java = java::ensure_java(app, client, &config).await?;

    util::emit_progress(app, "stage", 0, 0, "Minecraft dosyaları kontrol ediliyor...");
    ensure_vanilla(app, client, &config, game_dir).await?;

    util::emit_progress(app, "stage", 0, 0, "Mod yükleyici kontrol ediliyor...");
    let loader_version = ensure_loader(app, client, &config, game_dir, &java).await?;
    util::emit_log(app, format!("[launch] Sürüm: {loader_version}"));

    let version = resolve_version(game_dir, &loader_version, 0)?;

    ensure_libraries(app, client, game_dir, &version).await?;
    ensure_assets(app, client, game_dir, &version.asset_index).await?;
    let logging = ensure_logging(app, client, game_dir, &version.logging).await?;

    if !config.modpack_url.trim().is_empty() {
        match modpack::sync(app, client, &config, game_dir).await {
            Ok(result) => util::emit_log(
                app,
                format!(
                    "[modpack] {} mod kontrol edildi ({} indirildi, {} güncel).",
                    result.total, result.downloaded, result.skipped
                ),
            ),
            Err(error) => {
                util::emit_log(
                    app,
                    format!("[modpack] Eşitleme başarısız, mevcut dosyalarla devam ediliyor: {error}"),
                );
            }
        }
    }

    let (args, work_dir) = build_launch_arguments(
        game_dir,
        &version,
        &account,
        &config,
        logging.as_deref(),
        server_override,
    )?;

    util::emit_progress(app, "stage", 0, 0, "Oyun başlatılıyor...");
    let mut command = Command::new(&java);
    command
        .args(&args)
        .current_dir(&work_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    command.creation_flags(0x08000000);

    let mut child = command
        .spawn()
        .map_err(|e| format!("Oyun başlatılamadı: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    {
        let mut guard = slot
            .lock()
            .map_err(|_| "Oyun durumu kilidi alınamadı.".to_string())?;
        *guard = Some(child);
    }

    let _ = app.emit("game-started", ());
    util::emit_log(
        app,
        format!("[launch] Oyun başlatıldı. Java: {}", java.display()),
    );

    if let Some(stdout) = stdout {
        let app = app.clone();
        tokio::spawn(pipe_output(stdout, app));
    }
    if let Some(stderr) = stderr {
        let app = app.clone();
        tokio::spawn(pipe_output(stderr, app));
    }

    let slot = slot.clone();
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let mut guard = match slot.lock() {
                Ok(guard) => guard,
                Err(_) => break,
            };
            let exit_code = match guard.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => Some(status.code()),
                    Ok(None) => None,
                    Err(_) => Some(None),
                },
                None => break,
            };
            if let Some(code) = exit_code {
                *guard = None;
                drop(guard);
                let _ = app.emit("game-exited", serde_json::json!({ "code": code }));
                break;
            }
        }
    });

    Ok(())
}
