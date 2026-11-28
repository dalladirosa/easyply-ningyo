//! Blocking HTTP calls against career-server: the agent switches, the tracker's stage moves,
//! Quick Log and Job Hunter. Every call is `Send`-safe work for a background thread; nothing touches
//! GPUI here.

use crate::session::Session;
use career_core::Settings;
use serde_json::{json, Value};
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

    /// GET /v1/applications/{id} — job, score, fit reasons, package, approvals.
    pub fn get_application(&self, id: &str) -> Result<Value, String> {
        self.json("GET", &format!("/v1/applications/{id}"), None)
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
}
