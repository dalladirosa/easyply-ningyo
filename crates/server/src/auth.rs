//! API token auth: bearer tokens are sha256-hashed at rest. The full token is
//! returned once at creation and never logged or stored.

use crate::crypto::Crypto;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use uuid::Uuid;

/// A verified caller: the user the token belongs to.
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
}

fn new_token() -> String {
    format!("ci_{}", Crypto::random_token())
}

/// Creates a user + one API token; returns the plaintext token (shown once).
pub async fn create_user(db: &Db, email: &str, ttl_secs: u64) -> anyhow::Result<String> {
    let token = new_token();
    let hash = Crypto::token_hash(&token);
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (email) VALUES ($1) \
         ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email \
         RETURNING id",
    )
    .bind(email)
    .fetch_one(db)
    .await?;
    sqlx::query(
        "INSERT INTO api_tokens (user_id, token_hash, expires_at) \
         VALUES ($1, $2, now() + ($3 || ' seconds')::interval)",
    )
    .bind(user_id)
    .bind(hash)
    .bind(ttl_secs as i64)
        .execute(db)
        .await?;
    Ok(token)
}

/// Issues a new token for an existing user.
pub async fn issue_token(db: &Db, user_id: Uuid, name: Option<&str>, ttl_secs: u64) -> anyhow::Result<String> {
    let token = new_token();
    let hash = Crypto::token_hash(&token);
    sqlx::query(
        "INSERT INTO api_tokens (user_id, token_hash, name, expires_at) \
         VALUES ($1, $2, $3, now() + ($4 || ' seconds')::interval)",
    )
    .bind(user_id)
    .bind(hash)
    .bind(name)
    .bind(ttl_secs as i64)
    .execute(db)
    .await?;
    Ok(token)
}

/// Bearer-token extractor for handlers: `auth: AuthUser` in the signature.
impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync + AsRef<crate::AppState>,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> AppResult<Self> {
        let header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or(AppError::Unauthorized)?;
        let token = header
            .strip_prefix("Bearer ")
            .ok_or(AppError::Unauthorized)?;
        let hash = Crypto::token_hash(token);
        let row: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT u.id, u.email FROM api_tokens t JOIN users u ON u.id = t.user_id \
             WHERE t.token_hash = $1 AND (t.expires_at IS NULL OR t.expires_at > now())",
        )
        .bind(&hash)
        .fetch_optional(&state.as_ref().db)
        .await?;
        let Some((id, email)) = row else {
            return Err(AppError::Unauthorized);
        };
        Ok(AuthUser { id, email })
    }
}
