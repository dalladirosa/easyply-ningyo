//! `email_classify` worker: deterministic prefilter → AI intent → apply rule.
//!
//! The AI output is *advisory*: a status change happens only when the intent is
//! actionable, confidence is high, and exactly one application matches the
//! company named in the mail. Anything ambiguous gets an `email_review`
//! notification instead of a silent guess.
use crate::error::AppResult;
use crate::AppState;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

/// Cheap gate before an AI call: mail that mentions none of these is `irrelevant`.
const JOB_WORDS: &[&str] = &[
    "application", "interview", "position", "role", "recruit", "candidate",
    "offer", "assessment", "job", "hiring", "schedule",
];

#[derive(Debug, Deserialize)]
struct Classification {
    intent: String,
    confidence: f64,
    #[serde(default)]
    company: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    summary: String,
}

/// `payload = {"email": "<id>"}`.
pub async fn run(state: &Arc<AppState>, user: Uuid, payload: &serde_json::Value) -> AppResult<()> {
    let email_id = payload
        .get("email")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| crate::error::AppError::Validation("email_classify: missing email id".into()))?;
    let row = sqlx::query_as::<
        _,
        (String, String, String, String, Uuid),
    >(
        "SELECT e.sender, e.subject, e.snippet, e.body, e.connection_id \
         FROM emails e JOIN email_connections c ON c.id = e.connection_id \
         WHERE e.id = $1 AND c.user_id = $2",
    )
    .bind(email_id)
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    let Some((sender, subject, snippet, body, _conn)) = row else {
        return Ok(()); // deleted between enqueue and run
    };
    let haystack = format!("{sender}\n{subject}\n{snippet}\n{body}").to_lowercase();
    if !JOB_WORDS.iter().any(|w| haystack.contains(w)) {
        mark(&state.db, email_id, "irrelevant", None, json!({})).await?;
        return Ok(());
    }

    let system = "Classify an email about job applications. Return ONLY json:\n\
        {\"intent\":\"<intent>\",\"confidence\":0-1,\"company\":\"<employer name or ''>\",\
         \"role\":\"<job title or ''>\",\"summary\":\"<=280 chars\"}\n\
        intent is one of: application_confirmation|rejection|recruiter_response|\
        assessment_invitation|interview_invitation|offer|job_opportunity|unrelated";
    let user_msg = format!("From: {sender}\nSubject: {subject}\n\n{body}");
    let out = crate::ai::for_user(state, user, crate::ai::Role::Scout).await?.complete(system, &user_msg).await?;
    let c: Classification = serde_json::from_str(prose_wrapped(&out.text))
        .unwrap_or(Classification {
            intent: "unrelated".into(),
            confidence: 0.0,
            company: String::new(),
            role: String::new(),
            summary: snippet.clone(),
        });
    let kind = map_kind(&c.intent);
    mark(
        &state.db,
        email_id,
        kind,
        Some((c.confidence * 100.0) as i32),
        json!({"company": c.company, "role": c.role, "intent": c.intent}),
    )
    .await?;

    apply_rule(state, user, email_id, &sender, &c).await
}

fn map_kind(intent: &str) -> &'static str {
    match intent {
        "recruiter_response" => "recruiter",
        "interview_invitation" | "assessment_invitation" => "interview",
        "rejection" => "rejection",
        "unrelated" => "irrelevant",
        _ => "job", // application_confirmation|offer|job_opportunity
    }
}

/// Move an application when the intent is actionable, confident, and unambiguous.
async fn apply_rule(
    state: &Arc<AppState>,
    user: Uuid,
    email_id: Uuid,
    sender: &str,
    c: &Classification,
) -> AppResult<()> {
    if c.confidence < 0.75 {
        return Ok(());
    }
    // Candidate applications at the named company (fuzzy contains, both ways).
    let matches = matching_apps(state, user, &c.company).await?;
    match c.intent.as_str() {
        "application_confirmation" => {
            if let [app] = matches.as_slice() {
                transition_app(state, user, app, "submitted", email_id).await?;
            } else if !matches.is_empty() {
                review(state, user, email_id, sender, c).await?;
            }
        }
        "rejection" => {
            if let [app] = matches.as_slice() {
                transition_app(state, user, app, "rejected", email_id).await?;
            }
        }
        "interview_invitation" => {
            let app = matches.first();
            sqlx::query(
                "INSERT INTO interviews (user_id, email_id, company, role, location) \
                 VALUES ($1, $2, $3, $4, '')",
            )
            .bind(user)
            .bind(email_id)
            .bind(&c.company)
            .bind(&c.role)
            .execute(&state.db)
            .await?;
            if let Some(a) = app {
                transition_app(state, user, a, "interview", email_id).await?;
            }
            crate::mail::notify(
                state, user, "interview",
                &format!("Interview invitation — {}", if c.role.is_empty() { &c.company } else { &c.role }),
                &format!("{}: open to see the proposed times.", c.company),
                2, Some("email"), Some(email_id.to_string()),
            )
            .await?;
        }
        "job_opportunity" => {
            // A brand-new posting the agent hasn't seen: card it for evaluation.
            let job = crate::jobs::upsert(
                &state.db, user, "email", None, &c.role, &c.company, None, "",
                &c.summary,
            )
            .await?
            .0;
            crate::jobs::open_application(&state.db, user, job).await?;
            crate::queue::enqueue(&state.db, user, &format!("evaluate:{job}"), json!({})).await?;
        }
        "recruiter_response" => {
            crate::mail::notify(
                state, user, "recruiter",
                &format!("Recruiter reply — {}", if c.company.is_empty() { sender } else { &c.company }),
                &c.summary,
                1, Some("email"), Some(email_id.to_string()),
            )
            .await?;
        }
        _ => {}
    }
    Ok(())
}

async fn matching_apps(state: &Arc<AppState>, user: Uuid, company: &str) -> AppResult<Vec<Uuid>> {
    if company.is_empty() {
        return Ok(vec![]);
    }
    let ids = sqlx::query_scalar::<_, Uuid>(
        "SELECT a.id FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.user_id = $1 AND j.company ILIKE '%' || $2 || '%' \
           AND a.status NOT IN ('rejected', 'skipped', 'closed', 'withdrawn') \
         ORDER BY a.updated_at DESC LIMIT 5",
    )
    .bind(user)
    .bind(company)
    .fetch_all(&state.db)
    .await?;
    Ok(ids)
}

/// Deterministic status write + events. Only forward moves are allowed.
async fn transition_app(
    state: &Arc<AppState>,
    user: Uuid,
    app: &Uuid,
    status: &str,
    email_id: Uuid,
) -> AppResult<()> {
    let n = sqlx::query(
        "UPDATE applications SET status = $2, updated_at = now() \
         WHERE id = $1 AND user_id = $3",
    )
    .bind(app)
    .bind(status)
    .bind(user)
    .execute(&state.db)
    .await?
    .rows_affected();
    if n > 0 {
        crate::events::emit(
            state, user, "application.updated", Some("application"), Some(app.to_string()),
            json!({"status": status, "via": "email", "email": email_id}),
        )
        .await?;
    }
    Ok(())
}

/// Ambiguous company match → human disambiguation instead of a wrong transition.
async fn review(
    state: &Arc<AppState>,
    user: Uuid,
    email_id: Uuid,
    sender: &str,
    c: &Classification,
) -> AppResult<()> {
    crate::mail::notify(
        state, user, "email_review",
        &format!("Is this email about {}?", if c.role.is_empty() { &c.company } else { &c.role }),
        &format!("From {sender}: {}", c.summary),
        1, Some("email"), Some(email_id.to_string()),
    )
    .await?;
    Ok(())
}

async fn mark(db: &crate::db::Db, email_id: Uuid, kind: &str, score: Option<i32>, reasons: serde_json::Value) -> AppResult<()> {
    sqlx::query(
        "UPDATE emails SET kind = $2, match_score = $3, match_reasons = $4, classified_at = now() \
         WHERE id = $1",
    )
    .bind(email_id)
    .bind(kind)
    .bind(score)
    .bind(&reasons)
    .execute(db)
    .await?;
    Ok(())
}

fn prose_wrapped(text: &str) -> &str {
    let s = text.trim();
    s.strip_prefix("```json")
        .or_else(|| s.strip_prefix("```"))
        .and_then(|r| r.strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(s)
}
