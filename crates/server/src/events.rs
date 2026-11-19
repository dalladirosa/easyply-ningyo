//! Domain event bus: append to `events`, fan out to per-user SSE subscribers.

use career_protocol::EventEnvelope;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

const CAP: usize = 512;

/// Subscribes users to their event stream; events also persist in `events`.
pub struct Bus {
    inner: Mutex<HashMap<Uuid, broadcast::Sender<Arc<EventEnvelope>>>>,
}

impl Bus {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    fn channel(&self, user: Uuid) -> broadcast::Sender<Arc<EventEnvelope>> {
        self.inner
            .lock()
            .unwrap()
            .entry(user)
            .or_insert_with(|| broadcast::channel(CAP).0)
            .clone()
    }

    /// The seq comes from the DB row `emit` just wrote — same number the SSE
    /// client's `Last-Event-ID` refers to.
    pub fn publish(&self, user: Uuid, seq: i64, kind: &str, entity_id: Option<String>) {
        let env = Arc::new(EventEnvelope {
            seq,
            kind: kind.to_string(),
            entity_id,
        });
        let _ = self.channel(user).send(env);
    }


    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<Arc<EventEnvelope>> {
        self.channel(user).subscribe()
    }
}

/// Append a domain event to `events` and fan it out to live SSE subscribers.
/// `entity_kind`/`entity_id` are free-text so both uuid ids and match keys work.
pub async fn emit(
    state: &crate::AppState,
    user: Uuid,
    kind: &str,
    entity_kind: Option<&str>,
    entity_id: Option<String>,
    payload: serde_json::Value,
) -> crate::error::AppResult<i64> {
    let seq: i64 = sqlx::query_scalar(
        "INSERT INTO events (user_id, kind, entity_kind, entity_id, payload) \
         VALUES ($1, $2, $3, $4, $5) RETURNING seq",
    )
    .bind(user)
    .bind(kind)
    .bind(entity_kind)
    .bind(&entity_id)
    .bind(&payload)
    .fetch_one(&state.db)
    .await?;
    state.events.publish(user, seq, kind, entity_id);
    Ok(seq)
}
