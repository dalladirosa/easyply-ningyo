//! Blocking HTTP calls against career-server: the agent switches, the tracker's stage moves
//! and Quick Log. Every call is `Send`-safe work for a background thread; nothing touches
//! GPUI here.

use crate::session::Session;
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
}
