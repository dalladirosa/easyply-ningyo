//! Email integrations (M4): Gmail OAuth flow (ticket → start → callback), connection
//! management, and the synced-mail read endpoints.
//!
//! The browser flow is `/v1/integrations/gmail/ticket` (auth'd, returns the URL to open)
//! → `start` (public, consumes the ticket, redirects to Google) → `callback` (public,
//! validates state + PKCE, stores sealed tokens, returns a static page).
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, Json, Redirect};
use axum::routing::{get, patch, post};
use axum::Router;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/integrations", get(list_integrations))
        .route("/v1/integrations/gmail/ticket", post(gmail_ticket))
        .route("/v1/integrations/gmail/start", get(gmail_start))
        .route("/v1/integrations/gmail/callback", get(gmail_callback))
        .route("/v1/integrations/{id}", patch(set_enabled).delete(delete_connection))
        .route("/v1/integrations/{id}/sync", post(sync_now))
        .route("/v1/emails", get(list_emails))
        .route("/v1/interviews", get(list_interviews))
        .route("/v1/notifications", get(list_notifications))
        .route("/v1/notifications/{id}/read", post(mark_read))
}

// ---------- integrations ----------

async fn list_integrations(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let rows = sqlx::query_as::<_, (Uuid, String, String, bool, String, Option<String>)>(
        "SELECT id, address, status, enabled, \
         COALESCE(to_char(last_synced_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), ''), \
         last_error \
         FROM email_connections WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(auth.id)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<_> = rows
        .iter()
        .map(|(id, address, status, enabled, synced, err)| {
            json!({
                "id": id, "provider": "gmail", "address": address, "status": status,
                "enabled": enabled, "last_synced_at": synced, "last_error": err,
            })
        })
        .collect();
    Ok(Json(json!({ "integrations": items })))
}

/// POST /v1/integrations/gmail/ticket → `{url}`: a 60 s, single-use start link the
/// client opens in the browser (OAuth redirects can't carry our bearer header).
async fn gmail_ticket(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    oauth_config(&state)?;
    let ticket = format!("{}{}", crate::crypto::Crypto::random_token(), crate::crypto::Crypto::random_token());
    sqlx::query(
        "INSERT INTO oauth_states (state, user_id, verifier, expires_at) \
         VALUES ($1, $2, '\\x', now() + interval '60 seconds')",
    )
    // The ticket doubles as a pre-state placeholder; `start` mints the real state+verifier.
    .bind(format!("t_{}", &ticket[..40]))
    .bind(auth.id)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({
        "url": format!("{}/v1/integrations/gmail/start?t={ticket}", state.config.public_url)
    })))
}

/// GET /v1/integrations/gmail/start?t=<ticket> — public. Consumes the ticket, mints
/// the real state + PKCE verifier, redirects to Google.
async fn gmail_start(
    State(state): State<Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> AppResult<Redirect> {
    let (client_id, _) = oauth_config(&state)?;
    let ticket = q.get("t").cloned().unwrap_or_default();
    let user: Option<Uuid> = sqlx::query_scalar(
        "DELETE FROM oauth_states WHERE state = $1 AND used_at IS NULL \
         AND expires_at > now() RETURNING user_id",
    )
    .bind(format!("t_{ticket}"))
    .fetch_optional(&state.db)
    .await?;
    let Some(user) = user else {
        return Err(AppError::Validation("link expired or invalid".into()));
    };
    let real_state = crate::crypto::Crypto::random_token();
    let (challenge, verifier) = crate::gmail::pkce();
    let sealed = state.crypto.seal(verifier.as_bytes());
    sqlx::query(
        "INSERT INTO oauth_states (state, user_id, verifier, expires_at) \
         VALUES ($1, $2, $3, now() + interval '10 minutes')",
    )
    .bind(&real_state)
    .bind(user)
    .bind(&sealed)
    .execute(&state.db)
    .await?;
    Ok(Redirect::to(&crate::gmail::authorize_url(
        &client_id,
        &state.config.public_url,
        &real_state,
        &challenge,
    )))
}

const CONNECTED_PAGE: &str = "<!doctype html><title>Career Island</title>\
    <body style='font-family:sans-serif;background:#0B0B0F;color:#F4F4F6;display:grid;\
    place-items:center;height:100vh;margin:0'><div><h1>Gmail connected.</h1>\
    <p>You can close this tab and return to Career Island.</p></div>";
const EXPIRED_PAGE: &str = "<!doctype html><title>Career Island</title>\
    <body style='font-family:sans-serif;background:#0B0B0F;color:#F4F4F6;display:grid;\
    place-items:center;height:100vh;margin:0'><div><h1>This link expired.</h1>\
    <p>Start again from Career Island settings.</p></div>";

/// GET /v1/integrations/gmail/callback — public. Consumes the state, exchanges the
/// code with the sealed PKCE verifier, and upserts `email_connections`.
async fn gmail_callback(
    State(state): State<Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> AppResult<Html<&'static str>> {
    if q.get("error").is_some() {
        return Ok(Html(EXPIRED_PAGE));
    }
    let state_param = q.get("state").cloned().unwrap_or_default();
    let code = q.get("code").cloned().unwrap_or_default();
    let row = sqlx::query_as::<_, (Uuid, Vec<u8>)>(
        "UPDATE oauth_states SET used_at = now() \
         WHERE state = $1 AND used_at IS NULL AND expires_at > now() \
         RETURNING user_id, verifier",
    )
    .bind(&state_param)
    .fetch_optional(&state.db)
    .await?;
    let Some((user, sealed_verifier)) = row else {
        return Ok(Html(EXPIRED_PAGE));
    };
    let (client_id, client_secret) = oauth_config(&state)?;
    let verifier = state
        .crypto
        .open(&sealed_verifier)
        .map_err(|_| AppError::Validation("bad oauth verifier".into()))?;
    let verifier = String::from_utf8(verifier)
        .map_err(|_| AppError::Validation("bad oauth verifier".into()))?;
    let http = reqwest::Client::new();
    let tokens = crate::gmail::exchange_code(
        &http,
        &client_id,
        &client_secret,
        &state.config.public_url,
        &code,
        &verifier,
    )
    .await
    .map_err(|e| AppError::Upstream(e.to_string()))?;
    let address = crate::gmail::user_address(&http, &tokens.access_token)
        .await
        .unwrap_or_else(|_| "gmail".into());
    let access = state.crypto.seal(tokens.access_token.as_bytes());
    let refresh = state.crypto.seal(
        tokens
            .refresh_token
            .as_deref()
            .unwrap_or("")
            .as_bytes(),
    );
    sqlx::query(
        "INSERT INTO email_connections (user_id, provider, address, access, refresh, expires_at) \
         VALUES ($1, 'gmail', $2, $3, $4, now() + ($5 || ' seconds')::interval) \
         ON CONFLICT (user_id, provider, address) DO UPDATE \
         SET access = $3, refresh = $4, expires_at = excluded.expires_at, status = 'connected', \
             last_error = NULL",
    )
    .bind(user)
    .bind(&address)
    .bind(&access)
    .bind(&refresh)
    .bind(tokens.expires_in.max(60).to_string())
    .execute(&state.db)
    .await?;
    // Kick the first sync so mail arrives without waiting for the scheduler.
    let _ = crate::queue::enqueue(&state.db, user, "sync_gmail", json!({})).await;
    crate::events::emit(&state, user, "integration.connected", Some("email_connection"), None, json!({})).await?;
    Ok(Html(CONNECTED_PAGE))
}

#[derive(Deserialize)]
struct EnabledBody {
    enabled: bool,
}

async fn set_enabled(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<EnabledBody>,
) -> AppResult<StatusCode> {
    let n = sqlx::query("UPDATE email_connections SET enabled = $2 WHERE id = $1 AND user_id = $3")
        .bind(id)
        .bind(body.enabled)
        .bind(auth.id)
        .execute(&state.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /v1/integrations/{id}: revoke at Google, then drop the row.
async fn delete_connection(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let row = sqlx::query_as::<_, (Vec<u8>,)>(
        "SELECT access FROM email_connections WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((sealed,)) = row else {
        return Err(AppError::NotFound);
    };
    // Best-effort revoke; the row goes either way.
    if let Ok(token) = state.crypto.open(&sealed).and_then(|v| {
        String::from_utf8(v).map_err(|e| anyhow::anyhow!("{e}"))
    }) {
        let _ = reqwest::Client::new()
            .post("https://oauth2.googleapis.com/revoke")
            .form(&[("token", token)])
            .send()
            .await;
    }
    sqlx::query("DELETE FROM email_connections WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(auth.id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sync_now(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let owned: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM email_connections WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(auth.id)
            .fetch_optional(&state.db)
            .await?;
    if owned.is_none() {
        return Err(AppError::NotFound);
    }
    crate::queue::enqueue(
        &state.db,
        auth.id,
        "sync_gmail",
        json!({ "connection": id.to_string() }),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

// ---------- synced mail ----------

#[derive(Deserialize)]
struct EmailQuery {
    kind: Option<String>,
}

async fn list_emails(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<EmailQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let rows = sqlx::query_as::<
        _,
        (Uuid, String, String, String, Option<chrono::DateTime<chrono::Utc>>, String, Option<i32>),
    >(
        "SELECT e.id, e.sender, e.subject, e.snippet, e.received_at, e.kind, e.match_score \
         FROM emails e JOIN email_connections c ON c.id = e.connection_id \
         WHERE c.user_id = $1 AND ($2::text IS NULL OR e.kind = $2) \
         ORDER BY e.received_at DESC NULLS LAST LIMIT 50",
    )
    .bind(auth.id)
    .bind(q.kind)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<_> = rows
        .iter()
        .map(|(id, sender, subject, snippet, at, kind, score)| {
            json!({
                "id": id, "sender": sender, "subject": subject, "snippet": snippet,
                "received_at": at, "kind": kind, "match_score": score,
            })
        })
        .collect();
    Ok(Json(json!({ "emails": items })))
}

async fn list_interviews(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let rows = sqlx::query_as::<
        _,
        (Uuid, String, String, Option<chrono::DateTime<chrono::Utc>>, String),
    >(
        "SELECT id, company, role, scheduled_at, location FROM interviews \
         WHERE user_id = $1 ORDER BY scheduled_at NULLS LAST, created_at DESC LIMIT 50",
    )
    .bind(auth.id)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<_> = rows
        .iter()
        .map(|(id, company, role, at, location)| {
            json!({
                "id": id, "company": company, "role": role,
                "scheduled_at": at, "location": location,
            })
        })
        .collect();
    Ok(Json(json!({ "interviews": items })))
}

// ---------- notifications ----------

async fn list_notifications(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let rows = sqlx::query_as::<
        _,
        (Uuid, String, String, String, i32, Option<String>, Option<String>, bool),
    >(
        "SELECT id, kind, title, body, priority, entity_kind, entity_id, read_at IS NULL \
         FROM notifications WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50",
    )
    .bind(auth.id)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<_> = rows
        .iter()
        .map(|(id, kind, title, body, priority, ek, ei, unread)| {
            json!({
                "id": id, "kind": kind, "title": title, "body": body,
                "priority": priority, "entity_kind": ek, "entity_id": ei, "unread": unread,
            })
        })
        .collect();
    Ok(Json(json!({ "notifications": items })))
}

async fn mark_read(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    sqlx::query("UPDATE notifications SET read_at = now() WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(auth.id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn oauth_config(state: &AppState) -> AppResult<(String, String)> {
    let id = state.config.google_client_id.clone().ok_or_else(|| {
        AppError::Validation("GOOGLE_CLIENT_ID not configured".into())
    })?;
    let secret = state.config.google_client_secret.clone().ok_or_else(|| {
        AppError::Validation("GOOGLE_CLIENT_SECRET not configured".into())
    })?;
    Ok((id, secret))
}
