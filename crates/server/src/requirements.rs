//! M3.3: job description → structured `Requirements` via the AI provider.
//! One call per job, cached on the `jobs.requirements` column — re-evaluations
//! of the same job never re-pay the extraction.

use crate::db::Db;
use crate::error::AppResult;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// What a posting demands, normalised for scoring. All fields best-effort; a
/// weak posting yields empty lists rather than an error.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Requirements {
    pub skills: Vec<String>,
    pub seniority: Option<String>,
    /// ISO-ish free text ("$180k–$220k", "competitive") — matching is done by
    /// the evaluator, not a parsed range.
    pub salary: Option<String>,
    pub location: Option<String>,
    pub remote: Option<bool>,
    pub visa: Option<bool>,
    #[serde(default)]
    pub exclusions: Vec<String>,
}

/// Extract requirements from `description`, with the model provider in
/// `state`. Empty/garbage input returns `Default` instead of failing the task.
pub async fn extract(
    provider: &Arc<dyn crate::ai::Provider>,
    description: &str,
) -> AppResult<Requirements> {
    if description.trim().len() < 40 {
        return Ok(Requirements::default());
    }
    let system = "Read a job posting and return ONLY JSON: \
        {\"skills\":[\"rust\",\"postgres\"],\"seniority\":\"staff\",\"salary\":\"$180k-$220k\",\
        \"location\":\"SF\",\"remote\":true,\"visa\":false,\"exclusions\":[\"on-call\"]}. \
        Lowercase skills; omit keys you can't tell.";
    let user = format!("Job posting:\n{}", &description[..description.len().min(12000)]);
    let completion = provider.complete(system, &user).await?;
    Ok(parse(&completion.text))
}

/// Parse the model's answer; tolerates prose around the JSON object.
fn parse(text: &str) -> Requirements {
    let start = text.find('{');
    let end = text.rfind('}');
    match (start, end) {
        (Some(s), Some(e)) if e > s => {
            serde_json::from_str(&text[s..=e]).unwrap_or_default()
        }
        _ => Requirements::default(),
    }
}

/// Cached requirements for a job row: read the column, else extract+store.
pub async fn for_job(
    db: &Db,
    provider: &Arc<dyn crate::ai::Provider>,
    job: Uuid,
) -> AppResult<Requirements> {
    let row: Option<(Option<serde_json::Value>, String)> =
        sqlx::query_as("SELECT requirements, description FROM jobs WHERE id = $1")
            .bind(job)
            .fetch_optional(db)
            .await?;
    let Some((req, desc)) = row else {
        return Ok(Requirements::default());
    };
    if let Some(v) = req.and_then(|r| r.as_object().cloned().filter(|o| !o.is_empty())) {
        return Ok(serde_json::from_value(serde_json::Value::Object(v)).unwrap_or_default());
    }
    let r = extract(provider, &desc).await?;
    sqlx::query("UPDATE jobs SET requirements = $2 WHERE id = $1")
        .bind(job)
        .bind(serde_json::to_value(&r).unwrap_or_default())
        .execute(db)
        .await?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean_json() {
        let r = parse(r#"{"skills":["rust"],"seniority":"staff","remote":true}"#);
        assert_eq!(r.skills, ["rust"]);
        assert_eq!(r.seniority.as_deref(), Some("staff"));
        assert_eq!(r.remote, Some(true));
    }

    #[test]
    fn tolerates_surrounding_prose() {
        let r = parse("Here is the analysis:\n{\"skills\":[\"sql\"]}\nDone.");
        assert_eq!(r.skills, ["sql"]);
    }

    #[test]
    fn garbage_defaults() {
        assert!(parse("no json here").skills.is_empty());
        assert!(parse("{}").skills.is_empty());
    }
}
