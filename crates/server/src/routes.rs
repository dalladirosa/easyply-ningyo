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
        .merge(crate::profile_routes::routes())
        .merge(crate::agent_routes::routes())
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
/// GET /v1/events — SSE stream of the caller's domain events.
async fn events_sse(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events.subscribe(auth.id);
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|r| async move {
        match r {
            Ok(env) => {
                let env: &EventEnvelope = &env;
                let data = serde_json::to_string(env).unwrap_or_default();
                Some(Ok(Event::default().id(env.seq.to_string()).data(data)))
            }
            Err(_) => None, // lagged: M3.6 back-fills from the DB by Last-Event-ID
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
