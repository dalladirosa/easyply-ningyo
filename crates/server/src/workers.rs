//! Background workers: spawned alongside the HTTP API in `serve` mode.
//! M3+ turns these into a real job queue; the skeleton shows the shape.

use crate::AppState;
use std::sync::Arc;
use std::time::Duration;
use tracing::info;

/// Spawn every long-running background task.
pub fn spawn_all(state: Arc<AppState>) {
    // Heartbeat proves the loop works; real workers (discovery, sync, expiry) land
    // in M3–M6 and are gated on the job queue.
    let _ = state;
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            info!("worker heartbeat");
        }
    });
}

/// `seed-demo` mode: idempotent demo data for M2.6.
pub async fn seed_demo(state: &Arc<AppState>) -> anyhow::Result<()> {
    // M2.6 writes the real fixture; for now create the demo user + token and exit.
    let token = crate::auth::create_user(&state.db, "demo@career-island.local", state.config.token_ttl_secs).await?;
    println!("demo user: demo@career-island.local");
    println!("demo token: {token}");
    Ok(())
}
