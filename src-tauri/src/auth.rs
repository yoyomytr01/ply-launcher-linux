use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};
use tokio::time::{sleep, Duration};

use crate::accounts::{self, Account};
use crate::config::LauncherConfig;
use crate::util;

const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPE: &str = "XboxLive.signin offline_access";

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct MsToken {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct McLogin {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct XblResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<Xui>,
}

#[derive(Deserialize)]
struct Xui {
    uhs: String,
    #[serde(default)]
    xid: Option<String>,
}

fn oauth_error(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Some(description) = value.get("error_description").and_then(|v| v.as_str()) {
            return description.to_string();
        }
        if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
            return error.to_string();
        }
    }
    "bilinmeyen hata".to_string()
}

fn xsts_error(text: &str) -> String {
    #[derive(Deserialize)]
    struct XErr {
        #[serde(rename = "XErr")]
        code: Option<u64>,
    }
    let code = serde_json::from_str::<XErr>(text).ok().and_then(|e| e.code);
    match code {
        Some(2148916233) => {
            "Bu Microsoft hesabında Xbox profili yok. xbox.com üzerinden bir profil oluştur.".to_string()
        }
        Some(2148916238) => {
            "Bu bir çocuk hesabı. Xbox Live girişi için bir yetişkin onayı gerekiyor.".to_string()
        }
        Some(2148916235) => "Xbox Live bu bölgede kullanılamıyor.".to_string(),
        Some(2148916236) | Some(2148916237) => {
            "Xbox hesabı doğrulanamadı. Microsoft hesabını kontrol et.".to_string()
        }
        other => format!(
            "Xbox Live yetkilendirmesi başarısız ({}).",
            other
                .map(|c| c.to_string())
                .unwrap_or_else(|| "bilinmeyen hata".to_string())
        ),
    }
}

async fn complete_mc_login(
    client: &reqwest::Client,
    ms_access_token: &str,
    refresh_token: Option<String>,
) -> Result<Account, String> {
    // 1) Xbox Live kullanıcı kimlik doğrulaması
    let response = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await
        .map_err(|e| format!("Xbox Live bağlantısı kurulamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Xbox Live girişi başarısız: {}", oauth_error(&text)));
    }
    let xbl: XblResponse =
        serde_json::from_str(&text).map_err(|e| format!("Xbox Live yanıtı çözümlenemedi: {e}"))?;
    let xui = xbl
        .display_claims
        .xui
        .first()
        .ok_or("Xbox Live kullanıcı bilgisi alınamadı.")?;
    let uhs = xui.uhs.clone();
    let xuid = xui.xid.clone().unwrap_or_default();

    // 2) XSTS yetkilendirmesi
    let response = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl.token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await
        .map_err(|e| format!("XSTS bağlantısı kurulamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(xsts_error(&text));
    }
    let xsts: XblResponse =
        serde_json::from_str(&text).map_err(|e| format!("XSTS yanıtı çözümlenemedi: {e}"))?;

    // 3) Minecraft oturumu
    let response = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&json!({
            "identityToken": format!("XBL3.0 x={uhs};{}", xsts.token)
        }))
        .send()
        .await
        .map_err(|e| format!("Minecraft oturumu açılamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Minecraft oturumu açılamadı: {}",
            oauth_error(&text)
        ));
    }
    let login: McLogin =
        serde_json::from_str(&text).map_err(|e| format!("Minecraft yanıtı çözümlenemedi: {e}"))?;

    // 4) Profil
    let response = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&login.access_token)
        .send()
        .await
        .map_err(|e| format!("Minecraft profili alınamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if status.as_u16() == 404 {
        return Err(
            "Bu Microsoft hesabında Minecraft: Java Edition bulunamadı. Oyunu satın aldığından emin ol."
                .to_string(),
        );
    }
    if !status.is_success() {
        return Err(format!("Minecraft profili alınamadı: {}", oauth_error(&text)));
    }
    let profile: Profile =
        serde_json::from_str(&text).map_err(|e| format!("Profil yanıtı çözümlenemedi: {e}"))?;

    Ok(Account {
        kind: "microsoft".to_string(),
        username: profile.name,
        uuid: profile.id,
        access_token: login.access_token,
        refresh_token,
        xuid: Some(xuid),
        expires_at: util::now_secs() + login.expires_in.max(60),
    })
}

pub async fn device_code_login(
    app: &AppHandle,
    client: &reqwest::Client,
    client_id: &str,
    cancelled: &AtomicBool,
) -> Result<Account, String> {
    let response = client
        .post(DEVICE_CODE_URL)
        .form(&[("client_id", client_id), ("scope", SCOPE)])
        .send()
        .await
        .map_err(|e| format!("Microsoft'a bağlanılamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Microsoft cihaz kodu alınamadı: {}",
            oauth_error(&text)
        ));
    }
    let device: DeviceCode =
        serde_json::from_str(&text).map_err(|e| format!("Cihaz kodu yanıtı çözümlenemedi: {e}"))?;

    let _ = app.emit(
        "ms-device-code",
        json!({
            "user_code": device.user_code,
            "verification_uri": device.verification_uri,
            "message": device.message,
            "expires_in": device.expires_in
        }),
    );

    let mut interval = device.interval.max(2);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(device.expires_in.max(60));

    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("Microsoft giriş süresi doldu. Lütfen tekrar dene.".to_string());
        }
        let wait_until = tokio::time::Instant::now() + Duration::from_secs(interval);
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return Err("Giriş iptal edildi.".to_string());
            }
            if tokio::time::Instant::now() >= wait_until {
                break;
            }
            sleep(Duration::from_millis(250)).await;
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err("Giriş iptal edildi.".to_string());
        }

        let response = client
            .post(TOKEN_URL)
            .form(&[
                ("client_id", client_id),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", &device.device_code),
            ])
            .send()
            .await
            .map_err(|e| format!("Microsoft'a bağlanılamadı: {e}"))?;

        let status = response.status();
        let text = response.text().await.unwrap_or_default();

        if status.is_success() {
            let token: MsToken = serde_json::from_str(&text)
                .map_err(|e| format!("Microsoft yanıtı çözümlenemedi: {e}"))?;
            return complete_mc_login(client, &token.access_token, token.refresh_token).await;
        }

        let error = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
            .unwrap_or_default();

        match error.as_str() {
            "authorization_pending" => continue,
            "slow_down" => {
                interval += 5;
                continue;
            }
            "expired_token" => {
                return Err("Microsoft giriş süresi doldu. Lütfen tekrar dene.".to_string())
            }
            "authorization_declined" => return Err("Microsoft girişi reddedildi.".to_string()),
            _ => return Err(format!("Microsoft giriş hatası: {}", oauth_error(&text))),
        }
    }
}

pub async fn refresh_ms(
    client: &reqwest::Client,
    client_id: &str,
    account: &mut Account,
) -> Result<(), String> {
    let refresh_token = account
        .refresh_token
        .clone()
        .ok_or("Yenileme anahtarı bulunamadı. Lütfen tekrar giriş yap.")?;

    let response = client
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh_token),
            ("scope", SCOPE),
        ])
        .send()
        .await
        .map_err(|e| format!("Microsoft'a bağlanılamadı: {e}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Microsoft oturumu yenilenemedi ({}). Lütfen tekrar giriş yap.",
            oauth_error(&text)
        ));
    }
    let token: MsToken =
        serde_json::from_str(&text).map_err(|e| format!("Microsoft yanıtı çözümlenemedi: {e}"))?;

    let new_account = complete_mc_login(
        client,
        &token.access_token,
        token.refresh_token.or(Some(refresh_token)),
    )
    .await?;
    *account = new_account;
    Ok(())
}

pub async fn ensure_valid_account(
    app: &AppHandle,
    client: &reqwest::Client,
    config: &LauncherConfig,
    account: &mut Account,
) -> Result<(), String> {
    if account.kind != "microsoft" {
        return Ok(());
    }
    if account.expires_at > util::now_secs() + 120 {
        return Ok(());
    }
    if config.microsoft_client_id.trim().is_empty() {
        return Err("Microsoft Client ID tanımlı değil. Ayarları kontrol et.".to_string());
    }
    util::emit_log(app, "[auth] Microsoft oturumu yenileniyor...");
    refresh_ms(client, config.microsoft_client_id.trim(), account).await?;
    accounts::save_current(account)?;
    util::emit_log(app, "[auth] Microsoft oturumu yenilendi.");
    Ok(())
}
