//! Document text extraction (pdf/docx/txt) + the `profile_extract` task that turns
//! document text into reviewed import candidates via the AI provider.

use crate::documents;
use crate::error::{AppError, AppResult};
use crate::imports;
use crate::AppState;
use career_protocol::facts::{FactKind, RoleMeta};
use std::io::Read;
use std::sync::Arc;
use uuid::Uuid;

/// Pull plain text out of a document blob.
pub fn text_from(content_type: &str, bytes: &[u8]) -> AppResult<String> {
    match content_type {
        "application/pdf" => pdf_text(bytes),
        ct if ct.contains("wordprocessingml") || ct.ends_with("docx") => docx_text(bytes),
        _ => String::from_utf8(bytes.to_vec())
            .map_err(|_| AppError::Validation("document is not utf-8 text".into())),
    }
}

fn pdf_text(bytes: &[u8]) -> AppResult<String> {
    let text = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .map_err(|_| AppError::Validation("pdf extractor failed".into()))?
        .map_err(|e| AppError::Validation(format!("pdf: {e}")))?;
    if text.trim().is_empty() {
        Err(AppError::Validation("pdf has no selectable text".into()))
    } else {
        Ok(text)
    }
}

fn docx_text(bytes: &[u8]) -> AppResult<String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(cursor)
        .map_err(|e| AppError::Validation(format!("docx: {e}")))?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| AppError::Validation("docx has no document.xml".into()))?
        .read_to_string(&mut xml)
        .map_err(|e| AppError::Validation(format!("docx read: {e}")))?;
    // Crude but adequate for extraction input: `<w:t>text</w:t>` runs plus paragraph
    // breaks; strip every tag.
    let mut out = String::with_capacity(xml.len());
    let mut in_tag = false;
    for c in xml.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    Ok(out.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Build the extraction prompt and parse the model's JSON into candidates.
pub async fn run_extract(state: &Arc<AppState>, user: Uuid, batch: Uuid) -> AppResult<usize> {
    imports::set_status(&state.db, batch, "extracting", None).await?;
    let doc_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT document_id FROM import_batch_documents WHERE batch_id = $1",
    )
    .bind(batch)
    .fetch_all(&state.db)
    .await?;
    let mut corpus = String::new();
    for id in doc_ids {
        let (meta, plain) = documents::plaintext(&state.db, &state.crypto, user, id).await?;
        match text_from(&meta.content_type, &plain) {
            Ok(t) => {
                corpus.push_str(&format!("\n===== {} =====\n", meta.filename));
                corpus.push_str(&t);
            }
            Err(e) => {
                imports::set_status(&state.db, batch, "failed", Some(&e.to_string())).await?;
                return Err(e);
            }
        }
    }
    let system = "Extract career facts. Return ONLY JSON: \
        {\"candidates\":[{\"kind\":\"role|bullet|skill|education|contact|summary|certification|project|language|link|location|work_authorization|told\",\"text\":\"...\",\"role\":{\"org\":\"\",\"title\":\"\",\"dates\":\"\"}}]}";
    let user_msg = format!("Documents:\n{corpus}");
    let completion = crate::ai::for_user(state, user, crate::ai::Role::Primary).await?.complete(system, &user_msg).await?;
    let candidates = parse_candidates(&completion.text)?;
    for c in &candidates {
        imports::add_candidate(
            &state.db, batch, user, c.kind, &c.text, c.role_meta.as_ref(), None,
        )
        .await?;
    }
    imports::set_status(&state.db, batch, "extracted", None).await?;
    Ok(candidates.len())
}

struct Parsed {
    kind: FactKind,
    text: String,
    role_meta: Option<RoleMeta>,
}

fn parse_candidates(json: &str) -> AppResult<Vec<Parsed>> {
    // Tolerate code fences / leading prose: take the first {...} span.
    let start = json.find('{').ok_or(AppError::Upstream("no json in response".into()))?;
    let end = json.rfind('}').ok_or(AppError::Upstream("no json in response".into()))?;
    let v: serde_json::Value = serde_json::from_str(&json[start..=end])?;
    let arr = v
        .get("candidates")
        .and_then(|c| c.as_array())
        .ok_or_else(|| AppError::Upstream("response lacks candidates[]".into()))?;
    let mut out = Vec::new();
    for c in arr {
        let kind_name = c.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let Some(kind) = FactKind::from_name(kind_name) else {
            continue; // unknown kinds are skipped, not fatal
        };
        let text = c.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        let role_meta = c.get("role").map(|r| RoleMeta {
            org: r.get("org").and_then(|v| v.as_str()).map(String::from),
            title: r.get("title").and_then(|v| v.as_str()).map(String::from),
            dates: r.get("dates").and_then(|v| v.as_str()).map(String::from),
            role_ref: r.get("role_ref").and_then(|v| v.as_str()).map(String::from),
        });
        out.push(Parsed { kind, text: text.to_string(), role_meta });
    }
    Ok(out)
}
