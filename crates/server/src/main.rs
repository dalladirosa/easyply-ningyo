//! Career Island server: HTTP API + background workers + migrations + one-off CLIs.

use career_server::{auth, config::Config, db, routes, schedule, telemetry, workers};
use clap::{Parser, Subcommand};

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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    telemetry::init();
    let cli = Cli::parse();
    let config = Config::from_env();

    match cli.command {
        Command::Serve => {
            let state = career_server::build_state(&config).await?;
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
            let state = career_server::build_state(&config).await?;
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
