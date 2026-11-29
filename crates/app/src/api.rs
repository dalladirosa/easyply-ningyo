//! Blocking HTTP calls against career-server: the agent switches, the tracker's stage moves,
//! Quick Log, Job Hunter, Agent Settings and Career Memory. Every call is `Send`-safe work for a
//! background thread; nothing touches GPUI here.

use crate::session::Session;
use career_core::Settings;
use career_protocol::facts::{FactDto, ImportBatchDto, NewFactDto};
use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Where a background thread finds its session: the shared settings plus `$HOME`. Cheap to
/// clone; `api()` re-reads both so a token change applies to the next call.
#[derive(Clone, Default)]
pub struct ApiSource {
    pub settings: Option<Arc<RwLock<Settings>>>,
    pub home: Option<PathBuf>,
}

impl ApiSource {
    pub fn api(&self) -> Option<Api> {
        let settings = self.settings.as_ref()?.read().ok()?.clone();
        crate::session::resolve(&settings, self.home.as_deref()).map(|s| Api::new(&s))
    }
}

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

    /// A call whose success carries no body (202/204): only the status matters.
    fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<(), String> {
        let req = self.req(method, path);
        match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        }
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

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

    /// PATCH /v1/applications/{id} — the tracker's "Move Stage". `reason` goes with a skip.
    pub fn set_status(
        &self,
        id: uuid::Uuid,
        status: career_protocol::ApplicationStatus,
        reason: Option<String>,
    ) -> Result<(), String> {
        let body = career_protocol::SetStatusRequest { status, reason };
        self.req("PATCH", &format!("/v1/applications/{id}"))
            .send_json(serde_json::to_value(body).map_err(|e| e.to_string())?)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// POST /v1/applications — the hover card's Quick Log.
    pub fn log_application(
        &self,
        body: &career_protocol::LogApplicationRequest,
    ) -> Result<career_protocol::LoggedApplication, String> {
        self.json("POST", "/v1/applications", Some(serde_json::to_value(body).map_err(|e| e.to_string())?))
    }

    // ---- Job Hunter ------------------------------------------------------------

    /// GET /v1/applications — every card, newest touch first.
    pub fn list_applications(&self) -> Result<Value, String> {
        self.json("GET", "/v1/applications", None)
    }

    /// GET /v1/applications/{id} — job, score, fit reasons, package, tailored CV, approvals.
    pub fn get_application(&self, id: &str) -> Result<Value, String> {
        self.json("GET", &format!("/v1/applications/{id}"), None)
    }

    /// GET /v1/applications/{id}/cv.pdf — the latest package's tailored CV as a PDF.
    pub fn download_cv(&self, id: &str) -> Result<Vec<u8>, String> {
        let resp = self.req("GET", &format!("/v1/applications/{id}/cv.pdf")).call().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        resp.into_reader().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// GET /v1/approvals — pending approvals, oldest first.
    pub fn list_approvals(&self) -> Result<Value, String> {
        self.json("GET", "/v1/approvals", None)
    }

    /// POST /v1/jobs — add a job by url with an optional referral note; returns
    /// `{job, application}`.
    pub fn add_job_url(&self, url: &str, note: Option<&str>) -> Result<Value, String> {
        self.json("POST", "/v1/jobs", Some(json!({ "url": url, "note": note })))
    }

    /// GET /v1/preferences — the hunter's rules (filters, exclusions, policy).
    pub fn get_preferences(&self) -> Result<Value, String> {
        self.json("GET", "/v1/preferences", None)
    }

    /// PUT /v1/preferences — replaces every field, so send back what was read.
    pub fn put_preferences(&self, prefs: &Value) -> Result<(), String> {
        self.send("PUT", "/v1/preferences", Some(prefs.clone()))
    }

    /// GET /v1/sources — watched boards with their last check and recently closed roles.
    pub fn list_sources(&self) -> Result<Value, String> {
        self.json("GET", "/v1/sources", None)
    }

    /// POST /v1/sources/resolve — the board behind a job or board link, open or closed.
    pub fn resolve_source(&self, url: &str) -> Result<Value, String> {
        self.json("POST", "/v1/sources/resolve", Some(json!({ "url": url })))
    }

    /// POST /v1/sources — watch a board; `replace` swaps out a broken one ("Update URL").
    pub fn add_source(&self, url: &str, roles: &[String], alert: bool, replace: Option<(&str, &str)>) -> Result<(), String> {
        let replace = replace.map(|(ats, token)| json!({ "ats": ats, "token": token }));
        self.json::<Value>("POST", "/v1/sources", Some(json!({ "url": url, "roles": roles, "alert": alert, "replace": replace })))
            .map(|_| ())
    }

    /// PATCH /v1/sources — the bell on a watched board.
    pub fn set_source_alert(&self, ats: &str, token: &str, alert: bool) -> Result<(), String> {
        self.send("PATCH", "/v1/sources", Some(json!({ "ats": ats, "token": token, "alert": alert })))
    }

    /// POST /v1/applications/{id}/prepare — the agent drafts the package.
    pub fn prepare(&self, id: &str) -> Result<(), String> {
        self.send("POST", &format!("/v1/applications/{id}/prepare"), None)
    }

    /// POST /v1/approvals/{id}/resolve — approve/skip, optionally with the user's answer.
    pub fn resolve_approval(&self, id: &str, decision: &str, answer: Option<&str>) -> Result<(), String> {
        self.send(
            "POST",
            &format!("/v1/approvals/{id}/resolve"),
            Some(json!({ "decision": decision, "answer": answer })),
        )
    }

    /// POST /v1/applications/{id}/apply-session — the submit lease; returns `{session_id, url}`.
    pub fn apply_session(&self, id: &str) -> Result<Value, String> {
        self.json("POST", &format!("/v1/applications/{id}/apply-session"), None)
    }

    /// POST /v1/apply-sessions/{id}/evidence — the user says they submitted it.
    pub fn report_submitted(&self, session: &str) -> Result<(), String> {
        self.send(
            "POST",
            &format!("/v1/apply-sessions/{session}/evidence"),
            Some(json!({ "kind": "user_reported" })),
        )
    }

    /// POST /v1/apply-sessions/{id}/abandon — release the submit lease.
    pub fn abandon(&self, session: &str) -> Result<(), String> {
        self.send("POST", &format!("/v1/apply-sessions/{session}/abandon"), None)
    }

    // ---- Feedback memory -------------------------------------------------------

    /// GET /v1/feedback/notes — `{notes, new_signals, distil_after}`.
    pub fn list_feedback_notes(&self) -> Result<Value, String> {
        self.json("GET", "/v1/feedback/notes", None)
    }

    /// PATCH /v1/feedback/notes/{id} — `{state}` approves or rejects, `{text}` edits.
    pub fn update_feedback_note(&self, id: &str, body: &Value) -> Result<(), String> {
        self.send("PATCH", &format!("/v1/feedback/notes/{id}"), Some(body.clone()))
    }

    /// DELETE /v1/feedback/notes/{id}.
    pub fn delete_feedback_note(&self, id: &str) -> Result<(), String> {
        self.send("DELETE", &format!("/v1/feedback/notes/{id}"), None)
    }

    /// POST /v1/feedback/distil — learn from the new signals now; 409 when there are none.
    pub fn distil_feedback(&self) -> Result<(), String> {
        self.send("POST", "/v1/feedback/distil", None)
    }

    // ---- Agent Settings --------------------------------------------------------

    /// GET /v1/agent/settings — models, voice and connected providers (keys never return).
    pub fn agent_settings(&self) -> Result<Value, String> {
        self.json("GET", "/v1/agent/settings", None)
    }

    /// PUT /v1/agent/settings — replaces primary, scout and voice together.
    pub fn put_agent_settings(&self, body: &Value) -> Result<(), String> {
        self.send("PUT", "/v1/agent/settings", Some(body.clone()))
    }

    /// PUT /v1/agent/providers/{provider} — connect or update (key optional once stored).
    pub fn put_provider(&self, provider: &str, body: &Value) -> Result<(), String> {
        self.send("PUT", &format!("/v1/agent/providers/{provider}"), Some(body.clone()))
    }

    /// DELETE /v1/agent/providers/{provider} — disconnect; models using it fall back.
    pub fn delete_provider(&self, provider: &str) -> Result<(), String> {
        self.send("DELETE", &format!("/v1/agent/providers/{provider}"), None)
    }

    /// POST /v1/agent/providers/{provider}/test — `{latency_ms, models}`.
    pub fn test_provider(&self, provider: &str, body: &Value) -> Result<Value, String> {
        self.json("POST", &format!("/v1/agent/providers/{provider}/test"), Some(body.clone()))
    }

    // ---- Career Memory ---------------------------------------------------------

    /// GET /v1/profile/facts — every live fact.
    pub fn list_facts(&self) -> Result<Vec<FactDto>, String> {
        #[derive(serde::Deserialize)]
        struct Facts {
            facts: Vec<FactDto>,
        }
        self.json::<Facts>("GET", "/v1/profile/facts", None).map(|f| f.facts)
    }

    /// POST /v1/profile/facts — returns the stored fact.
    pub fn create_fact(&self, fact: &NewFactDto) -> Result<FactDto, String> {
        #[derive(serde::Deserialize)]
        struct Created {
            fact: FactDto,
        }
        let body = serde_json::to_value(fact).map_err(|e| e.to_string())?;
        self.json::<Created>("POST", "/v1/profile/facts", Some(body)).map(|c| c.fact)
    }

    /// PATCH /v1/profile/facts/{id} {text}.
    pub fn set_fact_text(&self, id: i64, text: &str) -> Result<(), String> {
        self.send("PATCH", &format!("/v1/profile/facts/{id}"), Some(json!({ "text": text })))
    }

    /// DELETE /v1/profile/facts/{id} — tombstoned, so a re-import never brings it back.
    pub fn delete_fact(&self, id: i64) -> Result<(), String> {
        self.send("DELETE", &format!("/v1/profile/facts/{id}"), None)
    }

    /// GET /v1/documents — uploads, oldest first: `{documents: [{id, filename, ...}]}`.
    pub fn list_documents(&self) -> Result<Value, String> {
        self.json("GET", "/v1/documents", None)
    }

    /// GET /v1/documents/{id} — the uploaded file as it was sent.
    pub fn download_document(&self, id: &str) -> Result<Vec<u8>, String> {
        let resp = self.req("GET", &format!("/v1/documents/{id}")).call().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        resp.into_reader().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// POST /v1/documents — one multipart `file` part; returns the document id.
    pub fn upload_document(&self, filename: &str, content_type: &str, bytes: &[u8]) -> Result<String, String> {
        let boundary = format!("career-island-{}", uuid::Uuid::new_v4().simple());
        // A quote or line break would end the header early.
        let name: String = filename.chars().map(|c| if matches!(c, '"' | '\r' | '\n') { '_' } else { c }).collect();
        let mut body = Vec::with_capacity(bytes.len() + 256);
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
                 Content-Type: {content_type}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let resp: Value = self
            .req("POST", "/v1/documents")
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .send_bytes(&body)
            .map_err(|e| e.to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
        resp["document"]["id"].as_str().map(String::from).ok_or_else(|| "upload returned no document id".into())
    }

    /// POST /v1/imports {document_ids} — extraction runs on the server; returns the batch id.
    pub fn start_import(&self, document: &str) -> Result<String, String> {
        let resp: Value = self.json("POST", "/v1/imports", Some(json!({ "document_ids": [document] })))?;
        resp["import"]["id"].as_str().map(String::from).ok_or_else(|| "import returned no id".into())
    }

    /// GET /v1/imports/{id} — status and candidates (with the server's decisions so far).
    pub fn get_import(&self, id: &str) -> Result<ImportBatchDto, String> {
        #[derive(serde::Deserialize)]
        struct Batch {
            import: ImportBatchDto,
        }
        self.json::<Batch>("GET", &format!("/v1/imports/{id}"), None).map(|b| b.import)
    }

    /// PATCH /v1/imports/{id}/candidates/{cid} — accept or reject one candidate.
    pub fn decide_candidate(&self, import: &str, candidate: &str, accept: bool) -> Result<(), String> {
        let decision = if accept { "accept" } else { "reject" };
        self.send("PATCH", &format!("/v1/imports/{import}/candidates/{candidate}"), Some(json!({ "decision": decision })))
    }

    /// POST /v1/imports/{id}/apply — adds the accepted candidates (pending ones count as
    /// accepted) as facts; returns how many facts were new.
    pub fn apply_import(&self, id: &str) -> Result<i64, String> {
        let resp: Value = self.json("POST", &format!("/v1/imports/{id}/apply"), None)?;
        resp["applied"].as_i64().ok_or_else(|| "apply returned no count".into())
    }

    /// DELETE /v1/documents/{id}.
    pub fn delete_document(&self, id: &str) -> Result<(), String> {
        self.send("DELETE", &format!("/v1/documents/{id}"), None)
    }
}
