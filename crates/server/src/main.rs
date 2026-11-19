//! Career Island server: HTTP API + background workers + migrations + one-off CLIs.

// Skeleton: M2.2–M2.9 wire the provider, crypto, events, and routes in. Remove
// progressively as callers land.
#![allow(dead_code)]

mod agent_routes;
mod ai;
mod approval_routes;
mod auth;
mod config;
mod crypto;
mod db;
mod evaluate;
mod documents;
mod error;
mod events;
mod extract;
mod facts;
mod gmail;
mod jobs;
mod mail;
mod mail_routes;
mod mailmatch;
mod profile_routes;
mod queue;
mod prepare;
mod sources;
mod requirements;
mod schedule;
mod imports;
mod snapshot;
mod routes;
mod telemetry;
mod workers;

use clap::{Parser, Subcommand};
use config::Config;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "career-server", version, about = "Career Island server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP API + background workers (the only long-running mode).
    Serve,
    /// Apply pending migrations and exit.
    Migrate,
    /// Print the compiled-in migration list (status: pending/applied is in the DB).
    Migrations,
    /// Seed the demo account + data (idempotent).
    SeedDemo,
    /// Create a user; prints the API key to stdout.
    CreateUser {
        /// User email (unique).
        #[arg(long)]
        email: String,
    },
}

pub(crate) struct AppState {
    pub config: Config,
    pub db: db::Db,
    pub events: events::Bus,
    pub crypto: crypto::Crypto,
    pub http: reqwest::Client,
    pub provider: Arc<dyn ai::Provider>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    telemetry::init();
    let cli = Cli::parse();
    let config = Config::from_env();

    match cli.command {
        Command::Serve => {
            let state = build_state(&config).await?;
            workers::spawn_all(state.clone());
            schedule::spawn(state.clone());
            routes::serve(state).await
        }
        Command::Migrate => {
            let db = db::connect(&config.database_url).await?;
            db::migrate(&db).await
        }
        Command::Migrations => {
            for m in db::migrations().iter() {
                println!("{} {}", m.version, m.description);
            }
            Ok(())
        }
        Command::SeedDemo => {
            let state = build_state(&config).await?;
            workers::seed_demo(&state).await
        }
        Command::CreateUser { email } => {
            let db = db::connect(&config.database_url).await?;
            db::migrate(&db).await?;
            let key = auth::create_user(&db, &email, config.token_ttl_secs).await?;
            println!("{key}");
            Ok(())
        }
    }
}

async fn build_state(config: &Config) -> anyhow::Result<Arc<AppState>> {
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
