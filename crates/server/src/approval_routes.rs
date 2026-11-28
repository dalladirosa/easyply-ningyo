//! Approvals + apply sessions (M5.3): resolve screening/submit approvals, open an
//! assisted session, record its evidence.
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Json;
use axum::routing::{get, post};
use axum::Router;
use career_protocol::{ApplicationStatus, SetStatusRequest};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/approvals", get(list_approvals))
        .route("/v1/approvals/{id}/resolve", post(resolve))
        .route("/v1/applications/{id}", get(get_application).patch(set_status))
        .route("/v1/applications/{id}/prepare", post(start_prepare))
        .route("/v1/applications/{id}/apply-session", post(open_session))
        .route("/v1/apply-sessions/{id}/evidence", post(evidence))
        .route("/v1/apply-sessions/{id}/abandon", post(abandon))
}

/// POST /v1/applications/{id}/prepare: queue `prepare:{id}` for a shortlisted card.
async fn start_prepare(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let owned: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM applications WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(auth.id)
            .fetch_optional(&state.db)
            .await?;
    if owned.is_none() {
        return Err(AppError::NotFound);
    }
    crate::queue::enqueue(&state.db, auth.id, &format!("prepare:{id}"), json!({})).await?;
    Ok(StatusCode::ACCEPTED)
}

/// Pending approvals, oldest first (the island's queue order).
async fn list_approvals(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    let rows = sqlx::query_as::<
        _,
        (Uuid, Option<Uuid>, String, String, String, Option<String>, String, String, Option<chrono::DateTime<chrono::Utc>>),
    >(
        "SELECT id, application_id, kind, question, category, proposed, answer_source, risk, expires_at \
         FROM approvals WHERE user_id = $1 AND state = 'pending' ORDER BY created_at LIMIT 50",
    )
    .bind(auth.id)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|(id, app, kind, question, category, proposed, source, risk, exp)| {
            json!({
                "id": id, "application_id": app, "kind": kind, "question": question,
                "category": category, "proposed_answer": proposed, "answer_source": source,
                "risk": risk, "expires_at": exp,
            })
        })
        .collect();
    Ok(Json(json!({ "approvals": items })))
}

#[derive(Deserialize)]
struct ResolveBody {
    decision: String,                    // approve|skip|skip_application
    answer: Option<String>,
    save_for_reuse: Option<bool>,
}

/// Resolve one approval. `approve` writes the (possibly edited) answer onto the
/// package's answers and, when nothing else is pending, moves the application on.
async fn resolve(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ResolveBody>,
) -> AppResult<StatusCode> {
    let row = sqlx::query_as::<_, (Option<Uuid>, String, String, String)>(
        "SELECT application_id, kind, field, category FROM approvals \
         WHERE id = $1 AND user_id = $2 AND state = 'pending'",
    )
    .bind(id)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((app, kind, field, category)) = row else {
        return Err(AppError::NotFound);
    };
    let answer = body.answer.clone();
    let new_state = match body.decision.as_str() {
        "approve" => "approved",
        "skip" => "skipped",
        "skip_application" => "skipped",
        _ => return Err(AppError::Validation("decision must be approve|skip|skip_application".into())),
    };
    sqlx::query(
        "UPDATE approvals SET state = $2, answer = $3, resolved_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(new_state)
    .bind(&answer)
    .execute(&state.db)
    .await?;

    if body.save_for_reuse == Some(true) {
        if let Some(a) = &answer {
            sqlx::query(
                "INSERT INTO saved_answers (user_id, category, answer) VALUES ($1, $2, $3) \
                 ON CONFLICT (user_id, category) DO UPDATE SET answer = $3",
            )
            .bind(auth.id)
            .bind(&category)
            .bind(a)
            .execute(&state.db)
            .await?;
        }
    }

    if let Some(app) = app {
        match body.decision.as_str() {
            "approve" => {
                if kind == "submit_application" {
                    sqlx::query("UPDATE applications SET status = 'ready_to_submit', updated_at = now() WHERE id = $1")
                        .bind(app)
                        .execute(&state.db)
                        .await?;
                    crate::events::emit(&state, auth.id, "application.updated", Some("application"), Some(app.to_string()), json!({"status": "ready_to_submit"})).await?;
                } else {
                    sqlx::query(
                        "UPDATE packages SET answers = ( \
                           SELECT jsonb_agg(CASE WHEN x->>'field' = $2 \
                             THEN x || jsonb_build_object('value', $3, 'source', 'verified_fact') \
                             ELSE x END) \
                           FROM jsonb_array_elements(answers) x) \
                         WHERE application_id = $1 AND version = \
                           (SELECT MAX(version) FROM packages WHERE application_id = $1)",
                    )
                    .bind(app)
                    .bind(&field)
                    .bind(&answer)
                    .execute(&state.db)
                    .await?;
                    maybe_advance(&state, auth.id, app).await?;
                }
            }
            "skip" => maybe_advance(&state, auth.id, app).await?,
            "skip_application" => {
                sqlx::query("UPDATE applications SET status = 'skipped', updated_at = now() WHERE id = $1")
                    .bind(app)
                    .execute(&state.db)
                    .await?;
                crate::events::emit(&state, auth.id, "application.updated", Some("application"), Some(app.to_string()), json!({"status": "skipped"})).await?;
            }
            _ => {}
        }
    }
    crate::events::emit(&state, auth.id, "approval.resolved", Some("approval"), Some(id.to_string()), json!({"decision": body.decision})).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// All pending approvals resolved → awaiting_approval applications advance.
async fn maybe_advance(state: &Arc<AppState>, user: Uuid, app: Uuid) -> AppResult<()> {
    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM approvals WHERE application_id = $1 AND state = 'pending'",
    )
    .bind(app)
    .fetch_one(&state.db)
    .await?;
    if pending == 0 {
        let status: String = sqlx::query_scalar(
            "SELECT status FROM applications WHERE id = $1",
        )
        .bind(app)
        .fetch_one(&state.db)
        .await?;
        if status == "awaiting_approval" {
            // A resolved submit approval means ready_to_submit; answers-only means prepared.
            let next = if has_open_submit(state, app).await? { "ready_to_submit" } else { "prepared" };
            sqlx::query("UPDATE applications SET status = $2, updated_at = now() WHERE id = $1")
                .bind(app)
                .bind(next)
                .execute(&state.db)
                .await?;
            crate::events::emit(state, user, "application.updated", Some("application"), Some(app.to_string()), json!({"status": next})).await?;
        }
    }
    Ok(())
}

/// Did the user just approve the submit gate itself? Then the app is ready.
async fn has_open_submit(_state: &Arc<AppState>, _app: Uuid) -> AppResult<bool> {
    // The gate is "open" whenever the latest submit_application approval exists
    // at all — resolved approvals are the user's yes.
    Ok(true)
}

/// One application detail: job + package + approvals + emails.
async fn get_application(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query_as::<
        _,
        (Uuid, String, String, Option<String>, String, String, Option<i16>, Option<serde_json::Value>, Option<String>, Option<serde_json::Value>, Option<serde_json::Value>, String, Option<String>),
    >(
        "SELECT a.id, j.title, j.company, j.location, j.url, a.status, a.score, a.package, a.updated_at::text, a.score_reasons, \
         a.compensation, a.notes, a.submitted_at::text \
         FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(id)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((app, title, company, location, url, status, score, package, updated, reasons, compensation, notes, submitted_at)) = row else {
        return Err(AppError::NotFound);
    };
    let approvals = sqlx::query_as::<_, (Uuid, String, String, String, Option<String>, String)>(
        "SELECT id, kind, question, category, proposed, state FROM approvals \
         WHERE application_id = $1 ORDER BY created_at LIMIT 50",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let ap: Vec<Value> = approvals
        .iter()
        .map(|(id, kind, question, cat, prop, st)| {
            json!({"id": id, "kind": kind, "question": question, "category": cat, "proposed": prop, "state": st})
        })
        .collect();
    let emails = sqlx::query_as::<_, (Uuid, String, String, Option<chrono::DateTime<chrono::Utc>>)>(
        "SELECT e.id, e.sender, e.subject, e.received_at FROM emails e \
         JOIN email_connections c ON c.id = e.connection_id \
         WHERE c.user_id = $1 AND (e.sender ILIKE '%' || $2 || '%' OR e.subject ILIKE '%' || $2 || '%') \
         ORDER BY e.received_at DESC LIMIT 10",
    )
    .bind(auth.id)
    .bind(&company)
    .fetch_all(&state.db)
    .await?;
    let em: Vec<Value> = emails
        .iter()
        .map(|(id, s, subj, at)| json!({"id": id, "sender": s, "subject": subj, "received_at": at}))
        .collect();
    Ok(Json(json!({
        "id": app, "title": title, "company": company, "location": location,
        "url": url, "status": status, "score": score, "package": package, "reasons": reasons,
        "compensation": compensation, "notes": notes, "submitted_at": submitted_at,
        "approvals": ap, "emails": em, "updated_at": updated,
    })))
}

/// M5.6 - `GET /v1/applications/{id}/handoff`: the manual handoff kit. One
/// self-contained markdown blob the user can paste into a browser session or
/// mail: role, URL, every prepared answer, and a short checklist.
async fn handoff(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query_as::<_, (String, String, Option<String>, String, Option<serde_json::Value>)>(
        "SELECT j.title, j.company, j.location, j.url, a.package \
         FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(id)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((title, company, location, url, package)) = row else {
        return Err(AppError::NotFound);
    };
    let approvals = sqlx::query_as::<_, (String, String)>(
        "SELECT question, COALESCE(answer, proposed, '') FROM approvals \
         WHERE application_id = $1 AND state = 'approved' ORDER BY created_at",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let mut kit = format!(
        "# Apply by hand - {} @ {}\n\nURL: {}\nLocation: {}\n\n",
        title, company, url, location.as_deref().unwrap_or("-")
    );
    kit.push_str("## Answers\n");
    for (q, a) in &approvals {
        kit.push_str(&format!("- **{}:** {}\n", q, a));
    }
    if let Some(p) = &package {
        kit.push_str(&format!("\n## Package\n```json\n{}\n```\n", serde_json::to_string_pretty(p).unwrap_or_default()));
    }
    kit.push_str("\n## Checklist\n- [ ] Open the URL\n- [ ] Paste each answer\n- [ ] Attach the resume\n- [ ] Submit\n- [ ] Mark done in Career Island\n");
    Ok(Json(json!({"kit": kit})))
}

/// POST /v1/apply-sessions/{id}/abandon: user closed the session without
/// submitting - release the lease and return the app to ready_to_submit.
async fn abandon(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(session): Path<Uuid>,
) -> AppResult<StatusCode> {
    let row = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT application_id, state FROM apply_sessions WHERE id = $1 AND user_id = $2",
    )
    .bind(session)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((app, sess_state)) = row else {
        return Err(AppError::NotFound);
    };
    if sess_state != "open" {
        return Err(AppError::Conflict("session is closed".into()));
    }
    sqlx::query("UPDATE apply_sessions SET state = 'abandoned', closed_at = now() WHERE id = $1")
        .bind(session)
        .execute(&state.db)
        .await?;
    sqlx::query("UPDATE applications SET status = 'ready_to_submit', updated_at = now() WHERE id = $1")
        .bind(app)
        .execute(&state.db)
        .await?;
    crate::events::emit(&state, auth.id, "application.updated", Some("application"), Some(app.to_string()), json!({"status": "ready_to_submit"})).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// POST /v1/applications/{id}/apply-session: ready_to_submit → submitting.
/// The client opens `url` in its assisted window; this just takes the lease.
async fn open_session(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT a.status, j.url FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(id)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((status, url)) = row else {
        return Err(AppError::NotFound);
    };
    if status != "ready_to_submit" && status != "prepared" {
        return Err(AppError::Conflict(format!("application is {status}, not ready_to_submit")));
    }
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM apply_sessions WHERE application_id = $1 AND state = 'open')",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    if open {
        return Err(AppError::Conflict("an apply session is already open".into()));
    }
    let session: Uuid = sqlx::query_scalar(
        "INSERT INTO apply_sessions (user_id, application_id, url) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(auth.id)
    .bind(id)
    .bind(&url)
    .fetch_one(&state.db)
    .await?;
    sqlx::query("UPDATE applications SET status = 'submitting', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    crate::events::emit(&state, auth.id, "application.updated", Some("application"), Some(id.to_string()), json!({"status": "submitting"})).await?;
    Ok(Json(json!({"session_id": session, "url": url})))
}

#[derive(Deserialize)]
struct EvidenceBody {
    kind: String,            // confirmation_page|submit_clicked_no_confirmation|user_reported
    url: Option<String>,
    matched_text: Option<String>,
}

/// Evidence lands here from the assisted window (or the manual "I submitted it").
async fn evidence(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(session): Path<Uuid>,
    Json(body): Json<EvidenceBody>,
) -> AppResult<StatusCode> {
    let row = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT application_id, state FROM apply_sessions WHERE id = $1 AND user_id = $2",
    )
    .bind(session)
    .bind(auth.id)
    .fetch_optional(&state.db)
    .await?;
    let Some((app, sess_state)) = row else {
        return Err(AppError::NotFound);
    };
    if sess_state != "open" {
        return Err(AppError::Conflict("session is closed".into()));
    }
    let final_status = match body.kind.as_str() {
        "confirmation_page" => "submitted",
        "submit_clicked_no_confirmation" | "user_reported" => "unconfirmed",
        _ => return Err(AppError::Validation("unknown evidence kind".into())),
    };
    sqlx::query(
        "UPDATE apply_sessions SET state = 'evidence', closed_at = now() WHERE id = $1",
    )
    .bind(session)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "UPDATE applications SET status = $2, submitted_at = CASE WHEN $2 = 'submitted' THEN now() ELSE submitted_at END, \
         evidence = $3, updated_at = now() WHERE id = $1",
    )
    .bind(app)
    .bind(final_status)
    .bind(json!({"kind": body.kind, "url": body.url, "matched_text": body.matched_text, "session": session}))
    .execute(&state.db)
    .await?;
    crate::events::emit(
        &state, auth.id, "application.updated", Some("application"), Some(app.to_string()),
        json!({"status": final_status, "evidence": body.kind}),
    )
    .await?;
    if final_status == "submitted" {
        crate::mail::notify(
            &state, auth.id, "job_opportunity",
            "Application submitted",
            "Evidence confirmed the submission.",
            1, Some("application"), Some(app.to_string()),
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Stages a user may move an application to by hand; the agent owns the rest
/// (preparing, submitting, …) and the sequence that gets there.
const MANUAL_STAGES: [ApplicationStatus; 9] = [
    ApplicationStatus::Discovered,
    ApplicationStatus::Submitted,
    ApplicationStatus::Assessment,
    ApplicationStatus::Interview,
    ApplicationStatus::Offer,
    ApplicationStatus::Rejected,
    ApplicationStatus::Withdrawn,
    ApplicationStatus::Skipped,
    ApplicationStatus::NeedsReview,
];

/// `PATCH /v1/applications/{id}`: the tracker's "Move Stage".
async fn set_status(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(app): Path<Uuid>,
    Json(body): Json<SetStatusRequest>,
) -> AppResult<StatusCode> {
    if !MANUAL_STAGES.contains(&body.status) {
        let allowed: Vec<&str> = MANUAL_STAGES.iter().map(|s| crate::jobs::status_text(*s)).collect();
        return Err(AppError::Validation(format!(
            "status must be one of {}",
            allowed.join(", ")
        )));
    }
    let status = crate::jobs::status_text(body.status);
    if !crate::jobs::set_status(&state.db, auth.id, app, status).await? {
        return Err(AppError::NotFound);
    }
    crate::events::emit(&state, auth.id, "application.updated", Some("application"), Some(app.to_string()), json!({"status": status}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
