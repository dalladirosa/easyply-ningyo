//! Domain event bus: append to `events`, fan out to per-user SSE subscribers.

use career_protocol::EventEnvelope;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

const CAP: usize = 512;

/// Subscribes users to their event stream; events also persist in `events`.
pub struct Bus {
    inner: Mutex<HashMap<Uuid, broadcast::Sender<Arc<EventEnvelope>>>>,
    seq: AtomicU64,
}

impl Bus {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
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

    /// In-memory seq only; the authoritative seq is the DB `events.seq`. For SSE
    /// replay the client sends `Last-Event-ID` and the handler back-fills from the DB.
    pub fn publish(&self, user: Uuid, kind: &str, entity_id: Option<String>) {
        let env = Arc::new(EventEnvelope {
            seq: self.seq.fetch_add(1, Ordering::SeqCst) as i64,
            kind: kind.to_string(),
            entity_id,
        });
        let _ = self.channel(user).send(env);
    }

    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<Arc<EventEnvelope>> {
        self.channel(user).subscribe()
    }
}
