/// Debug builds print dev-script breadcrumbs; release builds stay quiet. Never log personal data.
macro_rules! dev_log {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            println!($($arg)*);
        }
    };
}

mod assets;
mod credentials;
mod db_path;
mod discovery;
mod hover;
mod instance;
mod popover;
mod seed;
mod tailoring;
mod tray;
mod tray_icon_art;

use db_path::{db_path, seed_allowed, DbSource};
use gpui::{App, Application, AsyncApp, PathPromptOptions, WindowHandle};
use hover::{needs_pointer, HoverAction, HoverTracker, Zone};
use ningyo_core::{icon_state, open_or_reset, IconState, Store};
use popover::snapshot::{now_secs, Snapshot};
use popover::{CvImport, PopoverView, Signals};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tray_icon::TrayIconEvent;

const POLL: Duration = Duration::from_millis(30);
const HOVER_GRACE: Duration = Duration::from_millis(400);
const REFRESH_EVERY: Duration = Duration::from_secs(5);
const FRAME_EVERY: Duration = Duration::from_millis(100);
/// Icon rect used by `NINGYO_AUTO_OPEN`, as a real icon left of the notch would report it.
const DEV_ICON: Zone = Zone {
    x0: 880.0,
    y0: 0.0,
    x1: 916.0,
    y1: 33.0,
};

/// Dev only: `NINGYO_AUTO_OPEN=1` opens the popover at start-up under `DEV_ICON` and never
/// closes it on pointer movement, for when the real icon is hidden behind the notch.
fn auto_open() -> bool {
    std::env::var("NINGYO_AUTO_OPEN").as_deref() == Ok("1")
}

/// Dev only: `NINGYO_ICON_STATE=idle|working|needs|good` overrides the state derived from the store.
fn icon_override() -> Option<IconState> {
    let v = std::env::var("NINGYO_ICON_STATE").ok()?;
    Some(match v.as_str() {
        "working" => IconState::Working,
        "needs" => IconState::NeedsYou(1),
        "good" => IconState::GoodNews,
        _ => IconState::Idle,
    })
}

/// Exits before any UI exists if another instance holds the lock next to the database.
fn open_store(path: &Path, source: DbSource) -> (Rc<Store>, instance::InstanceLock) {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    // Only the default app directory may be tightened; a dev override may sit in any directory.
    let tighten = source == DbSource::Default;
    let lock = instance::acquire_instance_lock(dir, tighten).unwrap_or_else(|e| {
        eprintln!("ningyo: {e} (lock in {}); exiting", dir.display());
        std::process::exit(1);
    });
    let now = now_secs();
    let store = open_or_reset(path, now, tighten).unwrap_or_else(|e| {
        eprintln!("cannot open {}: {e}", path.display());
        std::process::exit(1);
    });
    let seed_env = std::env::var("NINGYO_SEED").ok();
    if seed_allowed(source, seed_env.as_deref()) {
        if let Err(e) = seed::seed_if_empty(&store, now, &dir.join("cvs")) {
            eprintln!("seed failed: {e}");
        }
    } else if seed_env.is_some() {
        eprintln!("ningyo: NINGYO_SEED ignored: sample data needs an explicit NINGYO_DB file");
    }
    (Rc::new(store), lock)
}

/// `cx.update` wraps the closure's own `Result` (e.g. `handle.update`) in an outer one for
/// "app gone"; both layers mean the update did not happen.
fn flatten_update<T, E1: std::fmt::Display, E2: std::fmt::Display>(
    r: Result<Result<T, E2>, E1>,
) -> Result<T, String> {
    match r {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

fn finish_cv_import(
    store: &Store,
    signals: &Signals,
    result: Option<Result<(ningyo_core::cv::Cv, String), String>>,
) {
    if let Some(result) = result {
        let saved = result.and_then(|(cv, source_name)| {
            store
                .set_profile(&ningyo_core::store::Profile {
                    cv,
                    source_name,
                    imported_at: now_secs(),
                })
                .map_err(|e| e.to_string())
        });
        match saved {
            Ok(()) => {
                signals.refresh.set(true);
                if let Some(worker) = &signals.tailoring {
                    worker.wake(true);
                }
            }
            Err(error) => *signals.import_error.borrow_mut() = Some(error),
        }
    }
    signals.cv_import.set(CvImport::Finished);
}

/// Global pointer position in points, top-left origin. GPUI never reports the
/// pointer leaving a non-key pop-up, so closing is driven by polling this.
fn pointer() -> Option<(f32, f32)> {
    use core_graphics::event::CGEvent;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    let src = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
    let p = CGEvent::new(src).ok()?.location();
    Some((p.x as f32, p.y as f32))
}

/// Icon rect of any tray event, converted to points; `entered` is true for `Enter`.
fn drain_tray_events() -> (Option<Zone>, bool) {
    let (mut zone, mut entered) = (None, false);
    while let Ok(event) = TrayIconEvent::receiver().try_recv() {
        let rect = match &event {
            TrayIconEvent::Enter { rect, .. } => {
                entered = true;
                rect
            }
            TrayIconEvent::Move { rect, .. }
            | TrayIconEvent::Leave { rect, .. }
            | TrayIconEvent::Click { rect, .. } => rect,
            _ => continue,
        };
        zone = Some(tray::icon_zone(rect, tray::display_scale()));
    }
    (zone, entered)
}

struct Shell {
    store: Rc<Store>,
    tray: tray_icon::TrayIcon,
    override_state: Option<IconState>,
    state: IconState,
    frame: u32,
    window: Option<WindowHandle<PopoverView>>,
    tracker: HoverTracker,
    signals: Rc<Signals>,
}

impl Shell {
    /// Reloads the store, repaints the tray, and refreshes an open popover.
    fn refresh(&mut self, cx: &AsyncApp) -> Snapshot {
        let mut snap = Snapshot::load(&self.store);
        snap.tailoring = self
            .signals
            .tailoring
            .as_ref()
            .is_some_and(|worker| worker.working.load(std::sync::atomic::Ordering::Relaxed));
        self.state = self
            .override_state
            .unwrap_or_else(|| icon_state(&snap.apps, snap.running));
        tray::set_state(&self.tray, self.state, self.frame);
        if let Some(handle) = self.window {
            let fresh = snap.clone();
            // Either error means the window is gone (the app update itself failed, or the window was closed).
            let updated = flatten_update(cx.update(|cx| {
                handle.update(cx, |view, window, cx| view.set_snapshot(fresh, window, cx))
            }));
            if updated.is_err() {
                self.window = None;
                self.tracker.reset();
                self.signals.editing.set(None);
            }
        }
        snap
    }

    fn open(&mut self, cx: &AsyncApp, icon: &Zone) {
        if self.signals.cv_import.get().blocks_popover() {
            return;
        }
        let snap = self.refresh(cx);
        let (store, signals) = (self.store.clone(), self.signals.clone());
        match cx.update(|cx| popover::open(cx, icon, store, snap, signals)) {
            Ok(Ok(handle)) => {
                self.window = Some(handle);
                dev_log!("open");
            }
            Ok(Err(e)) => {
                eprintln!("popover: cannot open window: {e}");
                self.tracker.reset();
            }
            Err(e) => {
                eprintln!("popover: app is gone: {e}");
                self.tracker.reset();
            }
        }
    }

    fn close(&mut self, cx: &AsyncApp) {
        self.tracker.reset();
        self.signals.editing.set(None);
        if let Some(handle) = self.window.take() {
            let closed = flatten_update(
                cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window())),
            );
            if let Err(e) = closed {
                eprintln!("popover: cannot close window: {e}");
            }
            dev_log!("closed");
        }
    }

    fn import_profile(&mut self, cx: &AsyncApp) {
        self.close(cx);
        self.signals.cv_import.set(CvImport::Picking);
        let picker = cx.update(|cx| {
            cx.activate(true);
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Import CV (txt, md, pdf, docx, rtf, doc)".into()),
            })
        });
        let (store, signals) = (self.store.clone(), self.signals.clone());
        cx.spawn(async move |cx| {
            let result = match picker {
                Ok(picker) => match picker.await {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            Some(
                                cx.background_executor()
                                    .spawn(async move { ningyo_tailor::import_cv(&path) })
                                    .await,
                            )
                        } else {
                            None
                        }
                    }
                    Ok(Ok(None)) => None,
                    _ => Some(Err("Could not open the file picker".into())),
                },
                Err(_) => Some(Err("Could not open the file picker".into())),
            };
            finish_cv_import(&store, &signals, result);
        })
        .detach();
    }

    /// Ends editing when the panel never became key, lost key status unobserved, or sat idle,
    /// so the hover tracker can never stay bypassed.
    fn expire_editing(&mut self, cx: &AsyncApp, now: Instant) {
        let Some(editing) = self.signals.editing.get() else {
            return;
        };
        let active = self.window.is_some_and(|handle| {
            flatten_update(
                cx.update(|cx| handle.update(cx, |_, window, _| window.is_window_active())),
            )
            .unwrap_or(false)
        });
        if popover::needs_you::editing_expired(editing, now, active) {
            dev_log!("editing released (window active: {active})");
            self.signals.editing.set(None);
        }
    }

    fn animate(&mut self) {
        if matches!(self.state, IconState::Working | IconState::NeedsYou(_)) {
            self.frame = self.frame.wrapping_add(1);
            tray::set_state(&self.tray, self.state, self.frame);
        }
    }
}

fn main() {
    Application::new()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            popover::register_fonts(cx);
            let (path, source) = db_path();
            let (store, lock) = open_store(&path, source);
            let tailoring = tailoring::Tailoring::start(path.clone());
            let discovery = discovery::Discovery::start(path, tailoring.clone());
            let first = Snapshot::load(&store);
            let override_state = icon_override();
            let state = override_state.unwrap_or_else(|| icon_state(&first.apps, first.running));
            let mut shell = Shell {
                tray: tray::build_tray(state),
                store,
                override_state,
                state,
                frame: 0,
                window: None,
                tracker: HoverTracker::new(HOVER_GRACE),
                signals: Rc::new(Signals {
                    discovery: Some(discovery),
                    tailoring: Some(tailoring),
                    ..Signals::default()
                }),
            };
            cx.spawn(async move |cx| {
                let _lock = lock; // held for the process lifetime: this loop never returns
                let auto = auto_open();
                let mut icon: Option<Zone> = None;
                if auto {
                    shell.open(cx, &DEV_ICON);
                }
                let (mut last_refresh, mut last_frame) = (Instant::now(), Instant::now());
                loop {
                    cx.background_executor().timer(POLL).await;
                    let (seen, entered) = drain_tray_events();
                    icon = seen.or(icon);
                    let now = Instant::now();
                    match shell.signals.cv_import.get() {
                        CvImport::Requested => shell.import_profile(cx),
                        CvImport::Finished => {
                            shell.signals.cv_import.set(CvImport::Idle);
                            shell.signals.reopen_profile.set(true);
                            shell.open(
                                cx,
                                if auto {
                                    &DEV_ICON
                                } else {
                                    icon.as_ref().unwrap_or(&DEV_ICON)
                                },
                            );
                        }
                        _ => {}
                    }
                    let tailored = shell.signals.tailoring.as_ref().is_some_and(|worker| {
                        worker
                            .changed
                            .swap(false, std::sync::atomic::Ordering::Relaxed)
                    });
                    if shell.signals.refresh.take() || tailored {
                        shell.refresh(cx);
                    }
                    // While the answer field has focus the tracker is not consulted at all, so it cannot
                    // close the popover or fall out of step with it.
                    shell.expire_editing(cx, now);
                    let tracking = !auto
                        && shell.signals.editing.get().is_none()
                        && !shell.signals.cv_import.get().blocks_popover();
                    // Only an Enter event may open it; once open, polling decides when to close.
                    let poll = tracking && needs_pointer(shell.window.is_some(), entered);
                    let pointer_at = icon
                        .as_ref()
                        .filter(|_| poll)
                        .and_then(|i| Some((i, pointer()?)));
                    if let Some((icon, p)) = pointer_at {
                        let zone = shell
                            .window
                            .map(|_| popover::zone_for(icon, screen_width()));
                        match shell.tracker.update(now, p, icon, zone.as_ref()) {
                            HoverAction::Open => {
                                shell.open(cx, icon);
                            }
                            HoverAction::Close => shell.close(cx),
                            HoverAction::None => {}
                        }
                    }
                    if now.duration_since(last_refresh) >= REFRESH_EVERY {
                        last_refresh = now;
                        shell.refresh(cx);
                    }
                    if now.duration_since(last_frame) >= FRAME_EVERY {
                        last_frame = now;
                        shell.animate();
                    }
                }
            })
            .detach();
        });
}

/// Main display width in points, to keep the popover on screen.
fn screen_width() -> Option<f32> {
    let w = core_graphics::display::CGDisplay::main()
        .bounds()
        .size
        .width as f32;
    (w > 0.0).then_some(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_blocks_only_until_completion_and_preserves_results() {
        assert!(!CvImport::Idle.blocks_popover());
        assert!(CvImport::Requested.blocks_popover());
        assert!(CvImport::Picking.blocks_popover());
        assert!(!CvImport::Finished.blocks_popover());
        let store = Store::open_in_memory().unwrap();
        let signals = Signals::default();
        finish_cv_import(&store, &signals, None);
        assert!(signals.cv_import.get() == CvImport::Finished);
        assert!(store.profile().unwrap().is_none());
        assert!(signals.import_error.borrow().is_none());
        finish_cv_import(&store, &signals, Some(Err("unreadable CV".into())));
        assert!(signals.cv_import.get() == CvImport::Finished);
        assert_eq!(
            signals.import_error.take().as_deref(),
            Some("unreadable CV")
        );
        let cv = ningyo_core::cv::parse_cv_text("Sari\nEngineer\nSkills\nRust");
        finish_cv_import(&store, &signals, Some(Ok((cv.clone(), "cv.md".into()))));
        assert!(signals.cv_import.get() == CvImport::Finished);
        assert_eq!(store.profile().unwrap().unwrap().cv, cv);
        assert!(signals.refresh.get());
        finish_cv_import(&store, &signals, None);
        assert_eq!(store.profile().unwrap().unwrap().source_name, "cv.md");
    }

    #[test]
    fn nested_update_result_is_flattened() {
        assert_eq!(flatten_update::<_, &str, &str>(Ok(Ok(7))), Ok(7));
        assert_eq!(
            flatten_update::<(), &str, &str>(Ok(Err("window gone"))),
            Err("window gone".to_string())
        );
        assert_eq!(
            flatten_update::<(), &str, &str>(Err("app gone")),
            Err("app gone".to_string())
        );
    }
}
