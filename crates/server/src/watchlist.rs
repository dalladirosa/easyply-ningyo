//! Job Hunter's Watchlist: the boards discovery watches (`preferences.policy.sources`),
//! each with its last check, recently closed roles, role keywords and alert flag; plus
//! resolving any job link — open, closed or a board — to the board behind it.

use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::sources::{fetch_board, parse_board, read_sources, Source};
use crate::AppState;
use axum::{extract::State, http::StatusCode, routing::{get, post}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

const ROLES_MAX: usize = 10;
const ROLE_MAX_CHARS: usize = 60;
const SEEDS_MAX: usize = 5;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/sources", get(list).post(add).patch(update))
        .route("/v1/sources/resolve", post(resolve))
}

fn board_hint() -> AppError {
    AppError::Validation("paste a Greenhouse, Lever or Ashby link (board or job)".into())
}

fn check_roles(roles: &[String]) -> AppResult<Vec<String>> {
    let cleaned: Vec<String> = roles.iter().map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).collect();
    if cleaned.len() > ROLES_MAX || cleaned.iter().any(|r| r.chars().count() > ROLE_MAX_CHARS) {
        return Err(AppError::Validation(format!("watch at most {ROLES_MAX} roles of {ROLE_MAX_CHARS} characters")));
    }
    Ok(cleaned)
}

/// Writes the watched boards back into `preferences.policy.sources`.
async fn write_sources(state: &AppState, user: Uuid, sources: &[Source]) -> AppResult<()> {
    let list: Vec<Value> = sources.iter().map(Source::to_json).collect();
    sqlx::query("INSERT INTO preferences (user_id, policy) VALUES ($1, '{}'::jsonb) ON CONFLICT (user_id) DO NOTHING")
        .bind(user)
        .execute(&state.db)
        .await?;
    sqlx::query(
        "UPDATE preferences SET policy = jsonb_set(COALESCE(policy, '{}'::jsonb), '{sources}', $2, true), \
         updated_at = now() WHERE user_id = $1",
    )
    .bind(user)
    .bind(json!(list))
    .execute(&state.db)
    .await?;
    Ok(())
}

/// `GET /v1/sources` — every watched board with its last check and roles closed this week.
async fn list(State(state): State<Arc<AppState>>, auth: AuthUser) -> AppResult<Json<Value>> {
    let mut items = Vec::new();
    for s in read_sources(&state.db, auth.id).await? {
        type Check = (chrono::DateTime<chrono::Utc>, bool, Option<i32>, Option<String>, Option<chrono::DateTime<chrono::Utc>>, i32, i32);
        let check: Option<Check> = sqlx::query_as(
            "SELECT checked_at, ok, status_code, error, failing_since, open_count, matching_count \
             FROM source_checks WHERE user_id = $1 AND ats = $2 AND token = $3",
        )
        .bind(auth.id)
        .bind(&s.ats)
        .bind(&s.token)
        .fetch_optional(&state.db)
        .await?;
        let closed: Vec<(String, chrono::DateTime<chrono::Utc>, bool)> = sqlx::query_as(
            "SELECT j.title, j.closed_at, EXISTS (SELECT 1 FROM applications a \
               WHERE a.job_id = j.id AND a.status = 'closed' AND a.package IS NOT NULL) \
             FROM jobs j WHERE j.user_id = $1 AND j.source = $2 AND j.board = $3 \
               AND j.closed_at > now() - interval '7 days' ORDER BY j.closed_at DESC LIMIT 3",
        )
        .bind(auth.id)
        .bind(&s.ats)
        .bind(&s.token)
        .fetch_all(&state.db)
        .await?;
        let mut v = s.to_json();
        v["check"] = check.map_or(Value::Null, |(at, ok, code, error, since, open, matching)| {
            json!({"checked_at": at, "ok": ok, "status_code": code, "error": error, "failing_since": since,
                   "open_count": open, "matching_count": matching})
        });
        v["closed"] = json!(closed
            .into_iter()
            .map(|(title, at, draft)| json!({"title": title, "closed_at": at, "draft": draft}))
            .collect::<Vec<_>>());
        items.push(v);
    }
    Ok(Json(json!({ "sources": items })))
}

#[derive(Deserialize)]
struct ResolveBody {
    url: String,
}

/// `POST /v1/sources/resolve {url}` — the board behind a link, whether the listing is still
/// open, and role keywords to seed the watch with (the listing's title when known, then
/// the user's preferred roles).
async fn resolve(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<ResolveBody>,
) -> AppResult<Json<Value>> {
    let url = body.url.trim();
    let (ats, token) = parse_board(url).ok_or_else(board_hint)?;
    let postings = fetch_board(&state.http, &ats, &token).await?;
    // A job link carries a path after the board token; a board link doesn't.
    let job_link = url.split(&format!("/{token}")).nth(1).is_some_and(|rest| rest.trim_matches('/').len() > 1);
    let open = postings
        .iter()
        .find(|p| p.url.trim_end_matches('/') == url.trim_end_matches('/') || p.external_id.as_deref().is_some_and(|id| url.contains(id)));
    let listing = match (job_link, open) {
        (false, _) => "board",
        (true, Some(_)) => "open",
        (true, None) => "closed",
    };
    let known: Option<String> = match open {
        Some(p) => Some(p.title.clone()),
        None => sqlx::query_scalar("SELECT title FROM jobs WHERE user_id = $1 AND url = $2 LIMIT 1")
            .bind(auth.id)
            .bind(url)
            .fetch_optional(&state.db)
            .await?,
    };
    let preferred: Option<Value> = sqlx::query_scalar("SELECT roles FROM preferences WHERE user_id = $1")
        .bind(auth.id)
        .fetch_optional(&state.db)
        .await?;
    let mut roles: Vec<String> = known.iter().cloned().collect();
    for r in preferred.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !roles.iter().any(|x| x.eq_ignore_ascii_case(r)) {
            roles.push(r.to_string());
        }
    }
    roles.truncate(SEEDS_MAX);
    let probe = Source { ats: ats.clone(), token: token.clone(), roles: roles.clone(), ..Default::default() };
    let matching = postings.iter().filter(|p| probe.matches(&p.title)).count();
    let company = postings.first().map_or_else(|| token.clone(), |p| p.company.clone());
    Ok(Json(json!({
        "ats": ats, "token": token, "company": company, "listing": listing, "title": known,
        "open_count": postings.len(), "matching_count": matching, "roles": roles,
    })))
}

#[derive(Deserialize)]
struct Key {
    ats: String,
    token: String,
}

#[derive(Deserialize)]
struct AddBody {
    url: String,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    alert: bool,
    /// "Update URL": the board this one replaces.
    replace: Option<Key>,
}

/// `POST /v1/sources {url, roles, alert, replace?}` — watch the board behind `url` (one
/// listing call proves it is reachable), then queue a sweep.
async fn add(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<AddBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let (ats, token) = parse_board(body.url.trim()).ok_or_else(board_hint)?;
    let roles = check_roles(&body.roles)?;
    let postings = fetch_board(&state.http, &ats, &token).await?;
    let company = postings.first().map(|p| p.company.clone());
    let mut sources = read_sources(&state.db, auth.id).await?;
    if let Some(old) = &body.replace {
        sources.retain(|s| !(s.ats == old.ats && s.token == old.token));
        sqlx::query("DELETE FROM source_checks WHERE user_id = $1 AND ats = $2 AND token = $3")
            .bind(auth.id)
            .bind(&old.ats)
            .bind(&old.token)
            .execute(&state.db)
            .await?;
    }
    let entry = Source { ats: ats.clone(), token: token.clone(), company: company.clone(), roles, alert: body.alert };
    match sources.iter_mut().find(|s| s.ats == ats && s.token == token) {
        Some(existing) => *existing = entry,
        None => sources.push(entry),
    }
    write_sources(&state, auth.id, &sources).await?;
    let _ = crate::queue::enqueue(&state.db, auth.id, "discovery", json!({})).await;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "source": { "ats": ats, "token": token, "company": company }, "jobs": postings.len() })),
    ))
}

#[derive(Deserialize)]
struct UpdateBody {
    ats: String,
    token: String,
    alert: Option<bool>,
    roles: Option<Vec<String>>,
}

/// `PATCH /v1/sources {ats, token, alert?, roles?}` — the bell, or edited role keywords.
async fn update(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpdateBody>,
) -> AppResult<StatusCode> {
    let roles = body.roles.as_deref().map(check_roles).transpose()?;
    let mut sources = read_sources(&state.db, auth.id).await?;
    let s = sources.iter_mut().find(|s| s.ats == body.ats && s.token == body.token).ok_or(AppError::NotFound)?;
    if let Some(a) = body.alert {
        s.alert = a;
    }
    if let Some(r) = roles {
        s.roles = r;
    }
    write_sources(&state, auth.id, &sources).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_trimmed_and_bounded() {
        assert_eq!(check_roles(&[" Design Engineer ".into(), "".into()]).unwrap(), ["Design Engineer"]);
        assert!(check_roles(&vec!["x".to_string(); ROLES_MAX + 1]).is_err());
        assert!(check_roles(&["y".repeat(ROLE_MAX_CHARS + 1)]).is_err());
    }
}
