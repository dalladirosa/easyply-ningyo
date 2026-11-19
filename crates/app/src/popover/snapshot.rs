//! Everything the popover shows, read from the store in one go.

use career_core::{Application, NeedsYouVm, PipelineVm, Settings, Stage, Status, Store};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_SECS: i64 = 86_400;

#[derive(Clone, Debug)]
pub struct Snapshot {
    /// Same order as `pipeline.rows`.
    pub apps: Vec<Application>,
    pub pipeline: PipelineVm,
    pub needs: NeedsYouVm,
    pub running: bool,
    /// Set when the store could not be read; the popover says so instead of "paused".
    pub error: Option<String>,
    pub now: i64,
    pub tz_offset_secs: i32,
}

impl Snapshot {
    /// A store error is logged and kept in `error`, never swallowed silently.
    pub fn load(store: &Store) -> Snapshot {
        let mut error = None;
        let mut note = |what: &str, e: career_core::StoreError| {
            eprintln!("popover: cannot read {what}: {e}");
            error = Some(format!("Career Island cannot read its data ({what})"));
        };
        let apps = store.list().unwrap_or_else(|e| {
            note("applications", e);
            Vec::new()
        });
        let running = store.is_running().unwrap_or_else(|e| {
            note("running flag", e);
            false
        });
        let goal = Settings::load(store)
            .map(|s| s.daily_goal)
            .unwrap_or_else(|e| {
                note("settings", e);
                Settings::default().daily_goal
            });
        Snapshot {
            error,
            ..Snapshot::from_parts(apps, running, goal, now_secs(), local_offset_secs())
        }
    }

    pub fn from_parts(
        apps: Vec<Application>,
        running: bool,
        goal: u32,
        now: i64,
        tz_offset_secs: i32,
    ) -> Snapshot {
        Snapshot {
            pipeline: PipelineVm::build(&apps, now, tz_offset_secs, goal),
            needs: NeedsYouVm::build(&apps),
            apps,
            running,
            error: None,
            now,
            tz_offset_secs,
        }
    }

    /// First application still being worked on by the agent (Found, Matched or Tailoring).
    pub fn live(&self) -> Option<(&Application, usize)> {
        self.apps.iter().find_map(|a| match a.status {
            Status::InStage(Stage::Found) => Some((a, 0)),
            Status::InStage(Stage::Matched) => Some((a, 1)),
            Status::InStage(Stage::Tailoring) => Some((a, 2)),
            _ => None,
        })
    }
}

pub fn now_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => {
            eprintln!("clock is before 1970: {e}");
            0
        }
    }
}

/// Seconds east of UTC for the local zone now; 0 (UTC) if it cannot be read.
pub fn local_offset_secs() -> i32 {
    // SAFETY: localtime_r only writes into the zeroed `tm` we pass; `t` is a valid time_t.
    unsafe {
        let t: libc::time_t = now_secs();
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            eprintln!("popover: localtime_r failed, using UTC");
            return 0;
        }
        tm.tm_gmtoff as i32
    }
}

/// "now", "2m", "1h", "3d" for an event at `then`.
pub fn relative_time(now: i64, then: i64) -> String {
    let secs = (now - then).max(0);
    match secs {
        0..=59 => "now".into(),
        60..=3_599 => format!("{}m", secs / 60),
        3_600..=86_399 => format!("{}h", secs / 3_600),
        _ => format!("{}d", secs / DAY_SECS),
    }
}

/// One letter per day for the last seven days, ending today (`[6]`).
pub fn week_letters(now: i64, tz_offset_secs: i32) -> [char; 7] {
    const LETTERS: [char; 7] = ['S', 'M', 'T', 'W', 'T', 'F', 'S'];
    // 1970-01-01 was a Thursday, index 4 with Sunday = 0.
    let today = (now + i64::from(tz_offset_secs)).div_euclid(DAY_SECS);
    std::array::from_fn(|i| LETTERS[(today - 6 + i as i64 + 4).rem_euclid(7) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_core::{NewApplication, Question};

    #[test]
    fn relative_time_buckets() {
        assert_eq!(relative_time(100, 100), "now");
        assert_eq!(relative_time(100, 200), "now");
        assert_eq!(relative_time(180, 60), "2m");
        assert_eq!(relative_time(3_700, 0), "1h");
        assert_eq!(relative_time(3 * DAY_SECS + 5, 0), "3d");
    }

    #[test]
    fn week_letters_end_on_today() {
        // 1970-01-01 (Thursday) 12:00 UTC: the week reads F S S M T W T.
        assert_eq!(week_letters(43_200, 0), ['F', 'S', 'S', 'M', 'T', 'W', 'T']);
        // Same instant at UTC+13 is already Friday.
        assert_eq!(week_letters(43_200, 13 * 3_600)[6], 'F');
    }

    #[test]
    fn empty_store_gives_empty_snapshot() {
        let store = Store::open_in_memory().unwrap();
        let snap = Snapshot::load(&store);
        assert!(snap.pipeline.rows.is_empty());
        assert!(snap.live().is_none());
        assert_eq!(snap.pipeline.summary.ring_fraction(), 0.0);
        assert!(snap.running);
    }

    #[test]
    fn store_error_is_reported_not_paused() {
        let path = std::env::temp_dir().join(format!("ci-snap-{}.db", std::process::id()));
        let store = Store::open(&path).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("DROP TABLE applications", [])
            .unwrap();
        let snap = Snapshot::load(&store);
        let _ = std::fs::remove_file(&path);
        assert!(snap.error.is_some());
        assert!(snap.apps.is_empty());
    }

    #[test]
    fn live_picks_first_working_row_and_running_follows_store() {
        let store = Store::open_in_memory().unwrap();
        let mut ids = Vec::new();
        for c in ["A", "B", "C"] {
            let new = NewApplication {
                company: c.into(),
                role: "R".into(),
                match_pct: 80,
            };
            ids.push(store.insert(&new, 10).unwrap().id);
        }
        let q = Question {
            key: "k".into(),
            prompt: "p".into(),
        };
        let ask = Status::InStage(Stage::Found).ask(q).unwrap();
        store.set_status(ids[0], &ask, 20).unwrap();
        store
            .set_status(ids[1], &Status::InStage(Stage::Tailoring), 30)
            .unwrap();
        let snap = Snapshot::load(&store);
        let (app, step) = snap.live().unwrap();
        assert_eq!((app.id, step), (ids[1], 2));

        store.set_running(false).unwrap();
        assert!(!Snapshot::load(&store).running);
        store.set_running(true).unwrap();
        assert!(Snapshot::load(&store).running);
    }
}
