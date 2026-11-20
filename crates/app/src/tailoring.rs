use ningyo_core::Store;
use ningyo_tailor::{daily_cap, run_pass, Claude, Model};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
    Arc,
};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct Tailoring {
    wake: Sender<bool>,
    pub working: Arc<AtomicBool>,
    pub changed: Arc<AtomicBool>,
}

fn decision(running: bool, due: Duration, pending: bool) -> (bool, bool) {
    let run = running && (due.is_zero() || pending);
    (run, pending && !run)
}

impl Tailoring {
    pub fn wake(&self, force: bool) {
        let _ = self.wake.send(force);
    }

    pub fn start(path: PathBuf) -> Self {
        let (wake, rx) = mpsc::channel();
        let working = Arc::new(AtomicBool::new(false));
        let changed = Arc::new(AtomicBool::new(false));
        let (state, refresh) = (working.clone(), changed.clone());
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let store = Store::open(&path).map_err(|e| e.to_string())?;
                let out = path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join("cvs");
                let (mut pending, mut last) = (false, None);
                loop {
                    let now = crate::popover::snapshot::now_secs();
                    let due = crate::discovery::due_in(last, now, EVERY);
                    let running = store.is_running().map_err(|e| e.to_string())?;
                    let (run, next) = decision(running, due, pending);
                    pending = next;
                    if run {
                        state.store(true, Ordering::Relaxed);
                        refresh.store(true, Ordering::Relaxed);
                        let pass = (|| {
                            let key = crate::credentials::key()?;
                            let model =
                                key.map(|key| Claude::from_store(&store, key)).transpose()?;
                            run_pass(
                                &store,
                                model.as_ref().map(|m| m as &dyn Model),
                                &out,
                                now,
                                daily_cap(&store)?,
                            )
                        })();
                        state.store(false, Ordering::Relaxed);
                        let message = match pass {
                            Ok(report) => format!(
                                "{} tailored · {} errors{}",
                                report.completed.len(),
                                report.errors.len(),
                                if report.capped {
                                    " · daily cap reached"
                                } else {
                                    ""
                                }
                            ),
                            Err(_) => "Tailoring failed — retry in 10 min".into(),
                        };
                        store
                            .set_setting("tailoring_result", &message)
                            .map_err(|e| e.to_string())?;
                        refresh.store(true, Ordering::Relaxed);
                        last = Some(crate::popover::snapshot::now_secs());
                    }
                    let message = if store.is_running().map_err(|e| e.to_string())? {
                        rx.recv_timeout(
                            crate::discovery::due_in(
                                last,
                                crate::popover::snapshot::now_secs(),
                                EVERY,
                            )
                            .max(Duration::from_secs(1)),
                        )
                    } else {
                        rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    match message {
                        Ok(force) => pending |= force,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    }
                }
            })();
            state.store(false, Ordering::Relaxed);
            refresh.store(true, Ordering::Relaxed);
            if result.is_err() {
                eprintln!("tailoring: worker stopped after a database error");
            }
        });
        Self {
            wake,
            working,
            changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn due_and_pause_preserve_forced_work() {
        assert_eq!(decision(false, Duration::ZERO, true), (false, true));
        assert_eq!(decision(true, EVERY, true), (true, false));
        assert_eq!(decision(true, EVERY, false), (false, false));
        assert_eq!(decision(true, Duration::ZERO, false), (true, false));
        assert_eq!(
            crate::discovery::due_in(Some(100), 699, EVERY),
            Duration::from_secs(1)
        );
        assert_eq!(
            crate::discovery::due_in(Some(100), 700, EVERY),
            Duration::ZERO
        );
        assert_eq!(crate::discovery::due_in(None, 100, EVERY), Duration::ZERO);
    }
}
