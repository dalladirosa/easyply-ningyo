//! AI providers. `Provider` is a narrow async interface the task layer uses; the
//! real HTTP provider talks to the configured upstream, `FixtureProvider` is the
//! deterministic stand-in for dev + tests.

use crate::config::Config;
use crate::error::{AppError, AppResult};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;
use tracing::{debug, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Completion {
    pub text: String,
    pub usage: Usage,
    pub model: String,
}

#[async_trait]
pub trait Provider: Send + Sync {
    /// One completion call. `system` + `user` are concatenated by the provider; the
    /// caller owns prompt construction.
    async fn complete(&self, system: &str, user: &str) -> AppResult<Completion>;
}

/// Which job a model call does: drafting answers and reading CVs (primary) or the
/// background scans that score jobs and sort mail (scout).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Primary,
    Scout,
}

/// The provider for `user`'s `role`: the model they chose in Agent Settings (scout falls
/// back to primary), else the server's default provider.
pub async fn for_user(state: &crate::AppState, user: uuid::Uuid, role: Role) -> AppResult<Arc<dyn Provider>> {
    let pick: Option<String> = sqlx::query_scalar(match role {
        Role::Primary => "SELECT primary_model FROM agent_settings WHERE user_id = $1",
        Role::Scout => "SELECT COALESCE(scout_model, primary_model) FROM agent_settings WHERE user_id = $1",
    })
    .bind(user)
    .fetch_optional(&state.db)
    .await?
    .flatten();
    // Model ids can hold '/' ("z-ai/glm-5"); the provider name never does.
    let Some((provider, model)) = pick.as_deref().and_then(|m| m.split_once('/')) else {
        return Ok(state.provider.clone());
    };
    let row: Option<(String, Vec<u8>)> =
        sqlx::query_as("SELECT base_url, api_key_enc FROM agent_providers WHERE user_id = $1 AND provider = $2")
            .bind(user)
            .bind(provider)
            .fetch_optional(&state.db)
            .await?;
    let Some((base, enc)) = row else {
        return Ok(state.provider.clone());
    };
    let key = String::from_utf8(state.crypto.open(&enc)?).map_err(|e| AppError::Internal(e.into()))?;
    // A user-supplied endpoint: no redirects, so a call can't be bounced onto a private address.
    let http = reqwest::Client::builder()
        .user_agent("career-island/0.1")
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Arc::new(OpenAiProvider { http, key, model: model.to_string(), base }))
}

/// Picks `AI_PROVIDER` from config; `fixture` is always available, `openai` needs a key.
pub fn from_config(config: &Config, http: reqwest::Client) -> Arc<dyn Provider> {
    match config.ai_provider.as_str() {
        "openai" => Arc::new(OpenAiProvider {
            http,
            key: config.ai_api_key.clone().unwrap_or_default(),
            model: config.ai_model.clone(),
            base: "https://api.openai.com/v1".into(),
        }),
        _ => Arc::new(FixtureProvider),
    }
}

// ---------- fixture -----------------------------------------------------------

/// Deterministic provider for dev + tests. Responses embed the prompt sizes so tests
/// can assert on usage accounting without touching the network.
pub struct FixtureProvider;

#[async_trait]
impl Provider for FixtureProvider {
    async fn complete(&self, system: &str, user: &str) -> AppResult<Completion> {
        // Deterministic, schema-valid output per prompt family. Answers embed the
        // prompt sizes so tests can distinguish calls without a network.
        let text = if system.contains("career facts") {
            let tag = user.len() % 97;
            format!(
                r#"{{"candidates":[
                  {{"kind":"summary","text":"Fixture summary {tag}"}},
                  {{"kind":"skill","text":"Rust"}},
                  {{"kind":"skill","text":"Postgres"}},
                  {{"kind":"role","text":"Senior Engineer","role":{{"org":"Fixture Co","title":"Senior Engineer","dates":"2020-2024"}}}},
                  {{"kind":"bullet","text":"Shipped the fixture pipeline","role":{{"org":"Fixture Co","title":"Senior Engineer","dates":"2020-2024"}}}}
                ]}}"#
            )
        } else if system.contains("job posting") {
            // M3.3 requirements extraction.
            r#"{"skills":["rust","postgres"],"seniority":"staff","salary":"$200k","location":"SF","remote":true,"visa":false,"exclusions":[]}"#.to_string()
        } else if system.contains("0-100") || system.contains("Score how well") {
            // M3.4 evaluation: deterministic good-but-not-perfect fit.
            r#"{"score":72,"eligible":true,"reasons":["rust and postgres match the stack","staff seniority fits"]}"#.to_string()
        } else if system.contains("Classify an email") {
            // M4.3 email classification: a confident interview invite.
            r#"{"intent":"interview_invitation","confidence":0.9,"company":"Fixture Co","role":"Senior Engineer","summary":"They want to schedule an interview."}"#.to_string()
        } else {
            format!("fixture(system={}b user={}b)", system.len(), user.len())
        };
        Ok(Completion {
            text,
            usage: Usage {
                input_tokens: ((system.len() + user.len()) / 4) as u32,
                output_tokens: 8,
            },
            model: "fixture".into(),
        })
    }
}

// ---------- openai ------------------------------------------------------------

pub struct OpenAiProvider {
    http: reqwest::Client,
    key: String,
    model: String,
    base: String,
}

#[derive(Serialize)]
struct ChatReq<'a> {
    model: &'a str,
    messages: Vec<Msg<'a>>,
}
#[derive(Serialize)]
struct Msg<'a> {
    role: &'a str,
    content: &'a str,
}
#[derive(Deserialize)]
struct ChatResp {
    choices: Vec<Choice>,
    usage: Option<ApiUsage>,
}
#[derive(Deserialize)]
struct Choice {
    message: MsgOut,
}
#[derive(Deserialize)]
struct MsgOut {
    content: String,
}
#[derive(Deserialize)]
struct ApiUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

#[async_trait]
impl Provider for OpenAiProvider {
    async fn complete(&self, system: &str, user: &str) -> AppResult<Completion> {
        let started = Instant::now();
        let body = ChatReq {
            model: &self.model,
            messages: vec![
                Msg { role: "system", content: system },
                Msg { role: "user", content: user },
            ],
        };
        let resp = self
            .http
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(&self.key)
            .json(&body)
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("provider request failed: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            warn!(%status, "provider error");
            return Err(AppError::Upstream(format!("provider {status}: {text}")));
        }
        let parsed: ChatResp = resp
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("bad provider response: {e}")))?;
        let text = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();
        let usage = parsed.usage.map(|u| Usage {
            input_tokens: u.prompt_tokens,
            output_tokens: u.completion_tokens,
        }).unwrap_or(Usage { input_tokens: 0, output_tokens: 0 });
        debug!(ms = started.elapsed().as_millis(), "provider call");
        Ok(Completion { text, usage, model: self.model.clone() })
    }
}
