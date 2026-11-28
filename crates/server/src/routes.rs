//! HTTP API surface. Handlers grow per milestone; the skeleton wires health + SSE.

use crate::auth::AuthUser;
use crate::error::AppResult;
use crate::AppState;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use career_protocol::EventEnvelope;
use futures::stream::{Stream, StreamExt};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/events", get(events_sse))
        .route("/v1/snapshot", get(get_snapshot))
        .route("/v1/tokens", post(issue_token))
        .route("/internal/metrics", get(metrics))
        .merge(crate::agent_routes::routes())
        .merge(crate::agent_settings::routes())
        .merge(crate::watchlist::routes())
        .merge(crate::profile_routes::routes())
        .merge(crate::mail_routes::routes())
        .merge(crate::approval_routes::routes())
        .with_state(state)
        .layer(tower_http::trace::TraceLayer::new_for_http())
}

pub async fn serve(state: Arc<AppState>) -> anyhow::Result<()> {
    let addr = state.config.bind_addr.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!(%addr, "career-server listening");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "ok": true }))
}

/// GET /v1/snapshot — the island's whole render model in one fetch.
async fn get_snapshot(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let snap = crate::snapshot::get(&state, auth.id).await?;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}
/// POST /v1/tokens { name?: string } → { token } (shown once).
async fn issue_token(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<serde_json::Value>,
) -> AppResult<Json<serde_json::Value>> {
    let name = body.get("name").and_then(|s| s.as_str()).map(String::from);
    let token = crate::auth::issue_token(&state.db, auth.id, name.as_deref(), state.config.token_ttl_secs).await?;
    Ok(Json(serde_json::json!({ "token": token })))
}
/// GET /v1/events — SSE stream of the caller's domain events. `Last-Event-ID`
/// back-fills anything missed since that seq before live events arrive.
async fn events_sse(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    headers: axum::http::HeaderMap,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let after: i64 = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // Subscribe first, then back-fill: events published during the query are
    // buffered on the receiver, so nothing between the two is missed (dupes by
    // seq are harmless — the client refetches on any event).
    let rx = state.events.subscribe(auth.id);
    let backfill: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT seq, kind, entity_id FROM events WHERE user_id = $1 AND seq > $2 \
         ORDER BY seq LIMIT 500",
    )
    .bind(auth.id)
    .bind(after)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    let replay = tokio_stream::iter(backfill.into_iter().map(|(seq, kind, entity_id)| {
        let env = EventEnvelope { seq, kind, entity_id };
        Ok(Event::default().id(seq.to_string()).data(
            serde_json::to_string(&env).unwrap_or_default(),
        ))
    }));
    let live = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|r| async move {
        match r {
            Ok(env) => {
                let env: &EventEnvelope = &env;
                let data = serde_json::to_string(env).unwrap_or_default();
                Some(Ok(Event::default().id(env.seq.to_string()).data(data)))
            }
            Err(_) => None,
        }
    });
    Sse::new(replay.chain(live)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

/// GET /internal/metrics — unauthenticated ops probe (bind it inside, never public).
/// Queue depth + per-kind counts, nothing sensitive.
async fn metrics(State(state): State<Arc<AppState>>) -> AppResult<Json<serde_json::Value>> {
    let (pending, running, dead): (i64, i64, i64) = sqlx::query_as(
        "SELECT \
           COUNT(*) FILTER (WHERE status = 'pending'), \
           COUNT(*) FILTER (WHERE status = 'running'), \
           COUNT(*) FILTER (WHERE status = 'dead') \
         FROM task_queue",
    )
    .fetch_one(&state.db)
    .await?;
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await?;
    let events_today: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM events WHERE created_at > now() - interval '24 hours'",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(Json(serde_json::json!({
        "queue": { "pending": pending, "running": running, "dead": dead },
        "users": users,
        "events_24h": events_today,
        "version": env!("CARGO_PKG_VERSION"),
    })))
}
