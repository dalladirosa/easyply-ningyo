//! Agent control + board endpoints: the island's pause switch, manual
//! discovery trigger, the applications list, and the "add job by url" form.

use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::AppState;
use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, patch, post},
    Json, Router,
};
use career_protocol::{LogApplicationRequest, LoggedApplication, LOGGABLE_STAGES};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/agent/state", get(get_state))
        .route("/v1/agent/paused", patch(set_paused))
        .route("/v1/agent/discovery", post(run_discovery))
        .route("/v1/sources", get(list_sources).post(add_source))
        .route("/v1/applications", get(list_apps).post(log_application))
}

/// The island's compact line: same derivation as the snapshot, cheap.
async fn get_state(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    Ok(Json(json!({ "agent": crate::snapshot::agent_summary(&state, auth.id).await? })))
}

#[derive(Deserialize)]
struct PauseBody {
    paused: bool,
}

/// Pause/resume: flips `preferences.policy.paused`; running tasks still drain,
/// new tasks still queue but workers skip them while paused.
async fn set_paused(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<PauseBody>,
) -> AppResult<Json<Value>> {
    sqlx::query(
        "INSERT INTO preferences (user_id, policy) VALUES ($1, jsonb_build_object('paused', to_jsonb($2))) \
         ON CONFLICT (user_id) DO UPDATE \
         SET policy = jsonb_set(preferences.policy, '{paused}', to_jsonb($2)), updated_at = now()",
    )
    .bind(auth.id)
    .bind(body.paused)
    .execute(&state.db)
    .await?;
    crate::events::emit(&state, auth.id, "agent.paused", Some("agent"), None, serde_json::json!({"paused": body.paused})).await?;
    Ok(Json(json!({ "paused": body.paused })))
}

/// "Run now": queue a discovery sweep. Idempotent — a second tap while one is
/// queued just nudges the existing task.
async fn run_discovery(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<(StatusCode, Json<Value>)> {
    if crate::snapshot::is_paused(&state.db, auth.id).await? {
        return Err(AppError::Conflict(
            "the agent is paused; resume it first".into(),
        ));
    }
    let id = crate::queue::enqueue(&state.db, auth.id, "discovery", json!({})).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "task": { "id": id, "kind": "discovery" } })),
    ))
}

/// `GET /v1/sources`: the `policy.sources` watchlist.
async fn list_sources(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    let sources = crate::sources::read_sources(&state.db, auth.id).await?;
    let items: Vec<Value> = sources
        .iter()
        .map(|(ats, token)| json!({ "ats": ats, "token": token }))
        .collect();
    Ok(Json(json!({ "sources": items })))
}

#[derive(Deserialize)]
struct AddSource {
    url: String,
}

/// `POST /v1/sources {url}`: parse a board URL into `{ats, token}`, verify one
/// listing GET works, then append to `policy.sources` and queue a discovery run.
async fn add_source(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<AddSource>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let url = body.url.trim();
    let (ats, token) = parse_source_url(url)
        .ok_or_else(|| AppError::Validation(
            "expected a Greenhouse, Lever or Ashby board url".into(),
        ))?;
    // One listing call proves the token before we watch it.
    let n = match ats.as_str() {
        "greenhouse" => crate::sources::greenhouse(&state.http, &token).await?.len(),
        "lever" => crate::sources::lever(&state.http, &token).await?.len(),
        _ => crate::sources::ashby(&state.http, &token).await?.len(),
    };
    sqlx::query(
        "INSERT INTO preferences (user_id, policy) VALUES ($1, '{\"sources\": []}'::jsonb) \
         ON CONFLICT (user_id) DO NOTHING",
    )
    .bind(auth.id)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "UPDATE preferences SET policy = jsonb_set(policy, '{sources}', \
           COALESCE(policy->'sources', '[]'::jsonb) || jsonb_build_object('ats', $2, 'token', $3), true), \
           updated_at = now() WHERE user_id = $1",
    )
    .bind(auth.id)
    .bind(&ats)
    .bind(&token)
    .execute(&state.db)
    .await?;
    let _ = crate::queue::enqueue(&state.db, auth.id, "discovery", json!({})).await;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "source": { "ats": ats, "token": token }, "jobs": n })),
    ))
}

fn parse_source_url(url: &str) -> Option<(String, String)> {
    for (host, ats) in [
        ("boards.greenhouse.io", "greenhouse"),
        ("job-boards.greenhouse.io", "greenhouse"),
        ("jobs.lever.co", "lever"),
        ("jobs.ashbyhq.com", "ashby"),
    ] {
        if let Some(rest) = url.split(&format!("{host}/")).nth(1) {
            let token = rest.split('/').next()?.to_string();
            if !token.is_empty() {
                return Some((ats.to_string(), token));
            }
        }
    }
    None
}

/// Board cards, most recently touched first (the island's 50).
async fn list_apps(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    let apps = crate::jobs::list_applications(&state.db, auth.id, 50).await?;
    Ok(Json(json!({ "applications": apps })))
}

/// Longest company, role or mode Quick Log accepts; notes and urls get `LONG_TEXT`.
const SHORT_TEXT: usize = 200;
const LONG_TEXT: usize = 2000;

/// `POST /v1/applications`: Quick Log records an application the user sent themselves.
async fn log_application(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(mut body): Json<LogApplicationRequest>,
) -> AppResult<(StatusCode, Json<LoggedApplication>)> {
    let trimmed = |s: &str| s.trim().to_string();
    let optional = |s: Option<String>| s.map(|s| trimmed(&s)).filter(|s| !s.is_empty());
    body.company = trimmed(&body.company);
    body.role = trimmed(&body.role);
    body.location = optional(body.location);
    body.url = optional(body.url);
    body.note = optional(body.note);
    if body.company.is_empty() || body.role.is_empty() {
        return Err(AppError::Validation("company and role are required".into()));
    }
    let too_long = |s: Option<&str>, max: usize| s.is_some_and(|s| s.chars().count() > max);
    if too_long(Some(&body.company), SHORT_TEXT)
        || too_long(Some(&body.role), SHORT_TEXT)
        || too_long(body.location.as_deref(), SHORT_TEXT)
        || too_long(body.url.as_deref(), LONG_TEXT)
        || too_long(body.note.as_deref(), LONG_TEXT)
    {
        return Err(AppError::Validation("a field is too long".into()));
    }
    if !LOGGABLE_STAGES.contains(&body.status) {
        let allowed: Vec<&str> = LOGGABLE_STAGES.iter().map(|s| crate::jobs::status_text(*s)).collect();
        return Err(AppError::Validation(format!("status must be one of {}", allowed.join(", "))));
    }
    let tz = crate::snapshot::user_tz(&state.db, auth.id).await?;
    let app = crate::jobs::log_application(&state.db, auth.id, &tz, &body).await?;
    let status = crate::jobs::status_text(body.status);
    crate::events::emit(
        &state,
        auth.id,
        "application.updated",
        Some("application"),
        Some(app.to_string()),
        json!({"status": status, "message": format!("Logged {} · {}", body.company, body.role)}),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(LoggedApplication { id: app })))
}

#[derive(Deserialize)]
struct AddByUrl {
    url: String,
}

/// "Add job": record the url and queue a fetch+evaluate task for it.
async fn add_job_by_url(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<AddByUrl>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let url = body.url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(AppError::Validation("an http(s) job url is required".into()));
    }
    let job = crate::jobs::add_by_url(&state.db, auth.id, url).await?;
    let app = crate::jobs::open_application(&state.db, auth.id, job).await?;
    crate::queue::enqueue(
        &state.db,
        auth.id,
        "fetch_job",
        json!({ "job": job.to_string() }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "job": job, "application": app }))))
}
