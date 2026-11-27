//! Job + application domain rows: what source adapters (M3.2) and the queue
//! workers write, what the snapshot and board endpoints read.

use crate::db::Db;
use crate::error::AppResult;
use career_protocol::{
    ApplicationStatus, ApplicationSummary, BoardColumn, Compensation, LogApplicationRequest,
    StageEvent,
};
use std::collections::HashMap;
use sqlx::Row;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct JobRow {
    pub id: Uuid,
    pub source: String,
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub url: String,
    pub description: String,
}

/// Upsert a discovered posting; `(user, match_key)` is the dedupe key so a
/// second discovery run doesn't double the board. Returns existing rows too.
pub async fn upsert(
    db: &Db,
    user: Uuid,
    source: &str,
    external_id: Option<&str>,
    title: &str,
    company: &str,
    location: Option<&str>,
    url: &str,
    description: &str,
) -> AppResult<(Uuid, bool /*inserted*/)> {
    let key = match_key(title, company, url);
    let row = sqlx::query(
        "INSERT INTO jobs (user_id, source, external_id, title, company, location, url, description, match_key) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
         ON CONFLICT (user_id, match_key) DO UPDATE SET seen_at = now() \
         RETURNING id, (xmax = 0) AS inserted",
    )
    .bind(user)
    .bind(source)
    .bind(external_id)
    .bind(title)
    .bind(company)
    .bind(location)
    .bind(url)
    .bind(description)
    .bind(&key)
    .fetch_one(db)
    .await?;
    Ok((row.get::<Uuid, _>("id"), row.get::<bool, _>("inserted")))
}

/// Stable dedupe string: normalised url when present, title|company fallback.
fn match_key(title: &str, company: &str, url: &str) -> String {
    let norm = |s: &str| {
        s.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if !url.is_empty() {
        let u = url.trim_end_matches('/').to_lowercase();
        if !u.is_empty() {
            return format!("url:{u}");
        }
    }
    format!("tc:{}|{}", norm(company), norm(title))
}

/// Open (or find) the board card for a job; idempotent on `(user, job)`.
pub async fn open_application(db: &Db, user: Uuid, job: Uuid) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO applications (user_id, job_id) VALUES ($1,$2) \
         ON CONFLICT (user_id, job_id) DO UPDATE SET updated_at = applications.updated_at \
         RETURNING id",
    )
    .bind(user)
    .bind(job)
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// Returns `false` when the application isn't the user's (nothing changed).
pub async fn set_status(
    db: &Db,
    user: Uuid,
    app: Uuid,
    status: &str,
) -> AppResult<bool> {
    let done = sqlx::query(
        "UPDATE applications SET status = $3, updated_at = now() \
         WHERE id = $1 AND user_id = $2",
    )
    .bind(app)
    .bind(user)
    .bind(status)
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Quick Log: find or create the posting and its card, then record the user's own
/// submission on it. `submitted_at` lands on `applied_on` in `tz` (now when that's today or
/// later) so it counts toward that day's momentum; the note is appended to earlier notes.
pub async fn log_application(
    db: &Db,
    user: Uuid,
    tz: &str,
    req: &LogApplicationRequest,
) -> AppResult<Uuid> {
    let url = req.url.as_deref().unwrap_or("");
    let (job, _) = upsert(db, user, "manual", None, &req.role, &req.company, req.location.as_deref(), url, "").await?;
    if req.location.is_some() {
        sqlx::query("UPDATE jobs SET location = $3 WHERE id = $1 AND user_id = $2")
            .bind(job)
            .bind(user)
            .bind(req.location.as_deref())
            .execute(db)
            .await?;
    }
    let app = open_application(db, user, job).await?;
    let compensation = req.compensation.as_ref().map(serde_json::to_value).transpose()?;
    sqlx::query(
        "UPDATE applications SET status = $3, \
           submitted_at = CASE WHEN $4 >= (now() AT TIME ZONE $5)::date THEN now() \
                               ELSE ($4 + time '12:00') AT TIME ZONE $5 END, \
           compensation = COALESCE($6, compensation), \
           notes = CASE WHEN $7::text IS NULL THEN notes \
                        WHEN notes = '' THEN $7 \
                        ELSE notes || E'\\n' || $7 END, \
           updated_at = now() \
         WHERE id = $1 AND user_id = $2",
    )
    .bind(app)
    .bind(user)
    .bind(status_text(req.status))
    .bind(req.applied_on)
    .bind(tz)
    .bind(compensation)
    .bind(req.note.as_deref())
    .execute(db)
    .await?;
    Ok(app)
}

/// The most recently touched cards for the island snapshot (top 50), each with its
/// status history from the `application.updated` events.
pub async fn list_applications(
    db: &Db,
    user: Uuid,
    limit: i64,
) -> AppResult<Vec<ApplicationSummary>> {
    let rows = sqlx::query(
        "SELECT a.id, a.status, a.score, a.notes, a.compensation, a.updated_at, \
                j.company, j.title, j.location, j.url \
         FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.user_id = $1 \
         ORDER BY a.updated_at DESC LIMIT $2",
    )
    .bind(user)
    .bind(limit)
    .fetch_all(db)
    .await?;
    let ids: Vec<String> = rows.iter().map(|r| r.get::<Uuid, _>("id").to_string()).collect();
    let mut timelines = timelines(db, user, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let status = parse_status(&r.get::<String, _>("status"));
            let notes: String = r.get("notes");
            ApplicationSummary {
                id,
                company: r.get("company"),
                role: r.get("title"),
                location: r.get("location"),
                status,
                column: BoardColumn::of(status),
                score: r.get::<Option<i16>, _>("score").and_then(|s| u8::try_from(s).ok()),
                updated_at: r.get("updated_at"),
                stage_label: None,
                url: Some(r.get::<String, _>("url")).filter(|u| !u.is_empty()),
                compensation: r
                    .get::<Option<serde_json::Value>, _>("compensation")
                    .and_then(|v| serde_json::from_value::<Compensation>(v).ok()),
                next_step: None,
                notes: Some(notes.trim().to_string()).filter(|n| !n.is_empty()),
                timeline: timelines.remove(&id.to_string()).unwrap_or_default(),
            }
        })
        .collect())
}

/// Status changes per application id, oldest first, in one query.
async fn timelines(
    db: &Db,
    user: Uuid,
    ids: &[String],
) -> AppResult<HashMap<String, Vec<StageEvent>>> {
    let rows = sqlx::query(
        "SELECT entity_id, payload->>'status' AS status, created_at FROM events \
         WHERE user_id = $1 AND kind = 'application.updated' AND entity_id = ANY($2) \
           AND payload ? 'status' \
         ORDER BY seq",
    )
    .bind(user)
    .bind(ids)
    .fetch_all(db)
    .await?;
    let mut out: HashMap<String, Vec<StageEvent>> = HashMap::new();
    for r in rows {
        out.entry(r.get("entity_id")).or_default().push(StageEvent {
            status: parse_status(&r.get::<String, _>("status")),
            label: None,
            at: r.get("created_at"),
        });
    }
    Ok(out)
}

/// Wire enum → DB text (the inverse of `parse_status`).
pub fn status_text(s: ApplicationStatus) -> &'static str {
    use ApplicationStatus as A;
    match s {
        A::Discovered => "discovered",
        A::Evaluated => "evaluated",
        A::Shortlisted => "shortlisted",
        A::Preparing => "preparing",
        A::AwaitingApproval => "awaiting_approval",
        A::Prepared => "prepared",
        A::ReadyToSubmit => "ready_to_submit",
        A::Submitting => "submitting",
        A::Submitted => "submitted",
        A::Unconfirmed => "unconfirmed",
        A::ManualHandoff => "manual_handoff",
        A::Assessment => "assessment",
        A::Interview => "interview",
        A::Offer => "offer",
        A::Rejected => "rejected",
        A::Skipped => "skipped",
        A::Failed => "failed",
        A::NeedsReview => "needs_review",
        A::Withdrawn => "withdrawn",
        A::Closed => "closed",
    }
}

/// DB text → wire enum; unknown strings degrade to `NeedsReview`.
fn parse_status(s: &str) -> ApplicationStatus {
    use ApplicationStatus as A;
    match s {
        "discovered" => A::Discovered,
        "evaluated" => A::Evaluated,
        "shortlisted" => A::Shortlisted,
        "preparing" => A::Preparing,
        "awaiting_approval" => A::AwaitingApproval,
        "prepared" => A::Prepared,
        "ready_to_submit" => A::ReadyToSubmit,
        "submitting" => A::Submitting,
        "submitted" => A::Submitted,
        "unconfirmed" => A::Unconfirmed,
        "manual_handoff" => A::ManualHandoff,
        "assessment" => A::Assessment,
        "interview" => A::Interview,
        "offer" => A::Offer,
        "rejected" => A::Rejected,
        "skipped" => A::Skipped,
        "failed" => A::Failed,
        "withdrawn" => A::Withdrawn,
        "closed" => A::Closed,
        _ => A::NeedsReview,
    }
}

/// A url the user pasted on the "Add job" page: queued for a fetch task.
pub async fn add_by_url(db: &Db, user: Uuid, url: &str) -> AppResult<Uuid> {
    let (job, _) = upsert(db, user, "url", None, "(fetching…)", "", None, url, "").await?;
    Ok(job)
}
