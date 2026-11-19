//! Profile imports: a batch of extracted candidates the user reviews then applies.

use crate::db::Db;
use crate::error::{AppError, AppResult};
use career_protocol::facts::{self, CandidateDto, FactKind, ImportBatchDto, ProfileSection, RoleMeta};
use sqlx::Row;
use uuid::Uuid;

fn candidate(r: &sqlx::postgres::PgRow) -> CandidateDto {
    let kind = FactKind::from_name(r.get::<&str, _>("kind")).unwrap_or(FactKind::Told);
    let section = match r.get::<&str, _>("section") {
        "contact" => ProfileSection::Contact,
        "summary" => ProfileSection::Summary,
        "experience" => ProfileSection::Experience,
        "skills" => ProfileSection::Skills,
        "education" => ProfileSection::Education,
        "told_user" => ProfileSection::ToldUser,
        _ => ProfileSection::Extras,
    };
    let role_meta: serde_json::Value = r.get("role_meta");
    CandidateDto {
        id: r.get::<Uuid, _>("id").to_string(),
        section,
        kind,
        text: r.get("text"),
        role_meta: serde_json::from_value(role_meta).ok(),
        match_key: r.get("match_key"),
        decision: r.get("decision"),
    }
}

/// Start a batch over a set of source documents; extraction runs in `run_extract`.
pub async fn create_batch(db: &Db, user: Uuid, doc_ids: &[Uuid]) -> AppResult<Uuid> {
    let batch: Uuid = sqlx::query_scalar(
        "INSERT INTO import_batches (user_id, status) VALUES ($1, 'pending') RETURNING id",
    )
    .bind(user)
    .fetch_one(db)
    .await?;
    for doc in doc_ids {
        sqlx::query(
            "INSERT INTO import_batch_documents (batch_id, document_id) \
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(batch)
        .bind(doc)
        .execute(db)
        .await?;
    }
    Ok(batch)
}

/// Insert one extracted candidate.
pub async fn add_candidate(
    db: &Db,
    batch: Uuid,
    user: Uuid,
    kind: FactKind,
    text: &str,
    role_meta: Option<&RoleMeta>,
    answers: Option<&str>,
) -> AppResult<()> {
    let role_org = role_meta.and_then(|m| m.org.as_deref());
    let mk = facts::match_key(kind, text, role_org);
    sqlx::query(
        "INSERT INTO import_candidates \
           (batch_id, user_id, section, kind, text, role_meta, match_key, answers) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(batch)
    .bind(user)
    .bind(kind.section().name())
    .bind(kind.name())
    .bind(text)
    .bind(serde_json::to_value(role_meta.cloned().unwrap_or_default()).unwrap_or_default())
    .bind(&mk)
    .bind(answers)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn get(db: &Db, user: Uuid, batch: Uuid) -> AppResult<ImportBatchDto> {
    let row = sqlx::query("SELECT status, error FROM import_batches WHERE id = $1 AND user_id = $2")
        .bind(batch)
        .bind(user)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;
    let cands = sqlx::query(
        "SELECT id, section, kind, text, role_meta, match_key, decision \
         FROM import_candidates WHERE batch_id = $1 ORDER BY section, id",
    )
    .bind(batch)
    .fetch_all(db)
    .await?;
    Ok(ImportBatchDto {
        id: batch.to_string(),
        status: row.get("status"),
        candidates: cands.iter().map(candidate).collect(),
        error: row.get("error"),
    })
}

/// `accept`/`reject` one pending candidate.
pub async fn decide(
    db: &Db,
    user: Uuid,
    batch: Uuid,
    candidate: Uuid,
    decision: &str,
) -> AppResult<()> {
    if !matches!(decision, "accept" | "reject") {
        return Err(AppError::Validation("decision must be accept|reject".into()));
    }
    sqlx::query(
        "UPDATE import_candidates SET decision = $4 \
         WHERE id = $1 AND batch_id = $2 AND user_id = $3 AND decision = 'pending'",
    )
    .bind(candidate)
    .bind(batch)
    .bind(user)
    .bind(decision)
    .execute(db)
    .await?;
    Ok(())
}

/// Apply accepted candidates into `career_facts` (skipping tombstoned + existing keys),
/// then mark the batch applied. Returns the applied count.
pub async fn apply(db: &Db, user: Uuid, batch: Uuid) -> AppResult<i64> {
    let status: String = sqlx::query_scalar(
        "SELECT status FROM import_batches WHERE id = $1 AND user_id = $2",
    )
    .bind(batch)
    .bind(user)
    .fetch_one(db)
    .await?;
    if status != "reviewed" && status != "extracted" {
        return Err(AppError::Conflict(format!("batch is {status}")));
    }
    // Accept everything still pending, then insert what isn't tombstoned/existing.
    sqlx::query(
        "UPDATE import_candidates SET decision = 'accept' \
         WHERE batch_id = $1 AND user_id = $2 AND decision = 'pending'",
    )
    .bind(batch)
    .bind(user)
    .execute(db)
    .await?;
    let rows = sqlx::query(
        "WITH accepted AS ( \
           SELECT c.section, c.kind, c.text, c.role_meta, c.match_key, c.answers \
           FROM import_candidates c \
           WHERE c.batch_id = $1 AND c.user_id = $2 AND c.decision = 'accept' \
             AND NOT EXISTS (SELECT 1 FROM career_facts f \
                             WHERE f.user_id = $2 AND f.deleted_at IS NOT NULL \
                               AND (f.tombstone_key = c.match_key \
                                    OR f.tombstone_key LIKE c.match_key || '|%' \
                                    OR c.match_key LIKE f.tombstone_key || '|%')) \
         ) \
         INSERT INTO career_facts \
           (user_id, section, kind, text, role_meta, source, user_owned, answers, match_key) \
         SELECT $2, a.section, a.kind, a.text, a.role_meta, 'import', false, a.answers, a.match_key \
         FROM accepted a \
         ON CONFLICT (user_id, match_key) DO NOTHING",
    )
    .bind(batch)
    .bind(user)
    .execute(db)
    .await?;
    let applied = rows.rows_affected() as i64;
    sqlx::query("UPDATE import_batches SET status = 'applied', updated_at = now() WHERE id = $1")
        .bind(batch)
        .execute(db)
        .await?;
    Ok(applied)
}

pub async fn set_status(db: &Db, batch: Uuid, status: &str, error: Option<&str>) -> AppResult<()> {
    sqlx::query("UPDATE import_batches SET status = $2, error = $3, updated_at = now() WHERE id = $1")
        .bind(batch)
        .bind(status)
        .bind(error)
        .execute(db)
        .await?;
    Ok(())
}
