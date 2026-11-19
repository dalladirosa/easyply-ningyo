//! `source_documents`: encrypted upload, plaintext extraction for the import task.
//! Blobs are AES-256-GCM sealed at rest; plaintext never leaves this module.

use crate::crypto::Crypto;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub struct DocMeta {
    pub id: Uuid,
    pub filename: String,
    pub content_type: String,
    pub byte_len: i32,
}

/// Store an encrypted document; dedupe on plaintext sha256.
pub async fn upload(
    db: &Db,
    crypto: &Crypto,
    user: Uuid,
    filename: &str,
    content_type: &str,
    bytes: &[u8],
) -> AppResult<DocMeta> {
    let sha = format!("{:x}", Sha256::digest(bytes));
    let blob = crypto.seal(bytes);
    let row: (Uuid, i32) = sqlx::query_as(
        "INSERT INTO source_documents (user_id, filename, content_type, blob, byte_len, sha256) \
         VALUES ($1,$2,$3,$4,$5,$6) \
         ON CONFLICT (user_id, sha256) DO UPDATE SET filename = EXCLUDED.filename \
         RETURNING id, byte_len",
    )
    .bind(user)
    .bind(filename)
    .bind(content_type)
    .bind(&blob)
    .bind(bytes.len() as i32)
    .bind(&sha)
    .fetch_one(db)
    .await?;
    Ok(DocMeta { id: row.0, filename: filename.into(), content_type: content_type.into(), byte_len: row.1 })
}

pub async fn list(db: &Db, user: Uuid) -> AppResult<Vec<DocMeta>> {
    let rows: Vec<(Uuid, String, String, i32)> = sqlx::query_as(
        "SELECT id, filename, content_type, byte_len FROM source_documents \
         WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, filename, content_type, byte_len)| DocMeta {
            id,
            filename,
            content_type,
            byte_len,
        })
        .collect())
}

/// Decrypt a document's plaintext for the extraction task. Caller keeps it in memory only.
pub async fn plaintext(db: &Db, crypto: &Crypto, user: Uuid, id: Uuid) -> AppResult<(DocMeta, Vec<u8>)> {
    let row: Option<(String, String, i32, Vec<u8>)> = sqlx::query_as(
        "SELECT filename, content_type, byte_len, blob FROM source_documents \
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await?;
    let (filename, content_type, byte_len, blob) = row.ok_or(AppError::NotFound)?;
    let plain = crypto
        .open(&blob)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("document decrypt failed: {e}")))?;
    Ok((
        DocMeta { id, filename, content_type, byte_len },
        plain,
    ))
}
