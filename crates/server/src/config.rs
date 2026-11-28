//! Server configuration: env vars only, no files. `.env.example` documents each one.

use std::env;

#[derive(Clone)]
pub struct Config {
    /// `DATABASE_URL` — Postgres connection string.
    pub database_url: String,
    /// `BIND_ADDR` — listen address for the HTTP API.
    pub bind_addr: String,
    /// `PUBLIC_URL` — externally reachable URL (deep links, OAuth callbacks).
    pub public_url: String,
    /// `AI_PROVIDER` — `openai` | `fixture` (FixtureProvider for dev/tests).
    pub ai_provider: String,
    /// `AI_API_KEY` — provider key (server-side only; never sent to clients).
    pub ai_api_key: Option<String>,
    /// `AI_MODEL` — model name (provider-specific).
    pub ai_model: String,
    /// `SEED_DEMO` — when `1`, `seed-demo` may run (refuses in prod unless `ALLOW_DEMO=1`).
    pub seed_demo: bool,
    /// `ALLOW_DEMO` — allow demo data in non-dev environments.
    pub allow_demo: bool,
    /// `ALLOW_LOCAL_PROVIDERS` — when `1`, users may point a custom model provider at
    /// http or private-network addresses (self-hosted Ollama). Off on shared servers: the
    /// server itself calls that URL.
    pub allow_local_providers: bool,
    /// `ENCRYPTION_KEY` — 32-byte base64 key for source_documents at-rest encryption.
    /// Optional in config: only `Crypto::from_env` (serve/seed-demo) actually needs it.
    pub encryption_key: Option<String>,
    /// `TOKEN_TTL_SECS` — API token lifetime in seconds.
    pub token_ttl_secs: u64,
    /// `CORS_ORIGINS` — comma-separated allowed origins; `*` in dev only.
    pub cors_origins: String,
    /// `LOG_FORMAT` — `json` | `pretty`.
    pub log_format: String,
    /// `RUST_LOG` — tracing filter (read by telemetry::init).
    pub rust_log: String,

    /// `GOOGLE_CLIENT_ID`/`GOOGLE_CLIENT_SECRET` — Gmail OAuth (M4). Both optional;
    /// the integrations endpoints 400 `validation` when unset.
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
}

fn req(key: &str) -> String {
    env::var(key).unwrap_or_else(|_| panic!("missing required env var {key}"))
}

fn opt(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            database_url: opt("DATABASE_URL")
                .unwrap_or_else(|| "postgres://career:career@localhost:5433/career".into()),
            bind_addr: opt("BIND_ADDR").unwrap_or_else(|| "127.0.0.1:8080".into()),
            public_url: opt("PUBLIC_URL").unwrap_or_else(|| "http://localhost:8080".into()),
            ai_provider: opt("AI_PROVIDER").unwrap_or_else(|| "fixture".into()),
            ai_api_key: opt("AI_API_KEY"),
            ai_model: opt("AI_MODEL").unwrap_or_else(|| "gpt-4o-mini".into()),
            seed_demo: env::var("SEED_DEMO").as_deref() == Ok("1"),
            allow_demo: env::var("ALLOW_DEMO").as_deref() == Ok("1"),
            allow_local_providers: env::var("ALLOW_LOCAL_PROVIDERS").as_deref() == Ok("1"),
            encryption_key: opt("ENCRYPTION_KEY"),
            token_ttl_secs: opt("TOKEN_TTL_SECS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(30 * 24 * 3600),
            cors_origins: opt("CORS_ORIGINS").unwrap_or_else(|| "*".into()),
            log_format: opt("LOG_FORMAT").unwrap_or_else(|| "pretty".into()),
            rust_log: opt("RUST_LOG").unwrap_or_else(|| "info,career_server=debug".into()),
            google_client_id: opt("GOOGLE_CLIENT_ID"),
            google_client_secret: opt("GOOGLE_CLIENT_SECRET"),
        }
    }
}
