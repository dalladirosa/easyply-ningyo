//! Background sync: keeps `IslandSnapshot` current against the server.
//!
//! One thread: fetch `/v1/snapshot` → push `Input::Snapshot`, then stream
//! `/v1/events` (SSE) and refetch the snapshot on each event. Failures push
//! `Input::Online(false)` and retry with bounded backoff; the loop re-resolves
//! the session each attempt so a late token (M2.8 onboarding) just works.

use crate::island::Input;
use career_protocol::IslandSnapshot;
use crate::session::{self, Session};
use career_core::Settings;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Latest settings the sync thread should honor (server_url may change).
pub type SettingsHandle = Arc<RwLock<Settings>>;

/// Start the sync thread. `db_path` situates the snapshot cache file.
pub fn start(
    tx: Sender<Input>,
    settings: SettingsHandle,
    db_path: PathBuf,
    home: Option<PathBuf>,
) {
    std::thread::Builder::new()
        .name("sync".into())
        .spawn(move || loop {
            let cfg = settings.read().map(|s| s.clone()).unwrap_or_default();
            match session::resolve(&cfg, home.as_deref()) {
                Some(sess) => run(&tx, &sess, &db_path),
                None => {
                    // No token yet: stay quiet, poll occasionally.
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        })
        .expect("sync thread");
}

/// One session: fetch once, then hold the SSE stream. Returns on a fetch
/// error so the caller re-resolves (the token may have changed).
fn run(tx: &Sender<Input>, sess: &Session, db_path: &Path) {
    let cache = cache_file(db_path);

    // Kick off with one authoritative snapshot.
    // The feed resumes after the newest event the snapshot already reflects, so a
    // reconnect replays only what happened since, never the whole history.
    let mut last_id: i64 = match get_snapshot(sess) {
        Ok(snap) => {
            let seq = snap.seq;
            save_cache(&cache, &snap);
            send(tx, Input::Snapshot(Box::new(snap)));
            send(tx, Input::Online(true));
            seq
        }
        Err(e) => {
            eprintln!("sync: snapshot fetch failed: {e}");
            send(tx, Input::Online(false));
            return;
        }
    };

    // SSE: every event invalidates the snapshot; refetch (cheap, keeps one
    // code path until per-kind merging lands). `last_id` rides Last-Event-ID
    // on reconnect so server-side backfill covers the gap.
    let mut backoff = Duration::from_secs(1);
    let mut was_offline = false;
    loop {
        match sse(sess, last_id) {
            SseEnd::Event(id) => {
                last_id = last_id.max(id);
            }
            SseEnd::Closed(reason) => {
                eprintln!("sync: sse ended: {reason}");
                send(tx, Input::Online(false));
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        }
        match get_snapshot(sess) {
            Ok(snap) => {
                last_id = last_id.max(snap.seq);
                save_cache(&cache, &snap);
                send(tx, Input::Snapshot(Box::new(snap)));
                send(tx, Input::Online(true));
                // M6.4: reconnect catch-up - surface pending notifications that
                // arrived while the SSE stream was down.
                if was_offline {
                    catch_up(sess, tx);
                }
                was_offline = false;
                backoff = Duration::from_secs(1);
            }
            Err(e) => {
                eprintln!("sync: refetch failed: {e}");
                send(tx, Input::Online(false));
                was_offline = true;
            }
        }
    }
}

enum SseEnd {
    /// An event arrived; the snapshot is stale. Carries its id.
    Event(i64),
    /// The stream closed or errored.
    Closed(String),
}
fn send(tx: &Sender<Input>, i: Input) {
    let _ = tx.send(i);
}

/// `GET /v1/snapshot` → parsed `IslandSnapshot`.
fn get_snapshot(sess: &Session) -> Result<IslandSnapshot, String> {
    let url = format!("{}/v1/snapshot", sess.api_url);
    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", sess.token))
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| e.to_string())?;
    serde_json::from_reader(resp.into_reader())
        .map_err(|e| format!("snapshot decode: {e}"))
}

/// `GET /v1/events` as a blocking SSE reader. Sends `Last-Event-ID` so the
/// server back-fills the gap since `last_id`. Each completed `data:` block is
/// an event; returns its `id:` (or the envelope's seq) on the first one.
fn sse(sess: &Session, last_id: i64) -> SseEnd {
    let url = format!("{}/v1/events", sess.api_url);
    let resp = match ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", sess.token))
        .set("Accept", "text/event-stream")
        .set("Last-Event-ID", &last_id.to_string())
        .call()
    {
        Ok(r) => r,
        Err(e) => return SseEnd::Closed(e.to_string()),
    };
    let mut lines = BufReader::new(resp.into_reader());
    let mut data = String::new();
    let mut id: i64 = 0;
    loop {
        let mut line = String::new();
        match lines.read_line(&mut line) {
            Ok(0) => return SseEnd::Closed("stream closed".into()),
            Ok(_) => {
                let line = line.trim_end();
                if let Some(rest) = line.strip_prefix("data:") {
                    data.push_str(rest.trim_start());
                } else if let Some(rest) = line.strip_prefix("id:") {
                    id = rest.trim().parse().unwrap_or(id);
                } else if line.is_empty() {
                    if data.is_empty() {
                        continue; // comment/heartbeat blank line
                    }
                    return SseEnd::Event(id.max(last_id));
                }
            }
            Err(e) => return SseEnd::Closed(e.to_string()),
        }
    }
}

fn cache_file(db_path: &Path) -> PathBuf {
    db_path.with_extension("snapshot.json")
}

fn save_cache(path: &Path, snap: &IslandSnapshot) {
    if let Ok(s) = serde_json::to_string(snap) {
        let _ = std::fs::write(path, s);
    }
}

/// Snapshot cached on disk for offline boot; `None` when unreadable.
pub fn load_cache(db_path: &Path) -> Option<IslandSnapshot> {
    let s = std::fs::read_to_string(cache_file(db_path)).ok()?;
    serde_json::from_str(&s).ok()
}

/// M6.4: on reconnect, one grouped notice for notifications that arrived while
/// the SSE stream was down, so nothing is silently dropped.
fn catch_up(sess: &Session, tx: &Sender<Input>) {
    let url = format!("{}/v1/notifications", sess.api_url);
    let Ok(resp) = ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", sess.token))
        .timeout(Duration::from_secs(10))
        .call()
    else {
        return;
    };
    let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader()) else {
        return;
    };
    let Some(arr) = v["notifications"].as_array() else { return };
    let new_high = arr
        .iter()
        .filter(|n| n["priority"].as_str() == Some("high") && n["read"].as_bool() != Some(true))
        .count();
    if new_high > 0 {
        // The pending items land in the next snapshot anyway; this wakes the
        // island so the user sees them promptly instead of on the next tick.
        send(tx, Input::ApiDone { ok: true });
    }
}
