//! Background workers: poll `task_queue`, run handlers under a lease, retry
//! with backoff. `claim` reaps stale leases first so a crash never loses work.

use crate::queue::{self, Task};
use crate::AppState;
use std::sync::Arc;
use std::time::Duration;
use tracing::{info, warn};

/// Spawn the task loop plus the daily pruner.
pub fn spawn_all(state: Arc<AppState>) {
    let runner = state.clone();
    tokio::spawn(async move { run_loop(runner).await });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = queue::prune(&state.db).await {
                warn!("queue prune: {e}");
            }
        }
    });
}

/// Poll → claim → handle → finish/fail. Empty polls back off to keep the DB quiet.
async fn run_loop(state: Arc<AppState>) {
    let mut idle = Duration::from_millis(500);
    loop {
        match queue::claim(&state.db).await {
            Ok(Some(task)) => {
                idle = Duration::from_millis(500);
                run_task(&state, task).await;
            }
            Ok(None) => {
                tokio::time::sleep(idle).await;
                idle = (idle * 2).min(Duration::from_secs(30));
            }
            Err(e) => {
                warn!("queue claim: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

pub async fn run_task(state: &Arc<AppState>, task: Task) {
    info!(kind = %task.kind, attempt = task.attempts, "task start");
    match handle(state, &task).await {
        Ok(()) => {
            if let Err(e) = queue::finish(&state.db, task.id).await {
                warn!("task finish: {e}");
            }
        }
        Err(e) => {
            warn!(kind = %task.kind, "task failed: {e}");
            if let Err(e2) = queue::fail(&state.db, &task, &e.to_string()).await {
                warn!("task fail record: {e2}");
            }
        }
    }
}

/// Kind dispatch.
async fn handle(state: &Arc<AppState>, task: &Task) -> anyhow::Result<()> {
    match task.kind.as_str() {
        "discovery" => {
            crate::sources::run_discovery(state, task.user_id)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            Ok(())
        }
        "fetch_job" => {
            crate::sources::run_fetch_job(state, task.user_id, &task.payload)
                .await
                .map_err(|e| anyhow::anyhow!(e))
        }
        k if k.starts_with("evaluate:") => {
            let app: uuid::Uuid = k
                .strip_prefix("evaluate:")
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .ok_or_else(|| anyhow::anyhow!("bad evaluate task kind {k}"))?;
            let predraft = task.payload["predraft"] == true;
            crate::evaluate::run(state, task.user_id, app, predraft).await.map_err(|e| anyhow::anyhow!(e))
        }
        k if k.starts_with("prepare:") => {
            let app: uuid::Uuid = k
                .strip_prefix("prepare:")
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .ok_or_else(|| anyhow::anyhow!("bad prepare task kind {k}"))?;
            sqlx::query("UPDATE applications SET status = 'preparing', updated_at = now() WHERE id = $1 AND user_id = $2")
                .bind(app).bind(task.user_id).execute(&state.db).await?;
            crate::prepare::run(state, task.user_id, app).await.map_err(|e| anyhow::anyhow!(e))
        }
        "sync_gmail" => {
            crate::mail::run(state, task.user_id, &task.payload)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            Ok(())
        }
        "email_classify" => {
            crate::mailmatch::run(state, task.user_id, &task.payload)
                .await
                .map_err(|e| anyhow::anyhow!(e))
        }
        "deadline_reminders" => {
            crate::schedule::deadline_reminders(state, task.user_id)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            Ok(())
        }
        "refresh_fx" => {
            crate::schedule::refresh_fx(state, task.user_id)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            Ok(())
        }
        "retention_sweep" => {
            crate::schedule::retention_sweep(state, task.user_id)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            Ok(())
        }
        "daily_report" => {
            crate::schedule::daily_report(state, task.user_id)
                .await
                .map_err(|e| anyhow::anyhow!(e))
        }
        other => anyhow::bail!("no handler for task kind '{other}'"),
    }
}

/// `seed-demo` mode: idempotent demo profile for M2.6. Inserts a demo user, a
/// realistic fact set across every section, preferences, and a resolved import
/// so the client pages have something to render. Safe to re-run: facts upsert on
/// match_key, the user row is `ON CONFLICT`.
pub async fn seed_demo(state: &Arc<AppState>) -> anyhow::Result<()> {
    use career_protocol::facts::{FactKind, NewFactDto, ProfileSection, RoleMeta};

    if !state.config.allow_demo && !state.config.seed_demo {
        anyhow::bail!("seed-demo refused: set SEED_DEMO=1 (dev) or ALLOW_DEMO=1");
    }
    let token = crate::auth::create_user(&state.db, "demo@career-island.local", state.config.token_ttl_secs).await?;
    let user_id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'demo@career-island.local'")
        .fetch_one(&state.db)
        .await?;

    let role = |org: &str, title: &str, dates: &str| {
        Some(RoleMeta {
            org: Some(org.into()),
            title: Some(title.into()),
            dates: Some(dates.into()),
            role_ref: None,
        })
    };
    let facts: Vec<NewFactDto> = vec![
        NewFactDto::new(FactKind::Contact, "demo@career-island.local"),
        NewFactDto::new(FactKind::Contact, "+1 415 555 0132"),
        NewFactDto::new(FactKind::Contact, "San Francisco, CA"),
        NewFactDto::new(FactKind::Summary, "Senior platform engineer; 10 years across macOS, Rust, and distributed job systems."),
        NewFactDto::new(FactKind::Role, "Staff Engineer").with_meta(role("Meridian", "Staff Engineer", "2022-now")),
        NewFactDto::new(FactKind::Bullet, "Led the migration of 40 services to the event-sourced scheduler; cut incident rate 60%.").with_meta(role("Meridian", "Staff Engineer", "2022-now")),
        NewFactDto::new(FactKind::Bullet, "Designed the approval workflow used by compliance review.").with_meta(role("Meridian", "Staff Engineer", "2022-now")),
        NewFactDto::new(FactKind::Role, "Senior Engineer").with_meta(role("Fixture Co", "Senior Engineer", "2018-2022")),
        NewFactDto::new(FactKind::Bullet, "Built the desktop client in Rust that the island is ported from.").with_meta(role("Fixture Co", "Senior Engineer", "2018-2022")),
        NewFactDto::new(FactKind::Skill, "Rust"),
        NewFactDto::new(FactKind::Skill, "Postgres"),
        NewFactDto::new(FactKind::Skill, "Distributed systems"),
        NewFactDto::new(FactKind::Skill, "macOS / AppKit"),
        NewFactDto::new(FactKind::Education, "B.S. Computer Science, UC Berkeley, 2014"),
        NewFactDto::new(FactKind::Certification, "AWS Solutions Architect, Professional"),
        NewFactDto::new(FactKind::Project, "career-island — this app"),
        NewFactDto::new(FactKind::Language, "English (native), Spanish (working)"),
        NewFactDto::new(FactKind::WorkAuthorization, "US citizen"),
        NewFactDto::new(FactKind::Told, "I prefer remote roles with async-first teams."),
    ];
    for f in &facts {
        crate::facts::insert(&state.db, user_id, f).await?;
    }

    sqlx::query(
        "INSERT INTO preferences (user_id, remote, roles, locations, salary_min, salary_currency, visa_needed, exclusions, policy) \
         VALUES ($1, 'remote', $2, $3, 200000, 'USD', false, $4, $5) \
         ON CONFLICT (user_id) DO NOTHING",
    )
    .bind(user_id)
    .bind(&serde_json::json!(["Staff Platform Engineer", "Staff Backend Engineer"]))
    .bind(&serde_json::json!(["San Francisco", "Remote US"]))
    .bind(&serde_json::json!(["crypto", "gambling"]))
    .bind(&serde_json::json!({"autonomy": "suggest", "max_apply_per_day": 10}))
    .execute(&state.db)
    .await?;

    // A resolved import so the import review UI has history to show.
    let batch: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO import_batches (user_id, status) VALUES ($1, 'applied') \
         RETURNING id",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    sqlx::query(
        "INSERT INTO import_candidates (id, batch_id, user_id, section, kind, text, role_meta, match_key, decision) \
         VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, '{}', $6, 'accept')",
    )
    .bind(batch)
    .bind(user_id)
    .bind(ProfileSection::Skills.name())
    .bind(FactKind::Skill.name())
    .bind("Demo-imported skill: career tooling")
    .bind(career_protocol::facts::match_key(FactKind::Skill, "Demo-imported skill: career tooling", None))
    .execute(&state.db)
    .await?;

    println!("demo user: demo@career-island.local");
    println!("demo token: {token}");
    println!("seeded {} facts, preferences, 1 applied import", facts.len());
    Ok(())
}
