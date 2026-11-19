//! The task queue: lease-based, one pending row per (user, kind).
//! Workers `claim` (which also reaps stale leases), handlers write domain
//! tables, then `finish`/`fail`. `fail` backs off exponentially and parks the
//! task as `dead` after `max_attempts`.

use crate::db::Db;
use crate::error::AppResult;
use chrono::{Duration, Utc};
use uuid::Uuid;

const LEASE: Duration = Duration::minutes(5);

#[derive(Debug)]
pub struct Task {
    pub id: Uuid,
    pub user_id: Uuid,
    pub kind: String,
    pub payload: serde_json::Value,
    pub attempts: i32,
    pub max_attempts: i32,
}

/// Queue `kind` for `user`. One pending task per kind: re-queueing only moves
/// `run_after` earlier, it never stacks a second row.
pub async fn enqueue(
    db: &Db,
    user: Uuid,
    kind: &str,
    payload: serde_json::Value,
) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO task_queue (user_id, kind, payload) VALUES ($1, $2, $3) \
         ON CONFLICT (user_id, kind) WHERE status = 'pending' \
         DO UPDATE SET run_after = LEAST(task_queue.run_after, EXCLUDED.run_after), \
                       updated_at = now() \
         RETURNING id",
    )
    .bind(user)
    .bind(kind)
    .bind(&payload)
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// Oldest runnable task for any user, claimed under a lease. Expired leases are
/// handed out again first so a crashed worker never loses work.
pub async fn claim(db: &Db) -> AppResult<Option<Task>> {
    // Stale leases go back to pending in one sweep, then a worker grabs the
    // oldest due row. SKIP LOCKED keeps concurrent workers off each other.
    sqlx::query(
        "UPDATE task_queue SET status = 'pending', updated_at = now() \
         WHERE status = 'running' AND lease_until < now()",
    )
    .execute(db)
    .await?;
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, serde_json::Value, i32, i32)>(
        "SELECT id, user_id, kind, payload, attempts, max_attempts FROM task_queue \
         WHERE status = 'pending' AND run_after <= now() \
         ORDER BY run_after, created_at LIMIT 1 FOR UPDATE SKIP LOCKED",
    )
    .fetch_optional(db)
    .await?;
    let Some((id, user_id, kind, payload, attempts, max_attempts)) = row else {
        return Ok(None);
    };
    sqlx::query(
        "UPDATE task_queue SET status = 'running', attempts = attempts + 1, \
         lease_until = $2, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(Utc::now() + LEASE)
    .execute(db)
    .await?;
    Ok(Some(Task { id, user_id, kind, payload, attempts, max_attempts }))
}

pub async fn finish(db: &Db, id: Uuid) -> AppResult<()> {
    sqlx::query(
        "UPDATE task_queue SET status = 'done', lease_until = NULL, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Retries with exponential backoff (2^attempts minutes); `dead` past the cap.
pub async fn fail(db: &Db, task: &Task, err: &str) -> AppResult<()> {
    let dead = task.attempts >= task.max_attempts;
    let backoff = 1_i64 << task.attempts.clamp(0, 6); // 2,4,8,16,32,64 min
    sqlx::query(
        "UPDATE task_queue SET status = $2, error = $3, lease_until = NULL, \
         run_after = CASE WHEN $2 = 'pending' THEN now() + ($4 || ' minutes')::interval \
                          ELSE run_after END, \
         updated_at = now() WHERE id = $1",
    )
    .bind(task.id)
    .bind(if dead { "dead" } else { "pending" })
    .bind(err)
    .bind(backoff)
    .execute(db)
    .await?;
    Ok(())
}

/// Housekeeping: finished/dead rows older than a day are noise.
pub async fn prune(db: &Db) -> AppResult<u64> {
    let cut = Utc::now() - Duration::hours(24);
    let n = sqlx::query(
        "DELETE FROM task_queue WHERE status IN ('done','dead') AND updated_at < $1",
    )
    .bind(cut)
    .execute(db)
    .await?
    .rows_affected();
    Ok(n)
}

/// Pending/running counts by kind, for the agent snapshot's busy signal.
pub async fn running_kinds(db: &Db, user: Uuid) -> AppResult<Vec<String>> {
    let rows = sqlx::query_as::<_, (String,)>(
        "SELECT kind FROM task_queue WHERE user_id = $1 AND status = 'running'",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(k,)| k).collect())
}
