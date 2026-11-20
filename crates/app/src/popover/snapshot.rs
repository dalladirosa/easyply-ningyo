//! Everything the popover shows, read from the store in one go.

use ningyo_core::{Application, NeedsYouVm, PipelineVm, Stage, Status, Store, DEFAULT_GOAL};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_SECS: i64 = 86_400;

#[derive(Clone, Debug)]
pub struct Snapshot {
    /// Same order as `pipeline.rows`.
    pub apps: Vec<Application>,
    pub pipeline: PipelineVm,
    pub needs: NeedsYouVm,
    pub running: bool,
    pub tailoring: bool,
    pub now: i64,
    pub tz_offset_secs: i32,
}

impl Snapshot {
    /// A store error is logged and shown as an empty pipeline, never swallowed silently.
    pub fn load(store: &Store) -> Snapshot {
        let apps = store.list().unwrap_or_else(|e| {
            eprintln!("popover: cannot list applications: {e}");
            Vec::new()
        });
        let running = store.is_running().unwrap_or_else(|e| {
            eprintln!("popover: cannot read running flag: {e}");
            false
        });
        Snapshot::from_parts(apps, running, now_secs(), local_offset_secs())
    }

    pub fn from_parts(
        apps: Vec<Application>,
        running: bool,
        now: i64,
        tz_offset_secs: i32,
    ) -> Snapshot {
        Snapshot {
            pipeline: PipelineVm::build(&apps, now, tz_offset_secs, DEFAULT_GOAL),
            needs: NeedsYouVm::build(&apps),
            apps,
            running,
            tailoring: false,
            now,
            tz_offset_secs,
        }
    }

    /// First application still being worked on by the agent (Found, Matched or Tailoring).
    pub fn live(&self) -> Option<(&Application, usize)> {
        self.apps
            .iter()
            .filter(|a| {
                matches!(
                    a.status,
                    Status::InStage(Stage::Found | Stage::Matched | Stage::Tailoring)
                )
            })
            .max_by_key(|a| {
                (
                    a.status == Status::InStage(Stage::Tailoring),
                    a.updated_at,
                    a.id,
                )
            })
            .map(|a| {
                (
                    a,
                    match a.status {
                        _ if self.tailoring => 2,
                        Status::InStage(Stage::Tailoring) => 2,
                        Status::InStage(Stage::Matched) => 1,
                        _ => 0,
                    },
                )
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
    use ningyo_core::{NewApplication, Question};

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

    #[test]
    fn live_uses_recency_not_jobs_priority_order() {
        let store = Store::open_in_memory().unwrap();
        let old = store
            .insert(
                &NewApplication {
                    company: "Old".into(),
                    role: "Engineer".into(),
                    match_pct: 80,
                },
                10,
            )
            .unwrap();
        let new = store
            .insert(
                &NewApplication {
                    company: "New".into(),
                    role: "Engineer".into(),
                    match_pct: 80,
                },
                20,
            )
            .unwrap();
        let mut apps = store.list().unwrap();
        apps.reverse();
        apps[0].priority = 1;
        assert_eq!(apps[0].id, old.id);
        let snap = Snapshot::from_parts(apps, true, 30, 0);
        assert_eq!(snap.live().unwrap().0.id, new.id);
    }
}
