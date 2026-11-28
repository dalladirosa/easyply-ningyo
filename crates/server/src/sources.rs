//! M3.2 source adapters: Greenhouse / Lever / Ashby public board JSON, plus
//! generic-URL and pasted-text ingestion.
//!
//! Each adapter maps an API item into `jobs::upsert` arguments. Boards come from
//! `preferences.policy.sources` (`[{ats, token}]`), configured via the
//! `PUT /v1/preferences` free-form policy JSON (or seeded directly).
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::AppState;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Posting {
    pub external_id: Option<String>,
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub url: String,
    pub description: String,
}

/// A watched board from `preferences.policy.sources`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    pub ats: String,
    pub token: String,
    /// Display name, from the board when it was added.
    pub company: Option<String>,
    /// Role keywords to watch for; empty watches every role.
    pub roles: Vec<String>,
    /// Notify and pre-draft when a matching role opens.
    pub alert: bool,
}

impl Source {
    pub fn from_json(v: &serde_json::Value) -> Option<Source> {
        let ats = v["ats"].as_str().filter(|s| !s.is_empty())?.to_string();
        let token = v["token"].as_str().filter(|s| !s.is_empty())?.to_string();
        Some(Source {
            ats,
            token,
            company: v["company"].as_str().map(str::to_string),
            roles: v["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect(),
            alert: v["alert"].as_bool().unwrap_or(false),
        })
    }

    pub fn to_json(&self) -> serde_json::Value {
        json!({"ats": self.ats, "token": self.token, "company": self.company, "roles": self.roles, "alert": self.alert})
    }

    /// Whether a posting title is one of the watched roles (case-insensitive substring).
    pub fn matches(&self, title: &str) -> bool {
        let t = title.to_lowercase();
        self.roles.is_empty() || self.roles.iter().any(|r| t.contains(&r.to_lowercase()))
    }
}

/// Every posting on a board, by its adapter.
pub async fn fetch_board(http: &reqwest::Client, ats: &str, token: &str) -> AppResult<Vec<Posting>> {
    match ats {
        "greenhouse" => greenhouse(http, token).await,
        "lever" => lever(http, token).await,
        "ashby" => ashby(http, token).await,
        _ => Err(AppError::Validation(format!("unknown ats {ats}"))),
    }
}

/// The HTTP status inside an adapter error ("…: HTTP 404 Not Found" -> 404).
pub fn status_of(err: &AppError) -> Option<i32> {
    let msg = err.to_string();
    let rest = msg.split("HTTP ").nth(1)?;
    rest.get(..3)?.parse().ok()
}

pub struct FetchedJob {
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub url: String,
    pub description: String,
}

/// `boards.greenhouse.io/{token}` / `boards-api.greenhouse.io/v1/boards/{token}/jobs`.
pub async fn greenhouse(http: &reqwest::Client, token: &str) -> AppResult<Vec<Posting>> {
    let url = format!("https://boards-api.greenhouse.io/v1/boards/{token}/jobs?content=true");
    let v = get_json(http, &url).await?;
    let company = v["name"].as_str().unwrap_or(token).to_string();
    let mut out = vec![];
    for j in v["jobs"].as_array().into_iter().flatten() {
        let title = j["title"].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            continue;
        }
        let desc = j["content"].as_str().unwrap_or_default().to_string();
        out.push(Posting {
            external_id: j["id"].as_u64().map(|n| n.to_string()),
            title,
            company: j["company_name"].as_str().map_or(company.clone(), str::to_string),
            location: j["location"]["name"].as_str().map(str::to_string),
            url: j["absolute_url"].as_str().unwrap_or_default().to_string(),
            description: html2text(&desc),
        });
    }
    Ok(out)
}

/// `api.lever.co/v0/postings/{site}?mode=json`.
pub async fn lever(http: &reqwest::Client, site: &str) -> AppResult<Vec<Posting>> {
    let url = format!("https://api.lever.co/v0/postings/{site}?mode=json");
    let v = get_json(http, &url).await?;
    let mut out = vec![];
    for j in v.as_array().into_iter().flatten() {
        let title = j["text"].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            continue;
        }
        let desc = format!(
            "{}\n{}",
            j["descriptionPlain"].as_str().unwrap_or_default(),
            j["additionalPlain"].as_str().unwrap_or_default()
        );
        out.push(Posting {
            external_id: j["id"].as_str().map(str::to_string),
            title,
            company: site.to_string(),
            location: j["categories"]["location"].as_str().map(str::to_string),
            url: j["hostedUrl"].as_str().unwrap_or_default().to_string(),
            description: desc,
        });
    }
    Ok(out)
}

/// `api.ashbyhq.com/posting-api/job-board/{board}`.
pub async fn ashby(http: &reqwest::Client, board: &str) -> AppResult<Vec<Posting>> {
    let url = format!("https://api.ashbyhq.com/posting-api/job-board/{board}");
    let v = get_json(http, &url).await?;
    let mut out = vec![];
    for j in v["jobs"].as_array().into_iter().flatten() {
        let title = j["title"].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            continue;
        }
        out.push(Posting {
            external_id: j["id"].as_str().map(str::to_string),
            title,
            company: j["organizationName"].as_str().map_or(board.to_string(), str::to_string),
            location: j["location"].as_str().map(str::to_string),
            url: j["jobUrl"].as_str().unwrap_or_default().to_string(),
            description: j["descriptionPlain"].as_str().unwrap_or_default().to_string(),
        });
    }
    Ok(out)
}

/// Identify the adapter for a user-supplied source URL, or refuse non-board URLs.
pub async fn fetch_by_url(http: &reqwest::Client, url: &str) -> AppResult<FetchedJob> {
    if let Some(token) = take_segment(url, &["boards.greenhouse.io", "job-boards.greenhouse.io"]) {
        let postings = greenhouse(http, &token).await?;
        let _ = postings;
        return Ok(FetchedJob {
            title: token.clone(),
            company: token,
            location: None,
            url: url.to_string(),
            description: String::new(),
        });
    }
    Err(AppError::Validation(format!("unsupported job url: {url}")))
}

fn take_segment(url: &str, hosts: &[&str]) -> Option<String> {
    for h in hosts {
        if let Some(rest) = url.split(&format!("{h}/")).nth(1) {
            let seg = rest.split('/').next()?.to_string();
            if !seg.is_empty() {
                return Some(seg);
            }
        }
    }
    None
}

async fn get_json(http: &reqwest::Client, url: &str) -> AppResult<serde_json::Value> {
    let resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("{url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Upstream(format!("{url}: HTTP {}", resp.status())));
    }
    resp.json().await.map_err(|e| AppError::Upstream(format!("{url}: {e}")))
}

/// Very small html→text: drop tags, collapse whitespace, keep ≤20k chars.
fn html2text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut last_ws = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_ws {
                    out.push(' ');
                    last_ws = true;
                }
            }
            _ if in_tag => {}
            c if c.is_whitespace() => {
                if !last_ws {
                    out.push(' ');
                    last_ws = true;
                }
            }
            c => {
                out.push(c);
                last_ws = false;
            }
        }
    }
    out.chars().take(20_000).collect()
}

// ---------- orchestration ----------

/// Records a board check: a failure keeps the last counts and when failing started.
async fn record_check(db: &Db, user: Uuid, src: &Source, result: Result<(usize, usize), &AppError>) -> AppResult<()> {
    let (ok, code, error, open, matching) = match result {
        Ok((open, matching)) => (true, None, None, open as i32, matching as i32),
        Err(e) => (false, status_of(e), Some(e.to_string()), 0, 0),
    };
    sqlx::query(
        "INSERT INTO source_checks (user_id, ats, token, checked_at, ok, status_code, error, failing_since, open_count, matching_count) \
         VALUES ($1, $2, $3, now(), $4, $5, $6, CASE WHEN $4 THEN NULL ELSE now() END, $7, $8) \
         ON CONFLICT (user_id, ats, token) DO UPDATE SET checked_at = now(), ok = $4, status_code = $5, error = $6, \
           failing_since = CASE WHEN $4 THEN NULL ELSE COALESCE(source_checks.failing_since, now()) END, \
           open_count = CASE WHEN $4 THEN $7 ELSE source_checks.open_count END, \
           matching_count = CASE WHEN $4 THEN $8 ELSE source_checks.matching_count END",
    )
    .bind(user)
    .bind(&src.ats)
    .bind(&src.token)
    .bind(ok)
    .bind(code)
    .bind(error)
    .bind(open)
    .bind(matching)
    .execute(db)
    .await?;
    Ok(())
}

/// Statuses whose unsubmitted draft is archived when the role closes. `submitting` is left
/// alone: a submission in flight obeys only its session.
const ARCHIVABLE: [&str; 9] = [
    "discovered", "evaluated", "shortlisted", "needs_review", "preparing",
    "awaiting_approval", "prepared", "ready_to_submit", "manual_handoff",
];

/// Roles from this board that are no longer listed: mark them closed and archive their
/// unsubmitted applications (status `closed`; the drafted package is kept).
pub async fn close_missing(state: &Arc<AppState>, user: Uuid, src: &Source, listed: &[String]) -> AppResult<usize> {
    let closed: Vec<(Uuid, String, String)> = sqlx::query_as(
        "UPDATE jobs SET closed_at = now() WHERE user_id = $1 AND source = $2 AND board = $3 \
           AND closed_at IS NULL AND external_id IS NOT NULL AND NOT (external_id = ANY($4)) \
         RETURNING id, title, company",
    )
    .bind(user)
    .bind(&src.ats)
    .bind(&src.token)
    .bind(listed)
    .fetch_all(&state.db)
    .await?;
    for (job, title, company) in &closed {
        let archived: Vec<(Uuid, bool)> = sqlx::query_as(
            "UPDATE applications SET status = 'closed', updated_at = now() \
             WHERE job_id = $1 AND user_id = $2 AND status = ANY($3) RETURNING id, package IS NOT NULL",
        )
        .bind(job)
        .bind(user)
        .bind(&ARCHIVABLE[..])
        .fetch_all(&state.db)
        .await?;
        for (app, _) in &archived {
            sqlx::query("UPDATE approvals SET state = 'superseded' WHERE application_id = $1 AND state = 'pending'")
                .bind(app)
                .execute(&state.db)
                .await?;
        }
        let draft = archived.iter().any(|(_, d)| *d);
        crate::events::emit(
            state, user, "job.closed", Some("job"), Some(job.to_string()),
            json!({"title": title, "company": company, "archived": archived.len(), "draft": draft,
                   "message": format!("{company} — {title} closed{}", if draft { "; unsubmitted draft archived" } else { "" })}),
        )
        .await?;
    }
    Ok(closed.len())
}

/// `discovery` worker: every watched board → record the check, upsert its postings,
/// `evaluate:{app}` per new row (pre-drafted when an alerting board's role matches), and
/// close roles that left the board. Emits `discovery.finished` with counts.
pub async fn run_discovery(state: &Arc<AppState>, user: Uuid) -> AppResult<usize> {
    let sources = read_sources(&state.db, user).await?;
    let mut discovered = 0usize;
    let mut new_apps = 0usize;
    for src in &sources {
        let (ats, token) = (&src.ats, &src.token);
        let postings = match fetch_board(&state.http, ats, token).await {
            Ok(p) => p,
            Err(e) => {
                record_check(&state.db, user, src, Err(&e)).await?;
                let _ = crate::events::emit(
                    state, user, "source.error", Some("source"), Some(token.clone()),
                    json!({"ats": ats, "error": e.to_string(), "status": status_of(&e)}),
                )
                .await;
                continue;
            }
        };
        let matching = postings.iter().filter(|p| src.matches(&p.title)).count();
        record_check(&state.db, user, src, Ok((postings.len(), matching))).await?;
        let listed: Vec<String> = postings.iter().filter_map(|p| p.external_id.clone()).collect();
        for p in postings {
            discovered += 1;
            let (job, inserted) = crate::jobs::upsert(
                &state.db,
                user,
                ats,
                p.external_id.as_deref(),
                &p.title,
                &p.company,
                p.location.as_deref(),
                &p.url,
                &p.description,
            )
            .await?;
            // Tag the board (and reopen a role that came back).
            sqlx::query("UPDATE jobs SET board = $2, closed_at = NULL WHERE id = $1")
                .bind(job)
                .bind(token)
                .execute(&state.db)
                .await?;
            if inserted {
                let app = crate::jobs::open_application(&state.db, user, job).await?;
                let predraft = src.alert && src.matches(&p.title);
                crate::queue::enqueue(
                    &state.db,
                    user,
                    &format!("evaluate:{app}"),
                    json!({ "predraft": predraft }),
                )
                .await?;
                if predraft {
                    let company = src.company.clone().unwrap_or_else(|| p.company.clone());
                    crate::mail::notify(
                        state, user, "watch.match", &format!("{company} opened a role you watch"), &p.title, 1,
                        Some("application"), Some(app.to_string()),
                    )
                    .await?;
                }
                new_apps += 1;
            }
        }
        close_missing(state, user, src, &listed).await?;
    }
    crate::events::emit(
        state,
        user,
        "discovery.finished",
        Some("agent"),
        None,
        json!({"discovered": discovered, "new": new_apps, "sources": sources.len()}),
    )
    .await?;
    Ok(discovered)
}

/// `fetch_job` worker: complete the stub `jobs` row `add_by_url` made, by
/// parsing the URL's board API when possible.
pub async fn run_fetch_job(state: &Arc<AppState>, user: Uuid, payload: &serde_json::Value) -> AppResult<()> {
    let job = payload
        .get("job")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok());
    let Some(job) = job else {
        return Ok(());
    };
    let (url, source): (String, String) = sqlx::query_as(
        "SELECT url, source FROM jobs WHERE id = $1 AND user_id = $2",
    )
    .bind(job)
    .bind(user)
    .fetch_one(&state.db)
    .await?;

    // Only board URLs get a real fetch today; generic pages keep the stub
    // ("Fetching..." → the job is still scored on the stub fields).
    if source == "url" {
        if let Some((ats, token)) = parse_board(&url) {
            let postings = match ats.as_str() {
                "greenhouse" => greenhouse(&state.http, &token).await?,
                "lever" => lever(&state.http, &token).await?,
                _ => ashby(&state.http, &token).await?,
            };
            if let Some(p) = postings.into_iter().find(|p| p.url == url) {
                sqlx::query(
                    "UPDATE jobs SET title = $2, company = $3, location = $4, description = $5, \
                     external_id = COALESCE($6, external_id), source = $7 WHERE id = $1",
                )
                .bind(job)
                .bind(&p.title)
                .bind(&p.company)
                .bind(&p.location)
                .bind(&p.description)
                .bind(&p.external_id)
                .bind(ats)
                .execute(&state.db)
                .await?;
            }
        }
    }
    crate::events::emit(
        state, user, "job.fetched", Some("job"), Some(job.to_string()), json!({}),
    )
    .await?;
    Ok(())
}

/// `(ats, board-token)` when the URL is a known public board.
pub fn parse_board(url: &str) -> Option<(String, String)> {
    for (host, ats) in [
        ("boards.greenhouse.io", "greenhouse"),
        ("job-boards.greenhouse.io", "greenhouse"),
        ("jobs.lever.co", "lever"),
        ("jobs.ashbyhq.com", "ashby"),
    ] {
        if url.contains(host) {
            return take_segment(url, &[host]).map(|t| (ats.to_string(), t));
        }
    }
    None
}

/// `policy.sources`: `[{"ats": "greenhouse"|"lever"|"ashby", "token": "board", "company",
/// "roles": [..], "alert": bool}]`; entries without ats/token are ignored.
pub async fn read_sources(db: &Db, user: Uuid) -> AppResult<Vec<Source>> {
    let row: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT policy FROM preferences WHERE user_id = $1")
            .bind(user)
            .fetch_optional(db)
            .await?;
    Ok(row
        .map(|policy| policy["sources"].as_array().into_iter().flatten().filter_map(Source::from_json).collect())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_board_hosts() {
        assert_eq!(
            parse_board("https://boards.greenhouse.io/anthropic/jobs/123"),
            Some(("greenhouse".into(), "anthropic".into()))
        );
        assert_eq!(
            parse_board("https://jobs.lever.co/acme/abc"),
            Some(("lever".into(), "acme".into()))
        );
        assert_eq!(parse_board("https://example.com/jobs/1"), None);
    }

    #[test]
    fn sources_match_watched_roles() {
        let s = Source::from_json(&json!({"ats": "greenhouse", "token": "figma", "roles": ["Design Engineer", "product designer"], "alert": true})).unwrap();
        assert!(s.alert && s.matches("Staff Design Engineer") && s.matches("Senior Product Designer, Growth"));
        assert!(!s.matches("Backend Engineer"));
        let all = Source::from_json(&json!({"ats": "lever", "token": "acme"})).unwrap();
        assert!(all.matches("Anything") && !all.alert, "no roles watches every role; alerts default off");
        assert!(Source::from_json(&json!({"ats": "lever"})).is_none());
        assert_eq!(Source::from_json(&s.to_json()), Some(s));
    }

    #[test]
    fn status_codes_come_out_of_adapter_errors() {
        assert_eq!(status_of(&AppError::Upstream("https://x/y: HTTP 404 Not Found".into())), Some(404));
        assert_eq!(status_of(&AppError::Upstream("https://x/y: connection refused".into())), None);
    }

    #[test]
    fn html2text_strips_tags() {
        assert_eq!(html2text("<p>Hi <b>there</b></p>"), " Hi there ");
    }
}
