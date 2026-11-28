//! M3.4: score a discovered job against the user's profile + preferences,
//! write the score/reasons onto the application, move the pipeline state, and
//! emit the explain event the UI uses to justify each card.

use crate::error::AppResult;
use crate::requirements::Requirements;
use crate::AppState;
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

/// One `evaluate:{app}` task: profile + requirements in, status out.
/// `predraft`: a watched board alerted on this role, so a shortlist is drafted right away.
pub async fn run(state: &Arc<AppState>, user: Uuid, app: Uuid, predraft: bool) -> AppResult<()> {
    // Load the card and its job. Only discovered/evaluated cards re-score;
    // anything further along is the user's call to move.
    let row = sqlx::query(
        "SELECT a.status, a.job_id, j.title, j.company, j.location \
         FROM applications a JOIN jobs j ON j.id = a.job_id \
         WHERE a.id = $1 AND a.user_id = $2",
    )
    .bind(app)
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else { return Ok(()) };
    let status: String = row.get("status");
    if !matches!(status.as_str(), "discovered" | "evaluated") {
        return Ok(());
    }
    let job: Uuid = row.get("job_id");
    let title: String = row.get("title");
    let company: String = row.get("company");

    let scout = crate::ai::for_user(state, user, crate::ai::Role::Scout).await?;
    let req = crate::requirements::for_job(&state.db, &scout, job).await?;
    let scored = score(state, user, &title, &company, &req).await?;

    // Eligibility floors the score: excluded domains or visa/location blocks
    // make a strong CV fit irrelevant.
    let eligible = scored.eligible && !excluded(state, user, &req).await?;
    let score = if eligible { scored.score } else { scored.score.min(20) };
    let next = next_status(eligible, score);
    sqlx::query(
        "UPDATE applications SET status = $3, score = $4, score_reasons = $5, \
         evaluated_at = now(), updated_at = now() WHERE id = $1 AND user_id = $2",
    )
    .bind(app)
    .bind(user)
    .bind(next)
    .bind(score as i16)
    .bind(json!(scored.reasons))
    .execute(&state.db)
    .await?;
    // Job Hunter's "Prepare for Manual Apply" mode: draft every new shortlist right away.
    // The draft still pauses for approval; nothing is submitted.
    if next == "shortlisted" && (predraft || autonomy(state, user).await?.as_deref() == Some("prepare")) {
        crate::queue::enqueue(&state.db, user, &format!("prepare:{app}"), json!({})).await?;
    }

    crate::events::emit(
        state,
        user,
        "application.evaluated",
        Some("application"),
        Some(app.to_string()),
        json!({
            "score": score,
            "eligible": eligible,
            "status": next,
            "reasons": scored.reasons,
            "message": format!("{title} at {company}: {score}/100 — {}",
                scored.reasons.first().cloned().unwrap_or_else(|| "scored".into())),
        }),
    )
    .await?;
    Ok(())
}

#[derive(Deserialize)]
struct Scored {
    score: u8,
    eligible: bool,
    #[serde(default)]
    reasons: Vec<String>,
}

/// Ask the model for a 0–100 fit score with short reasons. The profile is
/// summarised by section counts + headlines, not the whole dump.
async fn score(
    state: &Arc<AppState>,
    user: Uuid,
    title: &str,
    company: &str,
    req: &Requirements,
) -> AppResult<Scored> {
    let profile: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, text FROM career_facts \
         WHERE user_id = $1 AND deleted_at IS NULL AND kind IN ('summary','skill','role') \
         ORDER BY section, id LIMIT 60",
    )
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    let profile_text = profile
        .iter()
        .map(|(k, t)| format!("{k}: {t}"))
        .collect::<Vec<_>>()
        .join("\n");

    let system = "Score how well the profile fits the job requirements, 0-100. \
        eligible=false only for hard blockers (wrong domain, no work auth, \
        seniority far off). Return ONLY JSON: \
        {\"score\":75,\"eligible\":true,\"reasons\":[\"...\"]} — max 3 reasons, each <12 words.";
    let user_msg = format!(
        "Profile:\n{profile_text}\n\nRole: {title} at {company}\nRequirements: {}",
        serde_json::to_string(req).unwrap_or_default()
    );
    let c = crate::ai::for_user(state, user, crate::ai::Role::Scout).await?.complete(system, &user_msg).await?;
    Ok(parse_scored(&c.text))
}

fn parse_scored(text: &str) -> Scored {
    let s = text.find('{');
    let e = text.rfind('}');
    match (s, e) {
        (Some(s), Some(e)) if e > s => serde_json::from_str(&text[s..=e])
            .unwrap_or(Scored { score: 0, eligible: true, reasons: vec![] }),
        _ => Scored { score: 0, eligible: true, reasons: vec![] },
    }
}

/// `preferences.policy.autonomy`, when set.
async fn autonomy(state: &Arc<AppState>, user: Uuid) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT policy->>'autonomy' FROM preferences WHERE user_id = $1")
        .bind(user)
        .fetch_optional(&state.db)
        .await?
        .flatten())
}

/// Hard blockers from the user's exclusion list + visa/remote needs.
async fn excluded(state: &Arc<AppState>, user: Uuid, req: &Requirements) -> AppResult<bool> {
    let row: Option<(serde_json::Value, serde_json::Value)> = sqlx::query_as(
        "SELECT exclusions, policy FROM preferences WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    let Some((exclusions, policy)) = row else { return Ok(false) };
    let user_ex: Vec<String> = exclusions
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let hit = user_ex.iter().any(|e| {
        req.skills.iter().any(|s| s.eq_ignore_ascii_case(e))
            || req.exclusions.iter().any(|s| s.eq_ignore_ascii_case(e))
    });
    if hit {
        return Ok(true);
    }
    let visa_needed = policy
        .get("visa_needed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(visa_needed && req.visa == Some(false))
}

/// Pipeline decision: eligible+good → shortlisted, eligible+weak → evaluated,
/// ineligible → skipped. (The transition machine in career-core gates user
/// moves; the agent's own ladder is this three-way call.)
fn next_status(eligible: bool, score: u8) -> &'static str {
    if !eligible {
        "skipped"
    } else if score >= 65 {
        "shortlisted"
    } else {
        "evaluated"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_score_json() {
        let s = parse_scored(r#"{"score":82,"eligible":true,"reasons":["rust match"]}"#);
        assert_eq!(s.score, 82);
        assert!(s.eligible);
    }

    #[test]
    fn status_ladder() {
        assert_eq!(next_status(false, 90), "skipped");
        assert_eq!(next_status(true, 30), "evaluated");
        assert_eq!(next_status(true, 80), "shortlisted");
    }

    #[test]
    fn parse_prose_wrapped() {
        let s = parse_scored("Sure! {\"score\": 40, \"eligible\": false}");
        assert_eq!(s.score, 40);
        assert!(!s.eligible);
    }
}
