//! Gmail OAuth + message access (M4.1/M4.2). Tokens stay sealed in `email_connections`;
//! this module only ever works on plaintext copies in memory.
use crate::error::{AppError, AppResult};
use serde::Deserialize;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const SCOPE: &str = "openid email https://www.googleapis.com/auth/gmail.readonly";

/// PKCE pair: `challenge` goes on the authorize URL; `verifier` is sealed in
/// `oauth_states` and re-sent at the token exchange (S256 per RFC 7636).
pub fn pkce() -> (String, String) {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut bytes);
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    (challenge, verifier)
}
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

pub fn callback_url(public_url: &str) -> String {
    format!("{public_url}/v1/integrations/gmail/callback")
}

/// Redirect URL for `GET /v1/integrations/gmail/start`.
pub fn authorize_url(client_id: &str, public_url: &str, state: &str, challenge: &str) -> String {
    format!(
        "{AUTH_URL}?client_id={client_id}&redirect_uri={}&response_type=code&scope={}&\
         access_type=offline&prompt=consent&state={state}&\
         code_challenge={challenge}&code_challenge_method=S256",
        urlenc(&callback_url(public_url)),
        urlenc(SCOPE),
    )
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: i64,
}

/// exchange an OAuth `code` for access+refresh tokens.
pub async fn exchange_code(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    public_url: &str,
    code: &str,
    verifier: &str,
) -> AppResult<TokenResponse> {
    token_call(
        http,
        &[
            ("code", code),
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code_verifier", verifier),
            ("redirect_uri", &callback_url(public_url)),
        ],
    )
    .await
}

/// Refresh an expired access token. Returns the new token + seconds-to-expiry.
pub async fn refresh_access(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> AppResult<TokenResponse> {
    token_call(
        http,
        &[
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("client_secret", client_secret),
        ],
    )
    .await
}

async fn token_call(http: &reqwest::Client, form: &[(&str, &str)]) -> AppResult<TokenResponse> {
    let resp = http
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("google token: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Upstream(format!("google token: HTTP {}", resp.status())));
    }
    resp.json()
        .await
        .map_err(|e| AppError::Upstream(format!("google token decode: {e}")))
}

/// Connected mailbox address (for the `address` column + display).
pub async fn user_address(http: &reqwest::Client, access: &str) -> AppResult<String> {
    let resp = http
        .get("https://openidconnect.googleapis.com/v1/userinfo")
        .bearer_auth(access)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("gmail userinfo: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Upstream(format!("gmail userinfo: HTTP {}", resp.status())));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| AppError::Upstream(format!("{e}")))?;
    v["email"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::Upstream("gmail userinfo: no email".into()))
}

#[derive(Debug)]
pub struct Fetched {
    pub external_id: String,
    pub thread_id: String,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
    pub body: String,
    pub received_at: Option<i64>,
    pub history_id: String,
}

/// List up to `limit` recent message ids. `history_id` incremental syncs are a follow-on;
/// the MVP sync page-tokens the latest N messages once per connection.
pub async fn list_message_ids(
    http: &reqwest::Client,
    access: &str,
    limit: u32,
) -> AppResult<(Vec<String>, Option<String>)> {
    let resp = http
        .get(format!("{API}/messages"))
        .bearer_auth(access)
        .query(&[("maxResults", limit.to_string()), ("labelIds", "INBOX".into())])
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("gmail list: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Upstream(format!("gmail list: HTTP {}", resp.status())));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| AppError::Upstream(format!("{e}")))?;
    let ids = v["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_string))
        .collect();
    let start_history = v["historyId"].as_str().map(str::to_string);
    Ok((ids, start_history))
}

/// Fetch a single message: headers for from/subject, body parts flattened to text.
pub async fn fetch_message(
    http: &reqwest::Client,
    access: &str,
    id: &str,
) -> AppResult<Fetched> {
    let resp = http
        .get(format!("{API}/messages/{id}"))
        .bearer_auth(access)
        .query(&[("format", "full")])
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("gmail get: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Upstream(format!("gmail get {id}: HTTP {}", resp.status())));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| AppError::Upstream(format!("{e}")))?;
    let payload = &v["payload"];
    let headers = |name: &str| -> String {
        payload["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|h| h["value"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    let body = flatten_body(payload);
    Ok(Fetched {
        external_id: v["id"].as_str().unwrap_or_default().to_string(),
        thread_id: v["threadId"].as_str().unwrap_or_default().to_string(),
        sender: headers("From"),
        subject: headers("Subject"),
        snippet: v["snippet"].as_str().unwrap_or_default().to_string(),
        body,
        received_at: v["internalDate"]
            .as_str()
            .and_then(|s| s.parse::<i64>().ok()),
        history_id: v["historyId"].as_str().unwrap_or_default().to_string(),
    })
}

/// Pull text/plain out of the MIME tree; fall back to snippet-ish text/html. Base64url.
fn flatten_body(payload: &serde_json::Value) -> String {
    // Single-part bodies put data on the payload itself.
    if let Some(data) = payload["body"]["data"].as_str() {
        if let Some(t) = b64_decode(data) {
            return t;
        }
    }
    let mut out = String::new();
    let mut stack: Vec<&serde_json::Value> = payload["parts"].as_array().into_iter().flatten().collect();
    while let Some(part) = stack.pop() {
        let mime = part["mimeType"].as_str().unwrap_or_default();
        if mime == "text/plain" {
            if let Some(data) = part["body"]["data"].as_str() {
                if let Some(t) = b64_decode(data) {
                    out.push_str(&t);
                }
            }
        }
        if let Some(children) = part["parts"].as_array() {
            stack.extend(children.iter());
        }
    }
    if out.is_empty() {
        // html-only mail: keep the snippet-sized text rather than the tags.
        let html = payload["body"]["data"]
            .as_str()
            .and_then(b64_decode)
            .unwrap_or_default();
        return strip_tags(&html).chars().take(4000).collect();
    }
    out
}

fn b64_decode(data: &str) -> Option<String> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(data).ok()?;
    String::from_utf8(raw).ok()
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn urlenc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '.' | '_' | '~' => c.to_string(),
            _ => format!("%{:02X}", c as u32),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64url_decodes_gmail_shape() {
        // "hello" in base64url-no-pad.
        assert_eq!(b64_decode("aGVsbG8"), Some("hello".into()));
    }

    #[test]
    fn flatten_prefers_text_plain() {
        let payload = serde_json::json!({
            "mimeType": "multipart/mixed",
            "parts": [
                {"mimeType": "text/plain", "body": {"data": "cGxhaW4gYm9keQ"}},
                {"mimeType": "text/html", "body": {"data": "PGI+aHRtbDwvYj4"}}
            ]
        });
        assert_eq!(flatten_body(&payload), "plain body");
    }

    #[test]
    fn authorize_url_has_params() {
        let u = authorize_url("CID", "https://x.fly.dev", "st", "CH");
        assert!(u.contains("client_id=CID"));
        assert!(u.contains("state=st"));
        assert!(u.contains("access_type=offline"));
        assert!(u.contains(&urlenc("https://x.fly.dev/v1/integrations/gmail/callback")));
    }
}
