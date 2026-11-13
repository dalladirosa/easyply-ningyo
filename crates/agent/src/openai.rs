//! Client for OpenAI-compatible chat-completions APIs (Command Code's Provider API).

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

use crate::provider::{ChatRequest, Provider, ProviderError};
use crate::secret::Secret;

const RETRY_DELAY: Duration = Duration::from_secs(2);
const LIST_MODELS_TIMEOUT: Duration = Duration::from_secs(30);

pub struct OpenAiCompatible {
    base_url: String,
    model: String,
    key: Secret,
    retry_delay: Duration,
    retries: bool,
    /// Completion POSTs made so far (retries and the json_object fallback included).
    sends: AtomicU32,
    agent: ureq::Agent,
    /// Set once the server rejected `json_schema` and accepted `json_object`.
    json_object_mode: AtomicBool,
    /// Set after any success on a request without a PDF.
    had_text_success: AtomicBool,
}

impl OpenAiCompatible {
    pub fn new(base_url: String, model: String, key: Secret) -> OpenAiCompatible {
        OpenAiCompatible {
            base_url: base_url.trim_end_matches('/').to_owned(),
            model,
            key,
            retry_delay: RETRY_DELAY,
            retries: true,
            sends: AtomicU32::new(0),
            agent: ureq::Agent::new(),
            json_object_mode: AtomicBool::new(false),
            had_text_success: AtomicBool::new(false),
        }
    }

    /// Never resends after a transient error (used where every call is counted and paid for).
    pub fn without_retry(self) -> OpenAiCompatible {
        OpenAiCompatible {
            retries: false,
            ..self
        }
    }

    #[cfg(test)]
    pub(crate) fn with_retry_delay(self, retry_delay: Duration) -> OpenAiCompatible {
        OpenAiCompatible {
            retry_delay,
            ..self
        }
    }

    /// `GET {base_url}/models`, ids only.
    pub fn list_models(&self) -> Result<Vec<String>, ProviderError> {
        let response = self
            .agent
            .get(&format!("{}/models", self.base_url))
            .set("Authorization", &self.bearer())
            .timeout(LIST_MODELS_TIMEOUT)
            .call()
            .map_err(map_error)?;
        let json = read_json(response)?;
        json["data"]
            .as_array()
            .ok_or(ProviderError::BadResponse)?
            .iter()
            .map(|m| m["id"].as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or(ProviderError::BadResponse)
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.key.expose())
    }

    /// One send, plus one retry after `retry_delay` on transient errors.
    fn send_with_retry(
        &self,
        req: &ChatRequest,
        json_object: bool,
    ) -> Result<String, ProviderError> {
        let body = self.body(req, json_object).to_string();
        match self.send(&body, req.timeout) {
            Err(e) if self.retries && is_transient(e) => {
                std::thread::sleep(self.retry_delay);
                self.send(&body, req.timeout)
            }
            other => other,
        }
    }

    fn send(&self, body: &str, timeout: Duration) -> Result<String, ProviderError> {
        self.sends.fetch_add(1, Ordering::Relaxed);
        let response = self
            .agent
            .post(&format!("{}/chat/completions", self.base_url))
            .set("Authorization", &self.bearer())
            .set("Content-Type", "application/json")
            .timeout(timeout)
            .send_string(body)
            .map_err(map_error)?;
        let json = read_json(response)?;
        json["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned)
            .ok_or(ProviderError::BadResponse)
    }

    fn body(&self, req: &ChatRequest, json_object: bool) -> Value {
        let (system, response_format) = if json_object {
            (
                format!(
                    "{}\n\nAnswer with one JSON object that matches this JSON Schema:\n{}",
                    req.system, req.schema
                ),
                json!({ "type": "json_object" }),
            )
        } else {
            (
                req.system.clone(),
                json!({
                    "type": "json_schema",
                    "json_schema": { "name": req.schema_name, "schema": req.schema, "strict": true }
                }),
            )
        };
        let user = match &req.pdf {
            None => json!(req.user),
            Some(pdf) => {
                let data = base64::engine::general_purpose::STANDARD.encode(pdf);
                json!([
                    { "type": "text", "text": req.user },
                    { "type": "file", "file": {
                        "filename": "cv.pdf",
                        "file_data": format!("data:application/pdf;base64,{data}")
                    }}
                ])
            }
        };
        json!({
            "model": self.model,
            "temperature": 0,
            "response_format": response_format,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ]
        })
    }
}

impl Provider for OpenAiCompatible {
    fn completion_sends(&self) -> u32 {
        self.sends.load(Ordering::Relaxed)
    }

    fn complete(&self, req: &ChatRequest) -> Result<String, ProviderError> {
        let has_pdf = req.pdf.is_some();
        let json_object = self.json_object_mode.load(Ordering::Relaxed);
        let result = match self.send_with_retry(req, json_object) {
            Err(ProviderError::Http(400)) if !has_pdf && !json_object => {
                let fallback = self.send_with_retry(req, true);
                if fallback.is_ok() {
                    self.json_object_mode.store(true, Ordering::Relaxed);
                }
                fallback
            }
            Err(ProviderError::Http(400))
                if has_pdf && self.had_text_success.load(Ordering::Relaxed) =>
            {
                Err(ProviderError::PdfUnsupported)
            }
            other => other,
        };
        if result.is_ok() && !has_pdf {
            self.had_text_success.store(true, Ordering::Relaxed);
        }
        result
    }
}

fn read_json(response: ureq::Response) -> Result<Value, ProviderError> {
    let text = response
        .into_string()
        .map_err(|_| ProviderError::BadResponse)?;
    serde_json::from_str(&text).map_err(|_| ProviderError::BadResponse)
}

fn is_transient(e: ProviderError) -> bool {
    matches!(
        e,
        ProviderError::Network
            | ProviderError::Timeout
            | ProviderError::RateLimited
            | ProviderError::Server(_)
    )
}

/// Drops the response body and the error text (which holds the URL).
fn map_error(e: ureq::Error) -> ProviderError {
    match e {
        ureq::Error::Status(401, _) => ProviderError::Unauthorized,
        ureq::Error::Status(403, _) => ProviderError::NoAccess,
        ureq::Error::Status(429, _) => ProviderError::RateLimited,
        ureq::Error::Status(code, _) if code >= 500 => ProviderError::Server(code),
        ureq::Error::Status(code, _) => ProviderError::Http(code),
        ureq::Error::Transport(t) if is_timeout(&t) => ProviderError::Timeout,
        ureq::Error::Transport(_) => ProviderError::Network,
    }
}

fn is_timeout(t: &ureq::Transport) -> bool {
    let mut source = std::error::Error::source(t);
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<io::Error>() {
            if matches!(
                io.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) {
                return true;
            }
        }
        source = err.source();
    }
    false
}

#[cfg(test)]
mod tests;
