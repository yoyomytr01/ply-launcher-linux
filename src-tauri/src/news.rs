use serde::Serialize;
use serde_json::Value;

use crate::config::LauncherConfig;

#[derive(Serialize, Clone)]
pub struct NewsItem {
    pub title: String,
    pub body: String,
    pub date: String,
    pub tag: String,
    pub url: Option<String>,
    pub image: Option<String>,
}

#[derive(Serialize)]
pub struct NewsFeed {
    pub items: Vec<NewsItem>,
    pub source: String,
}

#[derive(Serialize)]
pub struct ServerStatus {
    pub online: bool,
    pub players_online: u32,
    pub players_max: u32,
    pub version: String,
    pub motd: String,
    pub icon: Option<String>,
    pub address: String,
}

fn text_field(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = value.get(*key).and_then(|field| field.as_str()) {
            let text = text.trim();
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
    }
    None
}

fn parse_news_item(value: &Value) -> Option<NewsItem> {
    let title = text_field(value, &["title", "baslik", "heading"])?;
    let body = text_field(value, &["body", "content", "summary", "message", "aciklama"])
        .unwrap_or_default();
    let date = text_field(value, &["date", "published_at", "publishedAt", "tarih"])
        .unwrap_or_default();
    let tag = text_field(value, &["tag", "category", "type", "kategori"])
        .unwrap_or_else(|| "Duyuru".to_string());
    let url = text_field(value, &["url", "link"]);
    let image = text_field(value, &["image", "thumbnail", "icon"]);

    Some(NewsItem {
        title,
        body,
        date,
        tag,
        url,
        image,
    })
}

fn local_news(config: &LauncherConfig) -> Vec<NewsItem> {
    vec![
        NewsItem {
            title: "Ply Launcher v0.1.4 yayında".to_string(),
            body: "Modrinth entegrasyonu ile mod ve mod paketi arayabilir, tek tıkla kurabilirsin. Modlar sekmesinden yüklü modlarını aç/kapat, güncelle veya kaldır. Ayrıca sunucu listesi, skin yöneticisi, Discord Rich Presence, yedekleme, ekran görüntüsü galerisi, TR/EN dil desteği, temalar, sistem tepsisi ve beta güncelleme kanalı eklendi."
                .to_string(),
            date: "2026-12-16".to_string(),
            tag: "Güncelleme".to_string(),
            url: None,
            image: None,
        },
        NewsItem {
            title: "Mod paketi eşitleme".to_string(),
            body: format!(
                "Mod Paketi sekmesindeki Eşitle butonuyla sunucudaki modları otomatik indirebilirsin. Sunucu: {}",
                config.server_address
            ),
            date: "2026-12-16".to_string(),
            tag: "Rehber".to_string(),
            url: None,
            image: None,
        },
        NewsItem {
            title: "Beta güncelleme kanalı".to_string(),
            body: "Ayarlar > Görünüm & Güncelleme bölümünden güncelleme kanalını Beta yaparak en yeni test sürümlerini alabilirsin. Kararlı kanalda kalarak yalnızca denenmiş sürümleri almayı seçebilirsin."
                .to_string(),
            date: "2026-12-16".to_string(),
            tag: "Launcher".to_string(),
            url: None,
            image: None,
        },
        NewsItem {
            title: "Ply Launcher'a hoş geldin!".to_string(),
            body: format!(
                "{} sunucusuna katılmaya hazırsın. OYNA butonuna basarak başla; dünyalarını Yedekleme kartından güvenceye alabilirsin.",
                config.server_address
            ),
            date: "2026-12-11".to_string(),
            tag: "Sunucu".to_string(),
            url: None,
            image: None,
        },
    ]
}

pub async fn fetch_news(client: &reqwest::Client, config: &LauncherConfig) -> NewsFeed {
    let url = config.news_url.trim();
    if url.is_empty() {
        return NewsFeed {
            items: local_news(config),
            source: "local".to_string(),
        };
    }

    let remote = async {
        let response = client.get(url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json::<Value>().await.ok()
    }
    .await;

    let Some(value) = remote else {
        return NewsFeed {
            items: local_news(config),
            source: "local".to_string(),
        };
    };

    let array = value
        .as_array()
        .cloned()
        .or_else(|| value.get("items").and_then(|items| items.as_array()).cloned())
        .or_else(|| value.get("news").and_then(|items| items.as_array()).cloned())
        .or_else(|| {
            value
                .get("announcements")
                .and_then(|items| items.as_array())
                .cloned()
        });

    let items: Vec<NewsItem> = array
        .unwrap_or_default()
        .iter()
        .filter_map(parse_news_item)
        .collect();

    if items.is_empty() {
        return NewsFeed {
            items: local_news(config),
            source: "local".to_string(),
        };
    }

    NewsFeed {
        items,
        source: "remote".to_string(),
    }
}

fn parse_motd(value: &Value) -> String {
    if let Some(clean) = value
        .get("motd")
        .and_then(|motd| motd.get("clean"))
        .and_then(|clean| clean.as_array())
    {
        let lines: Vec<String> = clean
            .iter()
            .filter_map(|line| line.as_str())
            .map(str::to_string)
            .collect();
        if !lines.is_empty() {
            return lines.join("\n");
        }
    }
    if let Some(motd) = value.get("motd").and_then(|motd| motd.as_str()) {
        return motd.to_string();
    }
    String::new()
}

pub async fn fetch_server_status(
    client: &reqwest::Client,
    config: &LauncherConfig,
) -> Result<ServerStatus, String> {
    let address = config.server_address.trim();
    if address.is_empty() {
        return Err("Sunucu adresi ayarlanmamış.".to_string());
    }
    let base = if config.server_status_url.trim().is_empty() {
        "https://api.mcsrvstat.us/3/"
    } else {
        config.server_status_url.trim()
    };
    let url = format!("{}/{}", base.trim_end_matches('/'), address);

    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Sunucu durumu alınamadı: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Sunucu durumu alınamadı: HTTP {status}"));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|e| format!("Sunucu durumu çözümlenemedi: {e}"))?;

    let online = value
        .get("online")
        .and_then(|online| online.as_bool())
        .unwrap_or(false);
    let players = value.get("players");
    let players_online = players
        .and_then(|p| p.get("online"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let players_max = players
        .and_then(|p| p.get("max"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let motd = parse_motd(&value);
    let icon = value
        .get("icon")
        .and_then(|icon| icon.as_str())
        .filter(|icon| !icon.is_empty())
        .map(|icon| {
            if icon.starts_with("data:") {
                icon.to_string()
            } else {
                format!("data:image/png;base64,{icon}")
            }
        });

    Ok(ServerStatus {
        online,
        players_online,
        players_max,
        version,
        motd,
        icon,
        address: address.to_string(),
    })
}
