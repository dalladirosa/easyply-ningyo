//! career-server library: everything `main.rs` drives plus what integration
//! tests reach (`AppState`, `build_state`, `routes`, `workers`, `queue`).

// Skeleton: M2.2–M6 wire the provider, crypto, events, and routes in. Remove
// progressively as callers land.
#![allow(dead_code)]

pub mod agent_routes;
pub mod agent_settings;
pub mod watchlist;
pub mod ai;
pub mod approval_routes;
pub mod auth;
pub mod config;
pub mod crypto;
pub mod db;
pub mod evaluate;
pub mod documents;
pub mod error;
pub mod events;
pub mod extract;
pub mod facts;
pub mod gmail;
pub mod jobs;
pub mod mail;
pub mod mail_routes;
pub mod mailmatch;
pub mod profile_routes;
pub mod queue;
pub mod evidence;
pub mod prepare;
pub mod sources;
pub mod requirements;
pub mod schedule;
pub mod imports;
pub mod snapshot;
pub mod routes;
pub mod telemetry;
pub mod workers;

use config::Config;
use std::sync::Arc;

pub struct AppState {
    pub config: Config,
    pub db: db::Db,
    pub events: events::Bus,
    pub crypto: crypto::Crypto,
    pub http: reqwest::Client,
    pub provider: Arc<dyn ai::Provider>,
}

/// Everything `serve` and tests need: pool + migrations, crypto, HTTP, provider.
pub async fn build_state(config: &Config) -> anyhow::Result<Arc<AppState>> {
    let db = db::connect(&config.database_url).await?;
    db::migrate(&db).await?;
    let crypto = crypto::Crypto::from_env()?;
    let http = reqwest::Client::builder()
        .user_agent("career-island/0.1")
        .build()?;
    let provider = ai::from_config(config, http.clone());
    Ok(Arc::new(AppState {
        config: config.clone(),
        db,
        events: events::Bus::new(),
        crypto,
        http,
        provider,
    }))
}
