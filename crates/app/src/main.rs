mod hover;
mod popover;
mod seed;
mod tray;
mod tray_icon_art;

use gpui::{App, Application, AsyncApp, WindowHandle};
use hover::{HoverAction, HoverTracker, Zone};
use ningyo_core::{icon_state, open_or_reset, IconState, Store};
use popover::snapshot::{now_secs, Snapshot};
use popover::PopoverView;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tray_icon::TrayIconEvent;

const POLL: Duration = Duration::from_millis(30);
const HOVER_GRACE: Duration = Duration::from_millis(400);
const REFRESH_EVERY: Duration = Duration::from_secs(5);
const FRAME_EVERY: Duration = Duration::from_millis(100);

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

/// Dev default; the real location is chosen later.
fn db_path() -> PathBuf {
    std::env::var_os("NINGYO_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("ningyo-dev.sqlite3"))
}

fn open_store() -> Rc<Store> {
    let now = now_secs();
    let store = open_or_reset(&db_path(), now).unwrap_or_else(|e| {
        eprintln!("cannot open {}: {e}", db_path().display());
        std::process::exit(1);
    });
    if let Err(e) = seed::seed_if_empty(&store, now) {
        eprintln!("seed failed: {e}");
    }
    Rc::new(store)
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
}

impl Shell {
    /// Reloads the store, repaints the tray, and refreshes an open popover.
    fn refresh(&mut self, cx: &AsyncApp) -> Snapshot {
        let snap = Snapshot::load(&self.store);
        self.state = self.override_state.unwrap_or_else(|| icon_state(&snap.apps, snap.running));
        tray::set_state(&self.tray, self.state, self.frame);
        if let Some(handle) = self.window {
            let fresh = snap.clone();
            if cx.update(|cx| handle.update(cx, |view, _, cx| view.set_snapshot(fresh, cx))).is_err() {
                self.window = None;
            }
        }
        snap
    }

    /// False when no window could be opened.
    fn open(&mut self, cx: &AsyncApp, icon: &Zone) -> bool {
        let snap = self.refresh(cx);
        let store = self.store.clone();
        match cx.update(|cx| popover::open(cx, icon, store, snap)) {
            Ok(Ok(handle)) => {
                self.window = Some(handle);
                println!("open");
                true
            }
            Ok(Err(e)) => {
                eprintln!("popover: cannot open window: {e}");
                false
            }
            Err(e) => {
                eprintln!("popover: app is gone: {e}");
                false
            }
        }
    }

    fn close(&mut self, cx: &AsyncApp) {
        if let Some(handle) = self.window.take() {
            if let Err(e) = cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window())) {
                eprintln!("popover: cannot close window: {e}");
            }
        }
        println!("closed");
    }

    fn animate(&mut self) {
        if matches!(self.state, IconState::Working | IconState::NeedsYou(_)) {
            self.frame = self.frame.wrapping_add(1);
            tray::set_state(&self.tray, self.state, self.frame);
        }
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let store = open_store();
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
        };
        cx.spawn(async move |cx| {
            let mut tracker = HoverTracker::new(HOVER_GRACE);
            let mut icon: Option<Zone> = None;
            let (mut last_refresh, mut last_frame) = (Instant::now(), Instant::now());
            loop {
                cx.background_executor().timer(POLL).await;
                let (seen, entered) = drain_tray_events();
                icon = seen.or(icon);
                let now = Instant::now();
                if let (Some(icon), Some(p)) = (&icon, pointer()) {
                    // Only an Enter event may open it; once open, polling decides when to close.
                    let zone = shell.window.map(|_| popover::zone_for(icon, screen_width()));
                    if shell.window.is_some() || entered {
                        match tracker.update(now, p, icon, zone.as_ref()) {
                            HoverAction::Open => {
                                // No window means nothing to close; let the next Enter try again.
                                if !shell.open(cx, icon) {
                                    tracker = HoverTracker::new(HOVER_GRACE);
                                }
                            }
                            HoverAction::Close => shell.close(cx),
                            HoverAction::None => {}
                        }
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
    let w = core_graphics::display::CGDisplay::main().bounds().size.width as f32;
    (w > 0.0).then_some(w)
}
