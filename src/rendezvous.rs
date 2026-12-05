use crate::transport::NetworkMode;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const DEFAULT_CODE_BASE_URL: &str = "https://code.showscreen.org";

#[derive(Debug, Clone)]
pub struct ShortCode {
    pub code: String,
    pub formatted: String,
    pub expires_at: Instant,
    pub delete_token: String,
    pub base_url: String,
}

impl ShortCode {
    pub fn remaining_secs(&self) -> u64 {
        self.expires_at
            .saturating_duration_since(Instant::now())
            .as_secs()
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

#[derive(Debug, Serialize)]
struct CreateRoomReq<'a> {
    invite: &'a str,
}

#[derive(Debug, Deserialize)]
struct CreateRoomResp {
    code: String,
    formatted: String,
    expires_in: u64,
    #[serde(default)]
    delete_token: String,
}

#[derive(Debug, Deserialize)]
struct ClaimRoomResp {
    invite: String,
}

#[derive(Debug, Deserialize)]
struct ErrorResp {
    error: String,
}

/// Returns the configured rendezvous base URL, or `None` when disabled via
/// `SHOWSCREEN_CODE_URL=off` / `none` / `0`.
pub fn code_base_url() -> Option<String> {
    match std::env::var("SHOWSCREEN_CODE_URL") {
        Ok(v) => {
            let trimmed = v.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("none")
                || trimmed == "0"
            {
                None
            } else {
                Some(trimmed.trim_end_matches('/').to_string())
            }
        }
        Err(_) => Some(DEFAULT_CODE_BASE_URL.to_string()),
    }
}

/// Parses a 6-digit phone code, allowing optional spaces or hyphens (e.g. `482 917` or `482-917`).
pub fn parse_short_code(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 12 {
        return None;
    }
    let mut digits = String::with_capacity(6);
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if ch == ' ' || ch == '-' {
            continue;
        } else {
            return None;
        }
    }
    if digits.len() == 6 {
        Some(digits)
    } else {
        None
    }
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent(concat!("ShowScreen/", env!("SHOWSCREEN_BUILD_VERSION")))
        .build()
        .context("build rendezvous HTTP client")
}

pub async fn register_short_code(base_url: &str, invite: &str) -> Result<ShortCode> {
    let base = base_url.trim_end_matches('/');
    let resp = http_client()?
        .post(format!("{base}/v1/rooms"))
        .json(&CreateRoomReq { invite })
        .send()
        .await
        .context("reach short-code service")?;

    let status = resp.status();
    if !status.is_success() {
        let msg = resp
            .json::<ErrorResp>()
            .await
            .map(|e| e.error)
            .unwrap_or_else(|_| format!("HTTP {}", status.as_u16()));
        bail!("short-code service rejected ticket: {msg}");
    }

    let body: CreateRoomResp = resp.json().await.context("parse short-code response")?;
    Ok(ShortCode {
        code: body.code,
        formatted: body.formatted,
        expires_at: Instant::now() + Duration::from_secs(body.expires_in),
        delete_token: body.delete_token,
        base_url: base.to_string(),
    })
}

pub async fn resolve_short_code(base_url: &str, digits: &str) -> Result<String> {
    let base = base_url.trim_end_matches('/');
    let resp = http_client()?
        .get(format!("{base}/v1/rooms/{digits}"))
        .send()
        .await
        .context("reach short-code service")?;

    let status = resp.status();
    if !status.is_success() {
        let msg = resp
            .json::<ErrorResp>()
            .await
            .map(|e| e.error)
            .unwrap_or_else(|_| format!("HTTP {}", status.as_u16()));
        bail!("{msg}");
    }

    let body: ClaimRoomResp = resp.json().await.context("parse resolved invite")?;
    if !body.invite.starts_with("SHOW-") {
        bail!("invalid invite ticket returned by short-code service");
    }
    Ok(body.invite)
}

pub async fn revoke_short_code(short: &ShortCode) {
    if short.delete_token.is_empty() || short.is_expired() {
        return;
    }
    let Ok(client) = http_client() else {
        return;
    };
    let _ = client
        .delete(format!("{}/v1/rooms/{}", short.base_url, short.code))
        .header("x-delete-token", &short.delete_token)
        .send()
        .await;
}

/// Resolves either a full `SHOW-...` invite ticket or a 6-digit phone code (`482 917`).
pub async fn resolve_join_input(input: &str, network_mode: &NetworkMode) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Enter a 6-digit code (e.g. 482 917) or paste a SHOW-... invite.");
    }
    if trimmed.starts_with("SHOW-") {
        return Ok(trimmed.to_string());
    }
    if let Some(digits) = parse_short_code(trimmed) {
        if matches!(network_mode, NetworkMode::LanOnly) {
            bail!(
                "6-digit codes need internet. Paste the full SHOW-... invite in --lan-only mode."
            );
        }
        let base = code_base_url()
            .ok_or_else(|| anyhow!("Short-code lookup is disabled (SHOWSCREEN_CODE_URL=off)."))?;
        return resolve_short_code(&base, &digits).await;
    }
    bail!("Enter a 6-digit code (e.g. 482 917) or a full SHOW-... invite.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_six_digit_phone_codes() {
        assert_eq!(parse_short_code("482917").as_deref(), Some("482917"));
        assert_eq!(parse_short_code("482 917").as_deref(), Some("482917"));
        assert_eq!(parse_short_code(" 482-917 ").as_deref(), Some("482917"));
        assert_eq!(parse_short_code("48291"), None);
        assert_eq!(parse_short_code("4829170"), None);
        assert_eq!(parse_short_code("SHOW-abc123"), None);
    }

    #[tokio::test]
    async fn roundtrips_short_code_with_single_use_burn() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stored: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let stored_srv = stored.clone();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let st = stored_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let (status, body) = if req.starts_with("POST /v1/rooms ") {
                        let json_part = req.split("\r\n\r\n").nth(1).unwrap_or("{}");
                        let v: serde_json::Value = serde_json::from_str(json_part).unwrap();
                        *st.lock().unwrap() = v["invite"].as_str().map(str::to_string);
                        (
                            "201 Created",
                            r#"{"code":"482917","formatted":"482 917","expires_in":300,"delete_token":"tok"}"#.to_string(),
                        )
                    } else if req.starts_with("GET /v1/rooms/482917 ") {
                        if let Some(inv) = st.lock().unwrap().take() {
                            ("200 OK", serde_json::json!({"invite": inv}).to_string())
                        } else {
                            (
                                "404 Not Found",
                                r#"{"error":"Code expired or not found."}"#.to_string(),
                            )
                        }
                    } else {
                        ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let base = format!("http://{addr}");
        let invite = "SHOW-TEST-UNIT-TICKET-9876543210";
        let sc = register_short_code(&base, invite).await.unwrap();
        assert_eq!(sc.code, "482917");
        assert_eq!(sc.formatted, "482 917");

        let resolved = resolve_short_code(&base, &sc.code).await.unwrap();
        assert_eq!(resolved, invite);

        // Second lookup must fail because the code is single-use burned.
        assert!(resolve_short_code(&base, &sc.code).await.is_err());
    }
}
