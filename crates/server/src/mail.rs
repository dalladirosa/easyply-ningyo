//! `sync_gmail` worker: refresh the access token when needed, pull new messages,
//! and hand each unclassified one to `classify_email`.
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::AppState;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

/// One sync run per connection. `payload` may name a single `connection` id;
/// otherwise every enabled connection the task's user owns syncs.
pub async fn run(state: &Arc<AppState>, user: Uuid, payload: &serde_json::Value) -> AppResult<usize> {
    let conns: Vec<(Uuid, Vec<u8>, Vec<u8>, chrono::DateTime<chrono::Utc>)> = if let Some(id) = payload
        .get("connection")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
    {
        sqlx::query_as(
            "SELECT id, access, refresh, expires_at FROM email_connections \
             WHERE id = $1 AND user_id = $2 AND enabled",
        )
        .bind(id)
        .bind(user)
        .fetch_all(&state.db)
        .await?
    } else {
        sqlx::query_as(
            "SELECT id, access, refresh, expires_at FROM email_connections \
             WHERE user_id = $1 AND enabled",
        )
        .bind(user)
        .fetch_all(&state.db)
        .await?
    };

    let mut total = 0usize;
    for (conn_id, sealed_access, sealed_refresh, expires_at) in conns {
        match sync_one(state, user, conn_id, &sealed_access, &sealed_refresh, expires_at).await {
            Ok(n) => total += n,
            Err(e) => {
                let _ = sqlx::query(
                    "UPDATE email_connections SET last_error = $1, \
                     status = CASE WHEN $1 LIKE '%invalid_grant%' THEN 'reconnect_required' \
                              ELSE status END WHERE id = $2",
                )
                .bind(e.to_string())
                .bind(conn_id)
                .execute(&state.db)
                .await;
                if e.to_string().contains("invalid_grant") {
                    crate::events::emit(
                        state,
                        user,
                        "integration.reconnect_required",
                        Some("email_connection"),
                        Some(conn_id.to_string()),
                        json!({"message": "Reconnect Gmail (test-app refresh tokens expire weekly)"}),
                    )
                    .await?;
                }
            }
        }
    }
    Ok(total)
}

async fn sync_one(
    state: &Arc<AppState>,
    user: Uuid,
    conn_id: Uuid,
    sealed_access: &[u8],
    sealed_refresh: &[u8],
    expires_at: chrono::DateTime<chrono::Utc>,
) -> AppResult<usize> {
    let access = open_token(state, sealed_access)?;
    // Refresh inside a 5-minute window of expiry.
    let access = if expires_at < chrono::Utc::now() + chrono::Duration::minutes(5) {
        let refresh = open_token(state, sealed_refresh)?;
        let (cid, csec) = (
            state.config.google_client_id.clone().unwrap_or_default(),
            state.config.google_client_secret.clone().unwrap_or_default(),
        );
        let t = crate::gmail::refresh_access(&state.http, &cid, &csec, &refresh).await?;
        sqlx::query(
            "UPDATE email_connections SET access = $1, expires_at = now() + ($2 || ' seconds')::interval \
             WHERE id = $3",
        )
        .bind(state.crypto.seal(t.access_token.as_bytes()))
        .bind(t.expires_in.max(60).to_string())
        .bind(conn_id)
        .execute(&state.db)
        .await?;
        t.access_token
    } else {
        access
    };

    let (ids, history_id) = crate::gmail::list_message_ids(&state.http, &access, 50).await?;
    let mut fetched = 0usize;
    for id in ids {
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM emails WHERE connection_id = $1 AND external_id = $2)",
        )
        .bind(conn_id)
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
        if known {
            continue;
        }
        let msg = crate::gmail::fetch_message(&state.http, &access, &id).await?;
        let received = msg
            .received_at
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms));
        let email_id: Uuid = sqlx::query_scalar(
            "INSERT INTO emails (connection_id, external_id, thread_id, sender, subject, snippet, body, received_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (connection_id, external_id) DO UPDATE SET external_id = $2 \
             RETURNING id",
        )
        .bind(conn_id)
        .bind(&msg.external_id)
        .bind(&msg.thread_id)
        .bind(&msg.sender)
        .bind(&msg.subject)
        .bind(&msg.snippet)
        .bind(&msg.body)
        .bind(received)
        .fetch_one(&state.db)
        .await?;
        fetched += 1;
        crate::queue::enqueue(
            &state.db,
            user,
            "email_classify",
            json!({ "email": email_id.to_string() }),
        )
        .await?;
    }
    sqlx::query(
        "UPDATE email_connections SET last_synced_at = now(), last_error = NULL, \
         history_id = COALESCE($2, history_id) WHERE id = $1",
    )
    .bind(conn_id)
    .bind(history_id)
    .execute(&state.db)
    .await?;
    Ok(fetched)
}

fn open_token(state: &AppState, sealed: &[u8]) -> AppResult<String> {
    let bytes = state
        .crypto
        .open(sealed)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("unreadable token")))?;
    String::from_utf8(bytes).map_err(|e| AppError::Internal(anyhow::anyhow!("{e}")))
}

/// Insert a notification and fan out its event. Used by workers (classify, apply).
pub async fn notify(
    state: &Arc<AppState>,
    user: Uuid,
    kind: &str,
    title: &str,
    body: &str,
    priority: i32,
    entity_kind: Option<&str>,
    entity_id: Option<String>,
) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO notifications (user_id, kind, title, body, priority, entity_kind, entity_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(user)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(priority)
    .bind(entity_kind)
    .bind(&entity_id)
    .fetch_one(&state.db)
    .await?;
    crate::events::emit(
        state,
        user,
        "notification",
        entity_kind,
        entity_id,
        json!({"id": id, "kind": kind, "title": title, "priority": priority}),
    )
    .await?;
    Ok(id)
}

#[allow(dead_code)]
fn _unused(_db: &Db) {}
