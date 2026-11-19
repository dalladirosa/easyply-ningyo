//! Profile + documents + imports HTTP surface (M2.3, M2.5).

use crate::auth::AuthUser;
use crate::documents;
use crate::error::{AppError, AppResult};
use crate::extract;
use crate::facts;
use crate::imports;
use crate::AppState;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use career_protocol::facts::NewFactDto;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/profile/facts", get(list_facts).post(create_fact))
        .route("/v1/profile/tombstones", post(create_tombstone))
        .route("/v1/profile/facts/{id}", patch(update_fact).delete(delete_fact))
        .route("/v1/documents", get(list_docs).post(upload_doc))
        .route("/v1/documents/{id}", delete(delete_doc))
        .route("/v1/imports", post(start_import))
        .route("/v1/imports/{id}", get(get_import))
        .route("/v1/imports/{id}/candidates/{cid}", patch(decide_candidate))
        .route("/v1/imports/{id}/apply", post(apply_import))
        .route("/v1/preferences", get(get_preferences).put(put_preferences))
}

// ---------- facts -------------------------------------------------------------

async fn list_facts(State(s): State<Arc<AppState>>, auth: AuthUser) -> AppResult<Json<Value>> {
    Ok(Json(json!({ "facts": facts::list(&s.db, auth.id).await? })))
}

async fn create_fact(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<NewFactDto>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let fact = facts::insert(&s.db, auth.id, &body).await?;
    Ok((StatusCode::CREATED, Json(json!({ "fact": fact }))))
}

#[derive(Deserialize)]
struct UpdateFact {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    role_meta: Option<career_protocol::facts::RoleMeta>,
}

async fn update_fact(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFact>,
) -> AppResult<Json<Value>> {
    Ok(Json(json!({
        "fact": facts::update(&s.db, auth.id, id, body.text.as_deref(), body.role_meta.as_ref()).await?
    })))
}

/// POST /v1/profile/tombstones {key} — record a deleted fact key (client migration).
async fn create_tombstone(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<Value>,
) -> AppResult<StatusCode> {
    let key = body.get("key").and_then(|v| v.as_str()).unwrap_or("");
    if key.is_empty() {
        return Err(AppError::Validation("key required".into()));
    }
    facts::tombstone_key(&s.db, auth.id, key).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_fact(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    facts::delete(&s.db, auth.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- documents ---------------------------------------------------------

async fn list_docs(State(s): State<Arc<AppState>>, auth: AuthUser) -> AppResult<Json<Value>> {
    let docs: Vec<Value> = documents::list(&s.db, auth.id)
        .await?
        .into_iter()
        .map(|d| json!({ "id": d.id, "filename": d.filename, "content_type": d.content_type, "byte_len": d.byte_len }))
        .collect();
    Ok(Json(json!({ "documents": docs })))
}

/// Multipart upload: one `file` part; content_type taken from the part.
async fn upload_doc(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    mut multipart: Multipart,
) -> AppResult<(StatusCode, Json<Value>)> {
    let mut name = String::new();
    let mut content_type = "application/octet-stream".to_string();
    let mut bytes: Option<Vec<u8>> = None;
    while let Some(field) = multipart.next_field().await.map_err(|e| {
        AppError::Validation(format!("multipart: {e}"))
    })? {
        if field.name() == Some("file") {
            name = field.file_name().unwrap_or("document").to_string();
            if let Some(ct) = field.content_type() {
                content_type = ct.to_string();
            }
            bytes = Some(
                field.bytes().await.map_err(|e| AppError::Validation(format!("read: {e}")))?.to_vec(),
            );
        }
    }
    let bytes = bytes.ok_or(AppError::Validation("missing `file` part".into()))?;
    if bytes.len() > 10 * 1024 * 1024 {
        return Err(AppError::Validation("document over 10MB".into()));
    }
    let meta = documents::upload(&s.db, &s.crypto, auth.id, &name, &content_type, &bytes).await?;
    Ok((StatusCode::CREATED, Json(json!({ "document": { "id": meta.id, "filename": meta.filename } }))))
}

async fn delete_doc(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let n = sqlx::query("DELETE FROM source_documents WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(auth.id)
        .execute(&s.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------- imports -----------------------------------------------------------

#[derive(Deserialize)]
struct StartImport {
    document_ids: Vec<Uuid>,
}

async fn start_import(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<StartImport>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let batch = imports::create_batch(&s.db, auth.id, &body.document_ids).await?;
    let st = s.clone();
    let uid = auth.id;
    tokio::spawn(async move {
        if let Err(e) = extract::run_extract(&st, uid, batch).await {
            let _ = imports::set_status(&st.db, batch, "failed", Some(&e.to_string())).await;
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "import": { "id": batch, "status": "extracting", "candidates": [] } }))))
}

async fn get_import(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    Ok(Json(json!({ "import": imports::get(&s.db, auth.id, id).await? })))
}

#[derive(Deserialize)]
struct Decide {
    decision: String,
}

async fn decide_candidate(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path((batch, cid)): Path<(Uuid, Uuid)>,
    Json(body): Json<Decide>,
) -> AppResult<StatusCode> {
    imports::decide(&s.db, auth.id, batch, cid, &body.decision).await?;
    // All decided? mark reviewed.
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM import_candidates WHERE batch_id = $1 AND decision = 'pending'",
    )
    .bind(batch)
    .fetch_one(&s.db)
    .await?;
    if pending == 0 {
        imports::set_status(&s.db, batch, "reviewed", None).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn apply_import(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    let applied = imports::apply(&s.db, auth.id, id).await?;
    Ok(Json(json!({ "applied": applied })))
}

// ---------- preferences (M2.5) -------------------------------------------------

async fn get_preferences(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    let row: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
           'roles', roles, 'seniority', seniority, 'locations', locations, 'remote', remote, \
           'salary_min', salary_min, 'salary_currency', salary_currency, 'visa_needed', visa_needed, \
           'exclusions', exclusions, 'policy', policy) \
         FROM preferences WHERE user_id = $1",
    )
    .bind(auth.id)
    .fetch_optional(&s.db)
    .await?;
    Ok(Json(row.unwrap_or_else(|| json!({}))))
}

async fn put_preferences(
    State(s): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<Value>,
) -> AppResult<StatusCode> {
    let get = |k: &str| body.get(k).cloned();
    let roles = get("roles").unwrap_or_else(|| json!([]));
    let locations = get("locations").unwrap_or_else(|| json!([]));
    let remote = get("remote").and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "any".into());
    if !matches!(remote.as_str(), "any" | "remote" | "hybrid" | "onsite") {
        return Err(AppError::Validation("remote must be any|remote|hybrid|onsite".into()));
    }
    let seniority = get("seniority").and_then(|v| v.as_str().map(String::from));
    let salary_min = get("salary_min").and_then(|v| v.as_i64());
    let salary_currency = get("salary_currency").and_then(|v| v.as_str().map(String::from));
    let visa_needed = get("visa_needed").and_then(|v| v.as_bool());
    let exclusions = get("exclusions").unwrap_or_else(|| json!([]));
    let policy = get("policy").unwrap_or_else(|| json!({}));
    sqlx::query(
        "INSERT INTO preferences \
           (user_id, roles, seniority, locations, remote, salary_min, salary_currency, \
            visa_needed, exclusions, policy) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) \
         ON CONFLICT (user_id) DO UPDATE SET \
           roles=$2, seniority=$3, locations=$4, remote=$5, salary_min=$6, \
           salary_currency=$7, visa_needed=$8, exclusions=$9, policy=$10, updated_at=now()",
    )
    .bind(auth.id)
    .bind(&roles)
    .bind(&seniority)
    .bind(&locations)
    .bind(&remote)
    .bind(salary_min)
    .bind(&salary_currency)
    .bind(visa_needed)
    .bind(&exclusions)
    .bind(&policy)
    .execute(&s.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
