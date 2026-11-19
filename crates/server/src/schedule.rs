//! M6.1 scheduler: an advisory-locked 60 s loop that enqueues the periodic
//! tasks for every user, plus the three task handlers:
//! `deadline_reminders`, `refresh_fx`, `retention_sweep`.
use crate::db::Db;
use crate::error::AppResult;
use crate::AppState;
use serde_json::json;
use std::sync::Arc;
use tokio::time::{Duration, interval};
use uuid::Uuid;

/// Advisory lock id so only one process schedules.
const LOCK_KEY: i64 = 4242;

pub fn spawn(state: Arc<AppState>) {
    tokio::spawn(async move {
        // One scheduler per cluster; losers just return.
        let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(LOCK_KEY)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);
        if !got {
            return;
        }
        let mut tick = interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(e) = tick_once(&state).await {
                tracing::warn!("scheduler: {e}");
            }
        }
    });
}

async fn tick_once(state: &Arc<AppState>) -> AppResult<()> {
    let users: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM users")
        .fetch_all(&state.db)
        .await?;
    for user in users {
        let _ = crate::queue::enqueue(state_db(state), user, "deadline_reminders", json!({})).await;
        let _ = crate::queue::enqueue(state_db(state), user, "retention_sweep", json!({})).await;
        let _ = crate::queue::enqueue(state_db(state), user, "refresh_fx", json!({})).await;
        let _ = crate::queue::enqueue(state_db(state), user, "sync_gmail", json!({})).await;
        let _ = crate::queue::enqueue(state_db(state), user, "daily_report", json!({})).await;
    }
    Ok(())
}

fn state_db(state: &Arc<AppState>) -> &Db {
    &state.db
}

/// `deadline_reminders`: approvals expiring within 24 h get one notification.
pub async fn deadline_reminders(state: &Arc<AppState>, user: Uuid) -> AppResult<usize> {
    let rows = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, question FROM approvals WHERE user_id = $1 AND state = 'pending' \
         AND expires_at < now() + interval '24 hours'",
    )
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    for (id, question) in &rows {
        // Dedupe via an event check so a 60 s tick doesn't spam.
        let seen: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM events WHERE user_id = $1 AND kind = 'deadline.reminder' \
             AND entity_id = $2 AND created_at > now() - interval '24 hours')",
        )
        .bind(user)
        .bind(id.to_string())
        .fetch_one(&state.db)
        .await?;
        if !seen {
            crate::mail::notify(
                state, user, "deadline_reminder",
                "Approval expires soon",
                question,
                1, Some("approval"), Some(id.to_string()),
            )
            .await?;
            crate::events::emit(
                state, user, "deadline.reminder", Some("approval"), Some(id.to_string()), json!({}),
            )
            .await?;
        }
    }
    Ok(rows.len())
}

/// `refresh_fx`: ECB daily rates → `fx_rates` (latest ≤ today wins on reads).
pub async fn refresh_fx(state: &Arc<AppState>, _user: Uuid) -> AppResult<usize> {
    let xml = state
        .http
        .get("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml")
        .send()
        .await
        .map_err(|e| crate::error::AppError::Upstream(format!("fx: {e}")))?
        .text()
        .await
        .map_err(|e| crate::error::AppError::Upstream(format!("fx: {e}")))?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS fx_rates (currency TEXT PRIMARY KEY, rate DOUBLE PRECISION NOT NULL, fetched_at TIMESTAMPTZ NOT NULL DEFAULT now())",
    )
    .execute(&state.db)
    .await?;
    let mut n = 0usize;
    // Tiny regex-free parse: `<Cube currency='JPY' rate='174.85'/>`.
    for m in xml.split("currency='").skip(1) {
        let cur = m.split('\'').next().unwrap_or_default();
        let rate = m
            .split("rate='")
            .nth(1)
            .and_then(|r| r.split('\'').next())
            .and_then(|r| r.parse::<f64>().ok());
        if let (Some(r), 3) = (rate, cur.len()) {
            sqlx::query(
                "INSERT INTO fx_rates (currency, rate) VALUES ($1, $2) \
                 ON CONFLICT (currency) DO UPDATE SET rate = $2, fetched_at = now()",
            )
            .bind(cur)
            .bind(r)
            .execute(&state.db)
            .await?;
            n += 1;
        }
    }
    Ok(n)
}

/// `retention_sweep`: delete events/notifications/emails older than the policy
/// retention limits (defaults 90/365 days).
pub async fn retention_sweep(state: &Arc<AppState>, user: Uuid) -> AppResult<usize> {
    let policy: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT policy FROM preferences WHERE user_id = $1")
            .bind(user)
            .fetch_optional(&state.db)
            .await?;
    let (ev_days, em_days) = policy
        .map(|p| {
            (
                p["retention_events_days"].as_i64().unwrap_or(90),
                p["retention_email_days"].as_i64().unwrap_or(365),
            )
        })
        .unwrap_or((90, 365));
    let a = sqlx::query("DELETE FROM events WHERE user_id = $1 AND created_at < now() - ($2 || ' days')::interval")
        .bind(user)
        .bind(ev_days.to_string())
        .execute(&state.db)
        .await?
        .rows_affected();
    let b = sqlx::query(
        "DELETE FROM notifications WHERE user_id = $1 AND created_at < now() - ($2 || ' days')::interval",
    )
    .bind(user)
    .bind(ev_days.to_string())
    .execute(&state.db)
    .await?
    .rows_affected();
    let c = sqlx::query(
        "DELETE FROM emails WHERE connection_id IN (SELECT id FROM email_connections WHERE user_id = $1) \
         AND created_at < now() - ($2 || ' days')::interval",
    )
    .bind(user)
    .bind(em_days.to_string())
    .execute(&state.db)
    .await?
    .rows_affected();
    Ok((a + b + c) as usize)
}

/// `daily_report`: counts for the local day → a `daily_report` notification.
pub async fn daily_report(state: &Arc<AppState>, user: Uuid) -> AppResult<()> {
    let (discovered, submitted, approvals): (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT COUNT(*) FROM applications WHERE user_id = $1 AND created_at::date = now()::date), \
          (SELECT COUNT(*) FROM applications WHERE user_id = $1 AND status = 'submitted' AND submitted_at::date = now()::date), \
          (SELECT COUNT(*) FROM approvals WHERE user_id = $1 AND state = 'pending')",
    )
    .bind(user)
    .fetch_one(&state.db)
    .await?;
    crate::mail::notify(
        state, user, "daily_report",
        "Daily report",
        &format!("{discovered} discovered · {submitted} submitted · {approvals} approvals pending"),
        0, None, None,
    )
    .await?;
    Ok(())
}
