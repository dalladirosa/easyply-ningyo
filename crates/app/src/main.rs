/// Debug builds print dev-script breadcrumbs; release builds stay quiet. Never log personal data.
macro_rules! dev_log {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            println!($($arg)*);
        }
    };
}

mod assets;
mod db_path;
mod hotkey;
mod hover;
mod instance;
mod pip;
mod popover;
mod seed;
mod shell_settings;
mod text_field;
mod tray;
mod tray_icon_art;

use db_path::{db_path, seed_allowed, DbSource};
use gpui::{App, Application, AsyncApp, WindowHandle};
use hotkey::{peek_over, Peek};
use hover::{needs_pointer, HoverAction, HoverTracker, Zone};
use ningyo_core::{icon_state, open_or_reset, IconState, Store};
use popover::snapshot::{now_secs, Snapshot};
use popover::{PopoverView, Signals};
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
        if let Err(e) = seed::seed_if_empty(&store, now) {
            eprintln!("seed failed: {e}");
        }
        if cfg!(debug_assertions) {
            if let Err(e) = seed::seed_profile_if_empty(&store) {
                eprintln!("profile seed failed: {e}");
            }
            if let Err(e) = seed::seed_tailoring_if_empty(&store, now) {
                eprintln!("tailoring seed failed: {e}");
            }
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
    /// The icon rectangle the open popover was placed under (the real icon or the hotkey fallback).
    opened_icon: Option<Zone>,
    /// Set while a hotkey-opened popover has not yet been entered by the pointer.
    peek: Option<Peek>,
    pending_pip: Option<pip::PipPage>, // waits for the popover to close
}

impl Shell {
    /// Reloads the store, repaints the tray, and refreshes an open popover.
    fn refresh(&mut self, cx: &AsyncApp) -> Snapshot {
        let snap = Snapshot::load(&self.store);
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
                self.opened_icon = None;
                self.peek = None;
                self.tracker.reset();
                self.signals.editing.set(None);
            }
        }
        snap
    }

    fn open(&mut self, cx: &AsyncApp, icon: &Zone) {
        let snap = self.refresh(cx);
        let (store, signals) = (self.store.clone(), self.signals.clone());
        match cx.update(|cx| popover::open(cx, icon, store, snap, signals)) {
            Ok(Ok(handle)) => {
                self.window = Some(handle);
                self.opened_icon = Some(*icon);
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
        self.opened_icon = None;
        self.peek = None;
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

    /// A hotkey-opened popover ignores the pointer until the pointer has been inside it or the peek
    /// runs out; then the normal hover rules take over. True while still peeking.
    fn peeking(&mut self, now: Instant) -> bool {
        let (Some(peek), Some(at)) = (self.peek, self.opened_icon) else {
            return false;
        };
        let zone = at.union(&popover::zone_for(&at, screen_width()));
        let inside = pointer().is_some_and(|p| zone.contains(p));
        let peek = Peek {
            entered: peek.entered || inside,
            ..peek
        };
        if peek_over(peek, now) {
            self.peek = None;
            self.tracker.set_open();
            false
        } else {
            self.peek = Some(peek);
            true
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
                signals: Rc::new(Signals::default()),
                opened_icon: None,
                peek: None,
                pending_pip: None,
            };
            let mut hotkey = shell_settings::sync_hotkey(&shell.store, None);
            cx.spawn(async move |cx| {
                let _lock = lock; // held for the process lifetime: this loop never returns
                let auto = auto_open();
                shell.signals.open_pip.set(pip::dev_page());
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
                    if shell.signals.refresh.take() {
                        shell.refresh(cx);
                    }
                    // Deferred a tick: a new key window synchronously resigns the PopUp, whose
                    // window_did_change_key_status re-locks the MacWindowState already locked here.
                    let (close, open_now, pending) = shell_settings::pip_step(
                        shell.window.is_some(),
                        shell.pending_pip,
                        shell.signals.open_pip.take(),
                    );
                    shell.pending_pip = pending;
                    if close {
                        shell.close(cx);
                    }
                    if let Some(page) = open_now {
                        shell_settings::open_pip(cx, page, &shell.store, &shell.signals);
                    }
                    if shell.signals.hotkey_changed.take() {
                        hotkey = shell_settings::sync_hotkey(&shell.store, hotkey.take());
                    }
                    if !auto && hotkey.as_ref().is_some_and(|h| h.pressed()) {
                        if shell.window.is_some() {
                            shell.close(cx);
                        } else {
                            let at = icon.unwrap_or_else(|| hotkey::fallback_icon(screen_width()));
                            shell.open(cx, &at);
                            shell.peek = shell.window.map(|_| Peek {
                                opened: now,
                                entered: false,
                            });
                        }
                    }
                    // While the answer field has focus the tracker is not consulted at all, so it cannot
                    // close the popover or fall out of step with it.
                    shell.expire_editing(cx, now);
                    let tracking =
                        !auto && shell.signals.editing.get().is_none() && !shell.peeking(now);
                    // The open popover is judged against the icon it was placed under.
                    let target = shell
                        .opened_icon
                        .filter(|_| shell.window.is_some())
                        .or(icon);
                    // Only an Enter event may open it; once open, polling decides when to close.
                    let poll = tracking && needs_pointer(shell.window.is_some(), entered);
                    let pointer_at = target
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
