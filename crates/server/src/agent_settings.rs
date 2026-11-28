//! Agent Settings: each user's model providers (Command Code or any OpenAI-compatible
//! endpoint), the models the agent drafts and scans with, and their writing voice.
//! Keys are sealed with the server's `Crypto` and never returned; responses carry only the
//! last four characters.

use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Command Code's OpenAI-compatible gateway (the same default the desktop app uses).
pub const COMMANDCODE_BASE_URL: &str = "https://api.commandcode.ai/provider/v1";
const PROVIDERS: [&str; 2] = ["commandcode", "custom"];
const KEY_MAX_CHARS: usize = 4_096;
const MODEL_MAX_CHARS: usize = 200;
const PINNED_MAX: usize = 50;
const VOICE_NAME_MAX_CHARS: usize = 60;
const VOICE_GUIDE_MAX_CHARS: usize = 600;
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/agent/settings", get(get_settings).put(put_settings))
        .route("/v1/agent/providers/{provider}", put(put_provider).delete(delete_provider))
        .route("/v1/agent/providers/{provider}/test", post(test_provider))
}

fn known(provider: &str) -> AppResult<()> {
    if PROVIDERS.contains(&provider) {
        Ok(())
    } else {
        Err(AppError::Validation(format!("provider must be one of {}", PROVIDERS.join(", "))))
    }
}

/// Addresses a server-side call must never reach: loopback, private, link-local (cloud
/// metadata), CGNAT, unique-local and unspecified.
pub fn is_internal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || v.is_broadcast()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        IpAddr::V6(v) => {
            let s = v.segments()[0];
            v.is_loopback() || v.is_unspecified() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
                || v.to_ipv4_mapped().is_some_and(|m| is_internal(IpAddr::V4(m)))
        }
    }
}

/// A provider base URL the server may call: https on a public address, unless the operator
/// set `ALLOW_LOCAL_PROVIDERS`. Returns it without a trailing slash.
// shortcut: checks DNS once at save/test time (a later rebinding isn't caught); pin the
// resolved IP in the HTTP client if this server is ever shared with untrusted users.
pub async fn check_base_url(raw: &str, allow_local: bool) -> AppResult<String> {
    let bad = |m: &str| AppError::Validation(m.to_string());
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| bad("base URL must be a full http(s) URL"))?;
    match url.scheme() {
        "https" => {}
        "http" if allow_local => {}
        _ => return Err(bad("base URL must use https")),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("put the key in the API key field, not the URL"));
    }
    let host = url.host_str().ok_or_else(|| bad("base URL needs a host"))?;
    if !allow_local {
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<_> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| bad("could not resolve the base URL's host"))?
            .collect();
        if addrs.is_empty() || addrs.iter().any(|a| is_internal(a.ip())) {
            return Err(bad("private-network addresses are not allowed for model providers"));
        }
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// The model reference "provider/model" names a provider this user connected.
async fn check_model_ref(state: &AppState, user: Uuid, r: &str) -> AppResult<()> {
    let (provider, model) = r
        .split_once('/')
        .filter(|(p, m)| !p.is_empty() && !m.trim().is_empty())
        .ok_or_else(|| AppError::Validation("model must look like provider/model".into()))?;
    if r.chars().count() > MODEL_MAX_CHARS {
        return Err(AppError::Validation("model name is too long".into()));
    }
    let connected: Option<i32> = sqlx::query_scalar("SELECT 1 FROM agent_providers WHERE user_id = $1 AND provider = $2")
        .bind(user)
        .bind(provider)
        .fetch_optional(&state.db)
        .await?;
    if connected.is_none() {
        return Err(AppError::Validation(format!("connect {provider} before choosing {model}")));
    }
    Ok(())
}

async fn get_settings(State(state): State<Arc<AppState>>, auth: AuthUser) -> AppResult<Json<Value>> {
    let settings = sqlx::query_as::<_, (Option<String>, Option<String>, String, String)>(
        "SELECT primary_model, scout_model, voice_name, voice_guide FROM agent_settings WHERE user_id = $1",
    )
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let (primary, scout, voice_name, voice_guide) = settings.unwrap_or((None, None, String::new(), String::new()));
    let providers = sqlx::query_as::<_, (String, String, String, Value, chrono::DateTime<chrono::Utc>)>(
        "SELECT provider, base_url, key_hint, models, updated_at FROM agent_providers WHERE user_id = $1 ORDER BY provider",
    )
    .bind(auth.id)
    .fetch_all(&state.db)
    .await?;
    let providers: Vec<Value> = providers
        .into_iter()
        .map(|(provider, base_url, key_hint, models, updated_at)| {
            json!({"provider": provider, "base_url": base_url, "key_hint": key_hint, "models": models, "updated_at": updated_at})
        })
        .collect();
    Ok(Json(json!({
        "primary": primary, "scout": scout,
        "voice": {"name": voice_name, "guide": voice_guide},
        "providers": providers,
        "default": {"provider": state.config.ai_provider, "model": state.config.ai_model},
        "allow_local": state.config.allow_local_providers,
    })))
}

#[derive(Deserialize)]
struct SettingsBody {
    primary: Option<String>,
    scout: Option<String>,
    #[serde(default)]
    voice_name: String,
    #[serde(default)]
    voice_guide: String,
}

async fn put_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<SettingsBody>,
) -> AppResult<StatusCode> {
    let norm = |m: Option<String>| m.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (primary, scout) = (norm(body.primary), norm(body.scout));
    for r in primary.iter().chain(scout.iter()) {
        check_model_ref(&state, auth.id, r).await?;
    }
    let (voice_name, voice_guide) = (body.voice_name.trim(), body.voice_guide.trim());
    if voice_name.chars().count() > VOICE_NAME_MAX_CHARS || voice_guide.chars().count() > VOICE_GUIDE_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "voice name is limited to {VOICE_NAME_MAX_CHARS} and guidance to {VOICE_GUIDE_MAX_CHARS} characters"
        )));
    }
    sqlx::query(
        "INSERT INTO agent_settings (user_id, primary_model, scout_model, voice_name, voice_guide) VALUES ($1,$2,$3,$4,$5) \
         ON CONFLICT (user_id) DO UPDATE SET primary_model = $2, scout_model = $3, voice_name = $4, voice_guide = $5, updated_at = now()",
    )
    .bind(auth.id)
    .bind(&primary)
    .bind(&scout)
    .bind(voice_name)
    .bind(voice_guide)
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ProviderBody {
    base_url: Option<String>,
    api_key: Option<String>,
    #[serde(default)]
    models: Vec<String>,
}

/// The stored (base URL, key) for a provider, if connected.
async fn stored(state: &AppState, user: Uuid, provider: &str) -> AppResult<Option<(String, String)>> {
    let row: Option<(String, Vec<u8>)> =
        sqlx::query_as("SELECT base_url, api_key_enc FROM agent_providers WHERE user_id = $1 AND provider = $2")
            .bind(user)
            .bind(provider)
            .fetch_optional(&state.db)
            .await?;
    row.map(|(base, enc)| {
        let key = String::from_utf8(state.crypto.open(&enc)?).map_err(|e| AppError::Internal(e.into()))?;
        Ok((base, key))
    })
    .transpose()
}

/// Base URL and key for a save or test: the body's, falling back to what is stored.
async fn resolve(state: &AppState, user: Uuid, provider: &str, body: &ProviderBody) -> AppResult<(String, String)> {
    let saved = stored(state, user, provider).await?;
    let base = match provider {
        "commandcode" => COMMANDCODE_BASE_URL.to_string(),
        _ => match body.base_url.as_deref().filter(|b| !b.trim().is_empty()) {
            Some(b) => check_base_url(b, state.config.allow_local_providers).await?,
            None => saved.as_ref().map(|(b, _)| b.clone()).ok_or_else(|| AppError::Validation("a base URL is required".into()))?,
        },
    };
    let key = match body.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) if k.chars().count() > KEY_MAX_CHARS => return Err(AppError::Validation("API key is too long".into())),
        Some(k) => k.to_string(),
        None => saved.map(|(_, k)| k).ok_or_else(|| AppError::Validation("an API key is required".into()))?,
    };
    Ok((base, key))
}

async fn put_provider(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(provider): Path<String>,
    Json(body): Json<ProviderBody>,
) -> AppResult<StatusCode> {
    known(&provider)?;
    if body.models.len() > PINNED_MAX || body.models.iter().any(|m| m.trim().is_empty() || m.chars().count() > MODEL_MAX_CHARS) {
        return Err(AppError::Validation(format!("pin at most {PINNED_MAX} non-empty model ids")));
    }
    let (base, key) = resolve(&state, auth.id, &provider, &body).await?;
    let hint: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    sqlx::query(
        "INSERT INTO agent_providers (user_id, provider, base_url, api_key_enc, key_hint, models) VALUES ($1,$2,$3,$4,$5,$6) \
         ON CONFLICT (user_id, provider) DO UPDATE SET base_url = $3, api_key_enc = $4, key_hint = $5, models = $6, updated_at = now()",
    )
    .bind(auth.id)
    .bind(&provider)
    .bind(&base)
    .bind(state.crypto.seal(key.as_bytes()))
    .bind(hint)
    .bind(json!(body.models))
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Disconnecting also drops any model choice that pointed at the provider.
async fn delete_provider(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(provider): Path<String>,
) -> AppResult<StatusCode> {
    known(&provider)?;
    let prefix = format!("{provider}/%");
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM agent_providers WHERE user_id = $1 AND provider = $2")
        .bind(auth.id)
        .bind(&provider)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE agent_settings SET \
           primary_model = CASE WHEN primary_model LIKE $2 THEN NULL ELSE primary_model END, \
           scout_model = CASE WHEN scout_model LIKE $2 THEN NULL ELSE scout_model END, \
           updated_at = now() WHERE user_id = $1",
    )
    .bind(auth.id)
    .bind(&prefix)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Test": lists the provider's models with the given (or stored) key, and how long it took.
async fn test_provider(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(provider): Path<String>,
    Json(body): Json<ProviderBody>,
) -> AppResult<Json<Value>> {
    known(&provider)?;
    let (base, key) = resolve(&state, auth.id, &provider, &body).await?;
    // No redirects: a redirect could walk the call onto a private address.
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TEST_TIMEOUT)
        .build()
        .map_err(|e| AppError::Internal(e.into()))?;
    let started = Instant::now();
    let resp = http
        .get(format!("{base}/models"))
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("could not reach the provider: {e}")))?;
    let latency_ms = started.elapsed().as_millis() as u64;
    let status = resp.status();
    if !status.is_success() {
        return Err(AppError::Upstream(format!("provider answered {status}")));
    }
    let v: Value = resp.json().await.map_err(|_| AppError::Upstream("provider sent no model list".into()))?;
    let mut models: Vec<String> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_string))
        .collect();
    models.sort();
    Ok(Json(json!({ "latency_ms": latency_ms, "models": models })))
}

/// The user's writing voice for drafted answers, when they set one.
pub async fn voice(state: &AppState, user: Uuid) -> AppResult<Option<String>> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT voice_name, voice_guide FROM agent_settings WHERE user_id = $1")
        .bind(user)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.and_then(|(name, guide)| {
        let guide = guide.trim();
        (!guide.is_empty()).then(|| if name.trim().is_empty() { guide.to_string() } else { format!("{}: {guide}", name.trim()) })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_addresses_are_blocked() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1"] {
            assert!(is_internal(ip.parse().unwrap()), "{ip} must be internal");
        }
        for ip in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(!is_internal(ip.parse().unwrap()), "{ip} is public");
        }
    }

    #[tokio::test]
    async fn base_urls_must_be_public_https() {
        assert!(check_base_url("http://example.com/v1", false).await.is_err(), "http refused");
        assert!(check_base_url("https://127.0.0.1/v1", false).await.is_err(), "loopback refused");
        assert!(check_base_url("https://user:pw@example.com/v1", false).await.is_err(), "credentials refused");
        assert!(check_base_url("not a url", false).await.is_err());
        assert_eq!(check_base_url("http://127.0.0.1:11434/v1/", true).await.unwrap(), "http://127.0.0.1:11434/v1");
    }
}
