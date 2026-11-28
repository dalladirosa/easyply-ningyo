//! `prepare:{application}` worker (M5.2): deterministic package build.
//!
//! Order per form question: profile fact → saved_answer → AI suggestion →
//! approval. Low-risk answers with a non-AI source resolve inline; everything
//! else parks the application in `awaiting_approval` with `approvals` rows.
//! Demographic fields are never filled — they land on the sheet as
//! "optional, your choice" warnings instead.
use crate::db::Db;
use crate::error::AppResult;
use crate::AppState;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

/// Field name → (category, risk). Anything unlisted is `other`/`sensitive`.
const KNOWN: &[(&str, &str, &str)] = &[
    ("first_name", "identity", "low"),
    ("last_name", "identity", "low"),
    ("email", "identity", "low"),
    ("phone", "identity", "low"),
    ("resume", "resume", "low"),
    ("resume_text", "resume", "low"),
    ("cover_letter", "cover_letter", "low"),
    ("linkedin", "link", "low"),
    ("github", "link", "low"),
    ("website", "link", "low"),
    ("salary", "salary_expected", "sensitive"),
    ("visa", "sponsorship", "legal"),
    ("sponsorship", "sponsorship", "legal"),
    ("authorized", "work_authorization", "legal"),
    ("relocation", "relocation", "low"),
    ("notice", "notice_period", "low"),
];

/// The standard question set for non-Greenhouse postings (Lever/Ashby/URL/email).
const STANDARD_FIELDS: &[&str] = &[
    "first_name", "last_name", "email", "phone", "linkedin", "github", "resume",
];

#[derive(Debug)]
struct Answer {
    field: String,
    label: String,
    category: String,
    risk: String,
    value: Option<String>,
    source: String,
}

/// `payload` may be empty; `kind` carries the application id.
pub async fn run(state: &Arc<AppState>, user: Uuid, app: Uuid) -> AppResult<()> {
    // Re-prepare supersedes any still-open asks; fresh approvals replace them.
    sqlx::query("UPDATE approvals SET state = 'superseded' WHERE application_id = $1 AND state = 'pending'")
        .bind(app)
        .execute(&state.db)
        .await?;
    let job = sqlx::query_as::<_, (String, String, Option<String>, Option<String>, Option<String>)>(
        "SELECT j.title, j.company, j.location, j.url, j.description \
         FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(app)
    .bind(user)
    .fetch_one(&state.db)
    .await?;
    let (title, company, _location, url, desc) = job;
    let url = url.unwrap_or_default();
    let desc = desc.unwrap_or_default();

    // Form fields: Greenhouse questions when the post is a board job, else the
    // standard set. `requirements` holds the extracted question list when known.
    let fields = form_fields(&state.db, user, app, &desc).await?;
    let facts = profile_facts(&state.db, user).await?;
    let saved = saved_answers(&state.db, user).await?;

    let mut answers: Vec<Answer> = vec![];
    let mut pending = 0usize;
    for (field, label, required) in &fields {
        let (category, risk) = classify(field, label);
        let a = resolve_answer(state, user, app, field, label, &category, &risk, *required, &facts, &saved).await?;
        if a.value.is_none() && *required {
            pending += 1;
        }
        answers.push(a);
    }

    let version: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM packages WHERE application_id = $1",
    )
    .bind(app)
    .fetch_one(&state.db)
    .await?;
    let answers_json = serde_json::to_value(
        answers
            .iter()
            .map(|a| json!({
                "field": a.field, "label": a.label, "category": a.category,
                "risk": a.risk, "value": a.value, "source": a.source,
            }))
            .collect::<Vec<_>>(),
    )
    .unwrap_or_default();
    sqlx::query(
        "INSERT INTO packages (application_id, version, answers, warnings, adapter) \
         VALUES ($1, $2, $3, '[]', $4) \
         ON CONFLICT (application_id, version) DO UPDATE SET answers = $3",
    )
    .bind(app)
    .bind(version)
    .bind(&answers_json)
    .bind(if url.contains("greenhouse") { "assisted_greenhouse" } else { "manual" })
    .execute(&state.db)
    .await?;

    let status = if pending > 0 { "awaiting_approval" } else { "prepared" };
    sqlx::query(
        "UPDATE applications SET status = $2, package = $3, updated_at = now() WHERE id = $1",
    )
    .bind(app)
    .bind(status)
    .bind(&answers_json)
    .execute(&state.db)
    .await?;
    crate::events::emit(
        state, user, "application.updated", Some("application"), Some(app.to_string()),
        json!({"status": status, "title": title, "company": company, "pending": pending}),
    )
    .await?;
    // The submit gate is always pending: approving it flips the app to
    // `ready_to_submit` in approval_routes::resolve.
    sqlx::query(
        "INSERT INTO approvals (user_id, application_id, kind, question, category, risk, proposed, answer_source, explanation, expires_at) \
         VALUES ($1, $2, 'submit_application', $3, 'submit', 'low', 'submit', 'verified_fact', \
                 'Review the package, then approve to open the form.', now() + interval '7 days') \
         ON CONFLICT DO NOTHING",
    )
    .bind(user)
    .bind(app)
    .bind(format!("Submit {title} at {company}?"))
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Field catalogue: Greenhouse `questions` when the job post exposes them, else
/// the standard set. `(name, label, required)`.
async fn form_fields(
    db: &Db,
    user: Uuid,
    app: Uuid,
    desc: &str,
) -> AppResult<Vec<(String, String, bool)>> {
    // If requirements extraction saved question metadata, use it.
    let row: Option<Option<serde_json::Value>> = sqlx::query_scalar(
        "SELECT j.requirements->'questions' FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(app)
    .bind(user)
    .fetch_optional(db)
    .await?;
    if let Some(qs) = row.flatten().and_then(|v| v.as_array().cloned()) {
        let mut out = vec![];
        for q in qs {
            let name = q["name"].as_str().unwrap_or_default().to_string();
            if name.is_empty() {
                continue;
            }
            out.push((
                name,
                q["label"].as_str().unwrap_or_default().to_string(),
                q["required"].as_bool().unwrap_or(false),
            ));
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    let _ = desc;
    Ok(STANDARD_FIELDS
        .iter()
        .map(|f| (f.to_string(), title_case(f), true))
        .collect())
}

fn classify(field: &str, label: &str) -> (String, String) {
    let hay = format!("{field} {label}").to_lowercase();
    for (k, cat, risk) in KNOWN {
        if hay.contains(k) {
            return (cat.to_string(), risk.to_string());
        }
    }
    ("other".into(), "sensitive".into())
}

async fn profile_facts(db: &Db, user: Uuid) -> AppResult<Vec<(String, String)>> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT kind, text FROM career_facts WHERE user_id = $1 AND tombstone_key IS NULL",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

async fn saved_answers(db: &Db, user: Uuid) -> AppResult<Vec<(String, String)>> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT category, answer FROM saved_answers WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

async fn resolve_answer(
    state: &Arc<AppState>,
    user: Uuid,
    app: Uuid,
    field: &str,
    label: &str,
    category: &str,
    risk: &str,
    required: bool,
    facts: &[(String, String)],
    saved: &[(String, String)],
) -> AppResult<Answer> {
    let mut a = Answer {
        field: field.to_string(),
        label: label.to_string(),
        category: category.into(),
        risk: risk.into(),
        value: None,
        source: "none".into(),
    };
    // 1. Profile fact: contact fields read the matching kind.
    let fact_hit = match category {
        "identity" => facts
            .iter()
            .find(|(k, _)| k == field || (field.contains("name") && k == "contact"))
            .or_else(|| facts.iter().find(|(k, _)| k == "contact")),
        "link" => facts.iter().find(|(k, t)| k == "link" && t.to_lowercase().contains(field)),
        _ => None,
    };
    if let Some((_, text)) = fact_hit {
        a.value = Some(text.clone());
        a.source = "verified_fact".into();
        return Ok(a);
    }
    // 2. Saved answer for the category.
    if let Some((_, ans)) = saved.iter().find(|(c, _)| c == category) {
        a.value = Some(ans.clone());
        a.source = "saved_answer".into();
        return Ok(a);
    }
    // 3. AI suggestion for required low-risk-or-higher fields.
    if required {
        let mut system = "Answer a job application question from the profile. Return ONLY json \
                          {\"answer\":\"<short answer or ''>\",\"confidence\":0-1}"
            .to_string();
        if let Some(voice) = crate::agent_settings::voice(state, user).await? {
            system.push_str(&format!("\nWrite in the applicant's voice — {voice}"));
        }
        let prof = facts
            .iter()
            .map(|(k, t)| format!("{k}: {t}"))
            .collect::<Vec<_>>()
            .join("\n");
        let user_msg = format!("Question: {label}\nField: {field}\n\nProfile:\n{prof}");
        if let Ok(out) = crate::ai::for_user(state, user, crate::ai::Role::Primary).await?.complete(&system, &user_msg).await {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&unwrap_fence(&out.text)) {
                if let Some(ans) = v["answer"].as_str().filter(|s| !s.is_empty()) {
                    a.value = Some(ans.to_string());
                    a.source = "ai_suggestion".into();
                }
            }
        }
    }
    // 4. Approval when unresolved, or when the risk class always asks.
    let needs_approval = a.value.is_none()
        || risk != "low"
        || a.source == "ai_suggestion";
    if needs_approval && required {
        sqlx::query(
            "INSERT INTO approvals (user_id, application_id, kind, field, question, category, risk, proposed, answer_source, explanation, expires_at) \
             VALUES ($1, $2, 'screening_answer', $3, $4, $5, $6, $7, $8, '', now() + interval '7 days')",
        )
        .bind(user)
        .bind(app)
        .bind(field)
        .bind(label)
        .bind(category)
        .bind(risk)
        .bind(&a.value)
        .bind(&a.source)
        .execute(&state.db)
        .await?;
    }
    Ok(a)
}

fn unwrap_fence(text: &str) -> String {
    let s = text.trim();
    s.strip_prefix("```json")
        .or_else(|| s.strip_prefix("```"))
        .and_then(|r| r.strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(s)
        .to_string()
}

fn title_case(field: &str) -> String {
    field
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
