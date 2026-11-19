//! `GET /v1/snapshot`: the full `IslandSnapshot` the menu bar renders. One fetch
//! paints the island; `GET /v1/events` (SSE) keeps it current.

use crate::db::Db;
use crate::error::AppResult;
use crate::AppState;
use career_protocol::{
    ActivityItem, AgentState, AgentSummary, IslandSnapshot, Timestamp, TodayCounts,
};
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

/// Build the island snapshot for `user`. Applications/approvals tables land in
/// M3+; until then those lists are empty and only the activity + counts fields
/// carry real data.
pub async fn get(state: &Arc<AppState>, user: Uuid) -> AppResult<IslandSnapshot> {
    let db = &state.db;

    let seq: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM events WHERE user_id = $1")
        .bind(user)
        .fetch_one(db)
        .await?;

    let policy = agent_policy(db, user).await?;
    let (paused, autonomy) = policy;

    let agent = AgentSummary {
        state: if paused { AgentState::Paused } else { AgentState::Idle },
        paused,
        autonomy,
        current: None,
    };

    let today = TodayCounts {
        approvals_pending: pending_approvals(db, user).await.unwrap_or(0),
        ..Default::default()
    };

    let activity = recent_activity(db, user).await?;
    let latest = activity.first().cloned();

    Ok(IslandSnapshot {
        seq,
        generated_at: chrono::Utc::now(),
        demo: false,
        agent,
        today,
        latest,
        activity,
        approvals: Vec::new(),
        applications: Vec::new(),
    })
}

async fn agent_policy(db: &Db, user: Uuid) -> AppResult<(bool, String)> {
    let row: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT policy FROM preferences WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    let policy = row.unwrap_or_default();
    let paused = policy.get("paused").and_then(|v| v.as_bool()).unwrap_or(false)
        || policy
            .get("autonomy")
            .and_then(|v| v.as_str())
            .map(|a| a == "off")
            .unwrap_or(false);
    let autonomy = policy
        .get("autonomy")
        .and_then(|v| v.as_str())
        .unwrap_or("copilot")
        .to_string();
    Ok((paused, autonomy))
}

/// Pending approvals are an M5 table; the count is best-effort until it exists.
async fn pending_approvals(_db: &Db, _user: Uuid) -> AppResult<u32> {
    Ok(0)
}

async fn recent_activity(db: &Db, user: Uuid) -> AppResult<Vec<ActivityItem>> {
    let rows = sqlx::query(
        "SELECT seq, kind, entity_kind, entity_id, payload, created_at \
         FROM events WHERE user_id = $1 ORDER BY seq DESC LIMIT 20",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let kind: String = r.get("kind");
            let entity_kind: Option<String> = r.get("entity_kind");
            let entity_id: Option<String> = r.get("entity_id");
            let payload: serde_json::Value = r.get("payload");
            let at: Timestamp = r.get("created_at");
            let message = payload
                .get("message")
                .and_then(|m| m.as_str())
                .map(String::from)
                .unwrap_or_else(|| kind.clone());
            ActivityItem {
                id: r.get("seq"),
                at,
                kind,
                message,
                application_id: if entity_kind.as_deref() == Some("application") {
                    entity_id.and_then(|s| Uuid::parse_str(&s).ok())
                } else {
                    None
                },
            }
        })
        .collect())
}
