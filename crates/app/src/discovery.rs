use ningyo_core::{Store, StoreError};
use ningyo_discovery::{run_pass, HttpFetch};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
    Arc,
};
use std::time::Duration;

pub const RESULT: &str = "discovery_result";

#[derive(Clone)]
pub struct Discovery {
    wake: Sender<bool>,
    pub checking: Arc<AtomicBool>,
}

pub fn due_in(last: Option<i64>, now: i64, every: Duration) -> Duration {
    match last {
        None => Duration::ZERO,
        Some(last) if last > now => Duration::ZERO,
        Some(last) => every.saturating_sub(Duration::from_secs(now.saturating_sub(last) as u64)),
    }
}

fn wait_for(running: bool, failed: bool, due: Duration, every: Duration) -> Option<Duration> {
    if !running {
        None
    } else if failed {
        Some(every.min(Duration::from_secs(300)))
    } else {
        Some(due.max(Duration::from_secs(1)))
    }
}

fn pass_decision(running: bool, due: Duration, pending: bool, has_filter: bool) -> (bool, bool) {
    if !has_filter {
        return (false, false);
    }
    let run = running && (pending || due.is_zero());
    (run, pending && !run)
}

pub fn elapsed_label(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

impl Discovery {
    pub fn wake(&self, force: bool) {
        let _ = self.wake.send(force);
    }

    pub fn start(path: PathBuf, tailoring: crate::tailoring::Tailoring) -> Self {
        let (wake, rx) = mpsc::channel();
        let checking = Arc::new(AtomicBool::new(false));
        let state = checking.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), StoreError> {
                let store = Store::open(&path)?;
                let every = Duration::from_secs(
                    std::env::var("NINGYO_DISCOVERY_EVERY")
                        .ok()
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|n| *n > 0)
                        .unwrap_or(3600),
                );
                let fetch = HttpFetch::default();
                let mut force = false;
                loop {
                    let mut failed = false;
                    let last = store
                        .setting(RESULT)?
                        .and_then(|s| s.split(',').next()?.parse().ok());
                    let delay = due_in(last, crate::popover::snapshot::now_secs(), every);
                    let (run, pending) = pass_decision(
                        store.is_running()?,
                        delay,
                        force,
                        store.rules()?.has_filter(),
                    );
                    force = pending;
                    if run {
                        state.store(true, Ordering::Relaxed);
                        let pass = run_pass(&store, &fetch, crate::popover::snapshot::now_secs());
                        state.store(false, Ordering::Relaxed);
                        tailoring.wake(true);
                        match pass {
                            Ok(report) if store.is_running()? => {
                                let errors = report
                                    .companies
                                    .iter()
                                    .filter(|c| !c.errors.is_empty())
                                    .count();
                                if errors > 0 {
                                    eprintln!("discovery: {errors} companies failed");
                                }
                                store.set_setting(
                                    RESULT,
                                    &format!(
                                        "{},{},{},{}",
                                        crate::popover::snapshot::now_secs(),
                                        report.new,
                                        report.matched,
                                        errors
                                    ),
                                )?;
                            }
                            Ok(_) => {}
                            Err(_) => {
                                failed = true;
                                eprintln!("discovery: pass failed");
                            }
                        }
                    }
                    let last = store
                        .setting(RESULT)?
                        .and_then(|s| s.split(',').next()?.parse().ok());
                    let wait = wait_for(
                        store.is_running()? && store.rules()?.has_filter(),
                        failed,
                        due_in(last, crate::popover::snapshot::now_secs(), every),
                        every,
                    );
                    let message = match wait {
                        Some(wait) => rx.recv_timeout(wait),
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };
                    force |= match message {
                        Ok(force) => force,
                        Err(RecvTimeoutError::Timeout) => failed,
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    };
                }
            })();
            if result.is_err() {
                eprintln!("discovery: worker stopped after a database error");
            }
        });
        Self { wake, checking }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_force_is_preserved_until_resume_and_then_consumed() {
        let hour = Duration::from_secs(3600);
        let (run, pending) = pass_decision(false, hour, true, true);
        assert!(!run);
        assert!(pending);
        let (run, pending) = pass_decision(false, hour, pending, true);
        assert!(!run);
        assert!(pending);
        let (run, pending) = pass_decision(true, hour, pending, true);
        assert!(run);
        assert!(!pending);
        assert_eq!(pass_decision(true, hour, pending, true), (false, false));
        assert_eq!(
            pass_decision(true, Duration::ZERO, false, true),
            (true, false)
        );
        assert_eq!(
            pass_decision(false, Duration::ZERO, false, true),
            (false, false)
        );
    }

    #[test]
    fn missing_filters_block_all_passes_and_discard_forced_requests() {
        let hour = Duration::from_secs(3600);
        for running in [false, true] {
            for due in [Duration::ZERO, hour] {
                for pending in [false, true] {
                    assert_eq!(pass_decision(running, due, pending, false), (false, false));
                }
            }
        }
        let (_, pending) = pass_decision(false, hour, true, false);
        assert_eq!(pass_decision(true, hour, pending, true), (false, false));
        assert_eq!(pass_decision(true, hour, true, true), (true, false));
    }

    #[test]
    fn waits_for_wake_when_paused_and_backs_off_after_failure() {
        let hour = Duration::from_secs(3600);
        assert_eq!(wait_for(false, false, Duration::ZERO, hour), None);
        assert_eq!(wait_for(false, true, Duration::ZERO, hour), None);
        assert_eq!(
            wait_for(true, true, Duration::ZERO, hour),
            Some(Duration::from_secs(300))
        );
        let minute = Duration::from_secs(60);
        assert_eq!(wait_for(true, true, hour, minute), Some(minute));
        assert_eq!(wait_for(true, false, minute, hour), Some(minute));
        assert_eq!(
            wait_for(true, false, Duration::ZERO, hour),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn elapsed_labels_use_minutes_hours_and_days() {
        for (seconds, expected) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 min ago"),
            (3599, "59 min ago"),
            (3600, "1 h ago"),
            (86399, "23 h ago"),
            (86400, "1 d ago"),
            (172800, "2 d ago"),
        ] {
            assert_eq!(elapsed_label(seconds), expected);
        }
    }
    #[test]
    fn schedule_handles_missing_overdue_recent_and_backwards_clock() {
        let hour = Duration::from_secs(3600);
        assert_eq!(due_in(None, 100, hour), Duration::ZERO);
        assert_eq!(due_in(Some(100), 3700, hour), Duration::ZERO);
        assert_eq!(due_in(Some(100), 200, hour), Duration::from_secs(3500));
        assert_eq!(due_in(Some(200), 100, hour), Duration::ZERO);
    }
}
