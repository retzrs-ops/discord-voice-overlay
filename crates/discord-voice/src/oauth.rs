//! 認可コードとトークンの交換、トークンの更新（DiscordのOAuth2）。通信は同期で行う。

use serde::Deserialize;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Error;

const TOKEN_URL: &str = "https://discord.com/api/oauth2/token";
/// 利用者がDiscordアプリのRedirectsに登録する値と同じにする
pub const REDIRECT_URI: &str = "http://127.0.0.1";

#[derive(Debug, Clone)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: u64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn exchange_code(client_id: &str, client_secret: &str, code: &str) -> Result<TokenSet, Error> {
    post(&[
        ("client_id", client_id),
        ("client_secret", client_secret),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", REDIRECT_URI),
    ])
}

pub fn refresh(client_id: &str, client_secret: &str, refresh_token: &str) -> Result<TokenSet, Error> {
    post(&[
        ("client_id", client_id),
        ("client_secret", client_secret),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ])
}

fn post(form: &[(&str, &str)]) -> Result<TokenSet, Error> {
    let resp = match ureq::post(TOKEN_URL).timeout(std::time::Duration::from_secs(15)).send_form(form) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            // 本文は {"error":"invalid_grant", ...} の形。秘密の値は含まれない。
            let body = r.into_string().unwrap_or_default();
            return Err(Error::OAuthRejected(format!("HTTP {code}: {body}")));
        }
        Err(e) => return Err(Error::Network(e.to_string())),
    };
    let t: TokenResponse = resp.into_json().map_err(|e| Error::Network(format!("応答を読めません: {e}")))?;
    Ok(TokenSet {
        access_token: t.access_token,
        refresh_token: t.refresh_token,
        expires_at: now_secs() + t.expires_in.unwrap_or(3600),
    })
}
