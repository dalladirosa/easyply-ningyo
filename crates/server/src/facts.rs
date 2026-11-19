//! `career_facts` queries. Facts are scoped to a user; `match_key` makes re-imports
//! idempotent, `tombstone_key`/`deleted_at` make deletes sticky across re-imports.

use crate::db::Db;
use crate::error::{AppError, AppResult};
use career_protocol::facts::{
    self, FactDto, FactKind, NewFactDto, ProfileSection, RoleMeta,
};
use sqlx::Row;
use uuid::Uuid;

fn row_to_dto(r: &sqlx::postgres::PgRow) -> FactDto {
    let kind = FactKind::from_name(r.get::<&str, _>("kind")).unwrap_or(FactKind::Told);
    let section_name: &str = r.get("section");
    let section = section_for(kind, section_name);
    let role_meta: serde_json::Value = r.get("role_meta");
    FactDto {
        id: r.get("id"),
        section,
        kind,
        text: r.get("text"),
        role_meta: serde_json::from_value(role_meta).ok().filter(|m: &RoleMeta| {
            m.org.is_some() || m.title.is_some() || m.dates.is_some() || m.role_ref.is_some()
        }),
        source: r.get("source"),
        user_owned: r.get("user_owned"),
        differs: r.get("differs"),
        answers: r.get("answers"),
    }
}

fn section_for(kind: FactKind, stored: &str) -> ProfileSection {
    // `section` is stored but we trust the kind's canonical section when they drift.
    match stored {
        "contact" => ProfileSection::Contact,
        "summary" => ProfileSection::Summary,
        "experience" => ProfileSection::Experience,
        "skills" => ProfileSection::Skills,
        "education" => ProfileSection::Education,
        "told_user" => ProfileSection::ToldUser,
        "extras" => ProfileSection::Extras,
        _ => kind.section(),
    }
}

/// All live facts for the user's profile page.
pub async fn list(db: &Db, user: Uuid) -> AppResult<Vec<FactDto>> {
    let rows = sqlx::query(
        "SELECT id, section, kind, text, role_meta, source, user_owned, differs, answers \
         FROM career_facts WHERE user_id = $1 AND deleted_at IS NULL \
         ORDER BY section, id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(row_to_dto).collect())
}

/// Tombstoned match/tombstone keys (never resurrected by re-import).
pub async fn tombstones(db: &Db, user: Uuid) -> AppResult<Vec<String>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT tombstone_key FROM career_facts \
         WHERE user_id = $1 AND deleted_at IS NOT NULL AND tombstone_key IS NOT NULL",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

fn meta_of(new: &NewFactDto) -> (Option<String>, serde_json::Value) {
    let meta = new.role_meta.clone().unwrap_or_default();
    let role_org = meta.org.clone();
    (role_org, serde_json::to_value(&meta).unwrap_or_default())
}

/// Insert (or upsert on match_key) a fact. Returns the row.
pub async fn insert(db: &Db, user: Uuid, new: &NewFactDto) -> AppResult<FactDto> {
    let (role_org, meta) = meta_of(new);
    let mk = facts::match_key(new.kind, &new.text, role_org.as_deref());
    let section = new.kind.section().name();
    let source = new.source.clone().unwrap_or_else(|| "user".into());
    let row = sqlx::query(
        "INSERT INTO career_facts \
           (user_id, section, kind, text, role_meta, source, user_owned, differs, answers, match_key) \
         VALUES ($1,$2,$3,$4,$5,$6,true,false,$7,$8) \
         ON CONFLICT (user_id, match_key) DO UPDATE SET \
           text = EXCLUDED.text, role_meta = EXCLUDED.role_meta, deleted_at = NULL, \
           differs = (career_facts.user_owned AND career_facts.text <> EXCLUDED.text) \
         RETURNING id, section, kind, text, role_meta, source, user_owned, differs, answers",
    )
    .bind(user)
    .bind(section)
    .bind(new.kind.name())
    .bind(&new.text)
    .bind(&meta)
    .bind(&source)
    .bind(&new.answers)
    .bind(&mk)
    .fetch_one(db)
    .await?;
    Ok(row_to_dto(&row))
}

/// Soft-delete + tombstone. Roles tombstone by org+title+dates (full key), everything
/// else by match_key.
pub async fn delete(db: &Db, user: Uuid, id: i64) -> AppResult<()> {
    let row = sqlx::query(
        "SELECT kind, text, role_meta FROM career_facts \
         WHERE user_id = $1 AND id = $2 AND deleted_at IS NULL",
    )
    .bind(user)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    let kind = FactKind::from_name(row.get::<&str, _>("kind")).unwrap_or(FactKind::Told);
    let text: String = row.get("text");
    let meta: RoleMeta = serde_json::from_value(row.get("role_meta")).unwrap_or_default();
    let tk = facts::tombstone_key(
        kind,
        &text,
        meta.org.as_deref().map(|o| {
            (
                o,
                meta.title.as_deref().unwrap_or(""),
                meta.dates.as_deref().unwrap_or(""),
            )
        }),
    );
    sqlx::query(
        "UPDATE career_facts SET deleted_at = now(), tombstone_key = $3 \
         WHERE user_id = $1 AND id = $2",
    )
    .bind(user)
    .bind(id)
    .bind(&tk)
    .execute(db)
    .await?;
    Ok(())
}

/// Update a fact's text and/or role_meta; marks it user_owned + differing.
pub async fn update(
    db: &Db,
    user: Uuid,
    id: i64,
    text: Option<&str>,
    role_meta: Option<&RoleMeta>,
) -> AppResult<FactDto> {
    let row = sqlx::query(
        "UPDATE career_facts SET \
           text = COALESCE($3, text), \
           role_meta = COALESCE($4, role_meta), \
           user_owned = true, differs = true, updated_at = now() \
         WHERE user_id = $1 AND id = $2 AND deleted_at IS NULL \
         RETURNING id, section, kind, text, role_meta, source, user_owned, differs, answers",
    )
    .bind(user)
    .bind(id)
    .bind(text)
    .bind(role_meta.map(|m| serde_json::to_value(m).unwrap_or_default()))
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok(row_to_dto(&row))
}

/// Update only the text of an existing fact (kept for call sites without meta).
pub async fn update_text(db: &Db, user: Uuid, id: i64, text: &str) -> AppResult<FactDto> {
    update(db, user, id, Some(text), None).await
}

/// Record a tombstone for an arbitrary match/tombstone key (client migration).
/// The row uses a synthetic match_key (`migration|{key}`) so it can never collide
/// with a live fact; tombstone_key is the caller's key verbatim. apply_import's
/// tombstone check covers role keys via prefix match.
pub async fn tombstone_key(db: &Db, user: Uuid, key: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO career_facts \
           (user_id, section, kind, text, role_meta, source, user_owned, match_key, tombstone_key, deleted_at) \
         VALUES ($1,'told_user','told','','{}','migration',true,$2,$3, now()) \
         ON CONFLICT (user_id, match_key) DO UPDATE SET deleted_at = now(), tombstone_key = $3",
    )
    .bind(user)
    .bind(format!("migration|{key}"))
    .bind(key)
    .execute(db)
    .await?;
    Ok(())
}
