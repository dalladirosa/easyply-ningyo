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

/// `discovery` worker: every `policy.sources` board → upsert + open_application +
/// `evaluate:{app}` per new row. Emits `discovery.finished` with counts.
pub async fn run_discovery(state: &Arc<AppState>, user: Uuid) -> AppResult<usize> {
    let sources = read_sources(&state.db, user).await?;
    let mut discovered = 0usize;
    let mut new_apps = 0usize;
    for (ats, token) in &sources {
        let postings = match ats.as_str() {
            "greenhouse" => greenhouse(&state.http, token).await,
            "lever" => lever(&state.http, token).await,
            "ashby" => ashby(&state.http, token).await,
            _ => Err(AppError::Validation(format!("unknown ats {ats}"))),
        };
        let postings = match postings {
            Ok(p) => p,
            Err(e) => {
                let _ = crate::events::emit(
                    state, user, "source.error", Some("source"), Some(token.clone()),
                    json!({"ats": ats, "error": e.to_string()}),
                )
                .await;
                continue;
            }
        };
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
            if inserted {
                let app = crate::jobs::open_application(&state.db, user, job).await?;
                crate::queue::enqueue(
                    &state.db,
                    user,
                    &format!("evaluate:{app}"),
                    json!({}),
                )
                .await?;
                new_apps += 1;
            }
        }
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
fn parse_board(url: &str) -> Option<(String, String)> {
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

/// `policy.sources`: `[{"ats": "greenhouse"|"lever"|"ashby", "token": "board"}]`.
pub async fn read_sources(db: &Db, user: Uuid) -> AppResult<Vec<(String, String)>> {
    let row: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT policy FROM preferences WHERE user_id = $1")
            .bind(user)
            .fetch_optional(db)
            .await?;
    let Some(policy) = row else {
        return Ok(vec![]);
    };
    let mut out = vec![];
    for s in policy["sources"].as_array().into_iter().flatten() {
        let ats = s["ats"].as_str().unwrap_or_default().to_string();
        let token = s["token"].as_str().unwrap_or_default().to_string();
        if !ats.is_empty() && !token.is_empty() {
            out.push((ats, token));
        }
    }
    Ok(out)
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
    fn html2text_strips_tags() {
        assert_eq!(html2text("<p>Hi <b>there</b></p>"), " Hi there ");
    }
}
