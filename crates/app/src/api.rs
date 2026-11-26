//! Blocking HTTP calls against the career-server profile surface. Every call is
//! `Send`-safe work for `jobs::run`; nothing touches GPUI here.

use crate::session::Session;
use career_protocol::facts::{CandidateDto, FactDto, ImportBatchDto, NewFactDto};
use serde_json::{json, Value};
use std::time::Duration;

pub struct Api {
    base: String,
    token: String,
}

impl Api {
    pub fn new(sess: &Session) -> Api {
        Api {
            base: sess.api_url.trim_end_matches('/').to_string(),
            token: sess.token.clone(),
        }
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        ureq::request(method, &format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.token))
            .timeout(Duration::from_secs(30))
    }

    fn json<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, String> {
        let req = self.req(method, path);
        let resp = match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        }
        .map_err(|e| e.to_string())?;
        resp.into_json::<T>().map_err(|e| e.to_string())
    }

    // ---- facts -------------------------------------------------------------

    pub fn list_facts(&self) -> Result<Vec<FactDto>, String> {
        let v: Value = self.json("GET", "/v1/profile/facts", None)?;
        serde_json::from_value(v["facts"].clone()).map_err(|e| e.to_string())
    }

    pub fn create_fact(&self, f: &NewFactDto) -> Result<FactDto, String> {
        let v: Value = self.json("POST", "/v1/profile/facts", Some(serde_json::to_value(f).unwrap_or_default()))?;
        serde_json::from_value(v["fact"].clone()).map_err(|e| e.to_string())
    }

    /// PATCH a fact: text and/or role_meta (either may be absent).
    pub fn update_fact(
        &self,
        id: i64,
        text: Option<&str>,
        role_meta: Option<&career_protocol::facts::RoleMeta>,
    ) -> Result<FactDto, String> {
        let v: Value = self.json(
            "PATCH",
            &format!("/v1/profile/facts/{id}"),
            Some(json!({"text": text, "role_meta": role_meta})),
        )?;
        serde_json::from_value(v["fact"].clone()).map_err(|e| e.to_string())
    }

    /// Record a deleted key so re-imports never resurrect it (migration).
    pub fn tombstone(&self, key: &str) -> Result<(), String> {
        self.req("POST", "/v1/profile/tombstones")
            .send_json(json!({ "key": key }))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn delete_fact(&self, id: i64) -> Result<(), String> {
        self.req("DELETE", &format!("/v1/profile/facts/{id}"))
            .call()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    // ---- documents + imports ------------------------------------------------

    /// Upload raw bytes as a source document; returns its id.
    pub fn upload_document(
        &self,
        filename: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String> {
        let boundary = "careerislandformboundary";
        let mut body = Vec::with_capacity(bytes.len() + 512);
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let resp = self
            .req("POST", "/v1/documents")
            .set(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .send_bytes(&body)
            .map_err(|e| e.to_string())?;
        let v: Value = resp.into_json().map_err(|e| e.to_string())?;
        v["document"]["id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| "no document id".into())
    }

    /// Extract a document's text and produce a candidate batch.
    pub fn start_import(&self, document_ids: &[String]) -> Result<ImportBatchDto, String> {
        let v: Value = self.json(
            "POST",
            "/v1/imports",
            Some(json!({ "document_ids": document_ids })),
        )?;
        serde_json::from_value(v["import"].clone()).map_err(|e| e.to_string())
    }

    /// Current batch state + candidates for review.
    pub fn get_import(&self, batch: &str) -> Result<(ImportBatchDto, Vec<CandidateDto>), String> {
        let v: Value = self.json("GET", &format!("/v1/imports/{batch}"), None)?;
        let batch: ImportBatchDto =
            serde_json::from_value(v["import"].clone()).map_err(|e| e.to_string())?;
        let cands: Vec<CandidateDto> =
            serde_json::from_value(v["import"]["candidates"].clone()).map_err(|e| e.to_string())?;
        Ok((batch, cands))
    }

    #[allow(dead_code)] // per-candidate review UI lands with the import page.
    pub fn decide(&self, batch: &str, candidate: &str, decision: &str) -> Result<(), String> {
        self.req(
            "PATCH",
            &format!("/v1/imports/{batch}/candidates/{candidate}"),
        )
        .send_json(json!({ "decision": decision }))
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    /// Apply every `accept` candidate; pending ones are accepted by the server.
    pub fn apply_import(&self, batch: &str) -> Result<i64, String> {
        let v: Value = self.json("POST", &format!("/v1/imports/{batch}/apply"), None)?;
        Ok(v["applied"].as_i64().unwrap_or(0))
    }

    // ---- preferences --------------------------------------------------------


    /// Preferences are a flat JSON object server-side; callers shape it.
    #[allow(dead_code)] // M2.8 onboarding writes these.
    pub fn get_preferences(&self) -> Result<Value, String> {
        self.json("GET", "/v1/preferences", None)
    }

    #[allow(dead_code)] // M2.8 onboarding.
    pub fn put_preferences(&self, p: &Value) -> Result<(), String> {
        self.req("PUT", "/v1/preferences")
            .send_json(p)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    // ---- agent ---------------------------------------------------------------

    /// PATCH /v1/agent/paused {paused}.
    pub fn set_agent_paused(&self, paused: bool) -> Result<(), String> {
        self.req("PATCH", "/v1/agent/paused")
            .send_json(json!({ "paused": paused }))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// POST /v1/agent/discovery — queue a sweep. 409 while paused.
    pub fn run_discovery(&self) -> Result<(), String> {
        self.req("POST", "/v1/agent/discovery")
            .call()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// PATCH /v1/applications/{id} — the tracker's "Move Stage".
    pub fn set_status(
        &self,
        id: uuid::Uuid,
        status: career_protocol::ApplicationStatus,
    ) -> Result<(), String> {
        let body = career_protocol::SetStatusRequest { status };
        self.req("PATCH", &format!("/v1/applications/{id}"))
            .send_json(serde_json::to_value(body).map_err(|e| e.to_string())?)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    // ---- session ------------------------------------------------------------


    /// `GET /v1/profile/facts` but only the status: cheap session probe.
    #[allow(dead_code)] // onboarding's "test connection" uses this.
    pub fn ping(&self) -> Result<(), String> {
        self.req("GET", "/v1/profile/facts")
            .call()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// `GET /v1/snapshot` — the island's one-fetch board state.
    pub fn snapshot(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/snapshot", None)
    }

    /// `GET /v1/applications` — the board (all columns, newest touch first).
    pub fn list_applications(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/applications", None)
    }

    /// `GET /v1/applications/{id}` — card detail: job, score, package, approvals, mail.
    pub fn get_application(&self, id: &str) -> Result<Value, String> {
        self.json::<Value>("GET", &format!("/v1/applications/{id}"), None)
    }

    /// `POST /v1/applications/{id}/prepare` — queue `prepare:{id}`.
    pub fn prepare(&self, id: &str) -> Result<(), String> {
        self.json::<Value>("POST", &format!("/v1/applications/{id}/prepare"), None).map(|_| ())
    }

    /// `GET /v1/approvals` — pending approvals, oldest first.
    pub fn list_approvals(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/approvals", None)
    }

    /// `POST /v1/approvals/{id}/resolve` — approve/skip; optional edited answer.
    pub fn resolve_approval(&self, id: &str, decision: &str, answer: Option<&str>) -> Result<(), String> {
        self.json::<Value>(
            "POST",
            &format!("/v1/approvals/{id}/resolve"),
            Some(json!({"decision": decision, "answer": answer})),
        )
        .map(|_| ())
    }

    /// `POST /v1/applications/{id}/apply-session` — take the submit lease; opens the URL.
    pub fn apply_session(&self, id: &str) -> Result<Value, String> {
        self.json::<Value>("POST", &format!("/v1/applications/{id}/apply-session"), None)
    }

    /// `POST /v1/apply-sessions/{id}/abandon` — release the submit lease.
    pub fn abandon(&self, session: &str) -> Result<(), String> {
        self.json::<Value>("POST", &format!("/v1/apply-sessions/{session}/abandon"), None).map(|_| ())
    }

    /// `GET /v1/applications/{id}/handoff` — the manual kit (markdown blob).
    pub fn handoff(&self, id: &str) -> Result<String, String> {
        self.json::<Value>("GET", &format!("/v1/applications/{id}/handoff"), None)
            .and_then(|v| v["kit"].as_str().map(|s| s.to_string()).ok_or_else(|| "no kit".into()))
    }

    /// `POST /v1/apply-sessions/{id}/evidence` — confirmation (or "I submitted it").
    pub fn evidence(&self, session: &str, kind: &str, url: Option<&str>, matched_text: Option<&str>) -> Result<(), String> {
        self.json::<Value>(
            "POST",
            &format!("/v1/apply-sessions/{session}/evidence"),
            Some(json!({"kind": kind, "url": url, "matched_text": matched_text})),
        )
        .map(|_| ())
    }

    /// `GET /v1/integrations` — connected email accounts + sync state.
    pub fn list_integrations(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/integrations", None)
    }

    /// `POST /v1/integrations/gmail/ticket` — one-time ticket → authorize URL.
    pub fn gmail_ticket(&self) -> Result<Value, String> {
        self.json::<Value>("POST", "/v1/integrations/gmail/ticket", None)
    }

    /// `GET /v1/emails` — recruiter threads + classification.
    pub fn list_emails(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/emails", None)
    }

    /// `GET /v1/interviews` — interviews parsed from mail (and manual adds).
    pub fn list_interviews(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/interviews", None)
    }

    /// `GET /v1/agent/state` — compact agent summary.
    pub fn agent_state(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/agent/state", None)
    }

    /// `GET /v1/sources` — watchlist sources.
    pub fn list_sources(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/sources", None)
    }

    /// `POST /v1/sources` — add a board URL (token parsed server-side).
    pub fn add_source(&self, url: &str) -> Result<Value, String> {
        self.json::<Value>("POST", "/v1/sources", Some(json!({"url": url})))
    }

    /// `GET /v1/notifications` — unread notifications, newest first.
    pub fn list_notifications(&self) -> Result<Value, String> {
        self.json::<Value>("GET", "/v1/notifications", None)
    }
}
