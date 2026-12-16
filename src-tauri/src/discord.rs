use std::io::Write;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct DiscordState(pub Mutex<Option<Connection>>);

pub struct Connection {
    writer: Box<dyn Write + Send>,
}

fn connect_ipc() -> Option<Box<dyn Write + Send>> {
    #[cfg(windows)]
    {
        for index in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{index}");
            if let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
            {
                return Some(Box::new(file));
            }
        }
        None
    }
    #[cfg(unix)]
    {
        for index in 0..10 {
            let path = format!("/tmp/discord-ipc-{index}");
            let candidate = std::env::var_os("XDG_RUNTIME_DIR")
                .map(|dir| std::path::PathBuf::from(dir).join(format!("discord-ipc-{index}")))
                .unwrap_or_else(|| std::path::PathBuf::from(&path));
            if let Ok(stream) = std::os::unix::net::UnixStream::connect(candidate) {
                return Some(Box::new(stream));
            }
        }
        None
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

fn send_frame(writer: &mut (dyn Write + Send), opcode: u32, payload: &serde_json::Value) -> Result<(), String> {
    let body = serde_json::to_vec(payload).map_err(|e| format!("Discord yükü hazırlanamadı: {e}"))?;
    writer
        .write_all(&opcode.to_le_bytes())
        .map_err(|e| format!("Discord bağlantısı yazılamadı: {e}"))?;
    writer
        .write_all(&(body.len() as u32).to_le_bytes())
        .map_err(|e| format!("Discord bağlantısı yazılamadı: {e}"))?;
    writer
        .write_all(&body)
        .map_err(|e| format!("Discord bağlantısı yazılamadı: {e}"))?;
    writer.flush().map_err(|e| format!("Discord bağlantısı yazılamadı: {e}"))
}

fn valid_client_id(client_id: &str) -> bool {
    let trimmed = client_id.trim();
    !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit())
}

pub fn set_activity(
    state: &DiscordState,
    client_id: &str,
    details: &str,
    state_text: &str,
) -> Result<bool, String> {
    let client_id = client_id.trim();
    if !valid_client_id(client_id) {
        return Ok(false);
    }
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "Discord durumu kilidi alınamadı.".to_string())?;
    if guard.is_none() {
        let Some(mut writer) = connect_ipc() else {
            return Ok(false);
        };
        send_frame(
            writer.as_mut(),
            0,
            &serde_json::json!({ "v": 1, "client_id": client_id }),
        )?;
        *guard = Some(Connection { writer });
    }
    let Some(connection) = guard.as_mut() else {
        return Ok(false);
    };
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let nonce = uuid::Uuid::new_v4().to_string();
    let payload = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": {
                "details": details,
                "state": state_text,
                "timestamps": { "start": start },
                "assets": { "large_text": "Ply Launcher" }
            }
        },
        "nonce": nonce
    });
    if let Err(error) = send_frame(connection.writer.as_mut(), 1, &payload) {
        *guard = None;
        return Err(error);
    }
    Ok(true)
}

pub fn clear(state: &DiscordState) -> Result<(), String> {
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "Discord durumu kilidi alınamadı.".to_string())?;
    if let Some(connection) = guard.as_mut() {
        let payload = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": null },
            "nonce": uuid::Uuid::new_v4().to_string()
        });
        let _ = send_frame(connection.writer.as_mut(), 1, &payload);
    }
    *guard = None;
    Ok(())
}
