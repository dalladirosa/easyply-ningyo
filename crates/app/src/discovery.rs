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

impl Discovery {
    pub fn wake(&self, force: bool) {
        let _ = self.wake.send(force);
    }

    pub fn start(path: PathBuf) -> Self {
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
                    let last = store
                        .setting(RESULT)?
                        .and_then(|s| s.split(',').next()?.parse().ok());
                    let delay = due_in(last, crate::popover::snapshot::now_secs(), every);
                    if store.is_running()? && (force || delay.is_zero()) {
                        state.store(true, Ordering::Relaxed);
                        let pass = run_pass(&store, &fetch, crate::popover::snapshot::now_secs());
                        state.store(false, Ordering::Relaxed);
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
                            Err(_) => eprintln!("discovery: pass failed"),
                        }
                    }
                    let last = store
                        .setting(RESULT)?
                        .and_then(|s| s.split(',').next()?.parse().ok());
                    let wait = due_in(last, crate::popover::snapshot::now_secs(), every)
                        .max(Duration::from_secs(1));
                    force = match rx.recv_timeout(wait) {
                        Ok(force) => force,
                        Err(RecvTimeoutError::Timeout) => false,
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
    fn schedule_handles_missing_overdue_recent_and_backwards_clock() {
        let hour = Duration::from_secs(3600);
        assert_eq!(due_in(None, 100, hour), Duration::ZERO);
        assert_eq!(due_in(Some(100), 3700, hour), Duration::ZERO);
        assert_eq!(due_in(Some(100), 200, hour), Duration::from_secs(3500));
        assert_eq!(due_in(Some(200), 100, hour), Duration::ZERO);
    }
}
