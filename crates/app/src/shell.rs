//! The shell: every 30 ms it drains tray/menu/hotkey events into `Input`s, feeds the pure
//! `Controller`, then applies the `Effect`s — window, tray art, menu, notifications.
//! It holds no policy; it only pumps.

use crate::island::geometry;
use crate::island::title::TrayVisual;
use crate::island::{
    Anchor, Bus, Controller, Effect, Input, IslandView, MenuSpec, Mode, Notice, TrayButton,
};
use crate::{hotkey, notify, tray};
use career_core::{Settings, Store};
use career_protocol::{ApplicationStatus, BoardColumn, IslandSnapshot, StageEvent};
use gpui::{
    AppContext, AsyncApp, Bounds, Point, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    WindowBackgroundAppearance,
};
use muda::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

/// The pump cadence: pointer polling, input draining and the controller's tick share it.
pub const TICK: Duration = Duration::from_millis(30);
/// Breathing room around the card inside the transparent window.
const WINDOW_MARGIN: f32 = 8.;

/// Global pointer position in points, top-left origin.
fn pointer() -> Option<(f32, f32)> {
    use core_graphics::event::CGEvent;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    let src = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
    let p = CGEvent::new(src).ok()?.location();
    Some((p.x as f32, p.y as f32))
}

/// The main display's width in points, for the hotkey fallback anchor.
fn screen_width() -> Option<f32> {
    use core_graphics::display::CGDisplay;
    Some(CGDisplay::main().bounds().size.width as f32)
}

/// macOS shadows the whole transparent island window (a large empty rectangle around the
/// card); the card paints its own shadow, so the window's is turned off.
fn drop_window_shadow(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::AppKit(h) = handle.as_raw() {
        // SAFETY: gpui's AppKit handle points at the window's live content NSView.
        let view: &objc2_app_kit::NSView = unsafe { h.ns_view.cast().as_ref() };
        if let Some(ns_window) = view.window() {
            ns_window.setHasShadow(false);
        }
    }
}

pub struct Shell {
    store: Rc<Store>,
    tray: tray_icon::TrayIcon,
    controller: Controller,
    tx: Sender<Input>,
    rx: Receiver<Input>,
    bus: Rc<Bus>,
    view: Option<WindowHandle<IslandView>>,
    polling: bool,
    /// The pointer was over the tray icon on the last beat (hover edge detection).
    over_icon: bool,
    frame: u32,
    visual: TrayVisual,
    hotkey: Option<hotkey::Hotkey>,
    /// Where the island window was placed; needed for the panel zone.
    window_origin: Option<(f32, f32)>,
    /// Notifications already sent (idempotency by id).
    notified: Vec<String>,
    /// Last time the animated tray frame advanced (100 ms cadence).
    last_frame: Instant,
    menu: MenuSpec,
    /// The last snapshot fed through; demo actions mutate it locally.
    pub(crate) snapshot: Option<IslandSnapshot>,
    /// Debug flag: the start-up hooks (CAREER_ISLAND_AUTO_OPEN, …) already ran.
    dev_opened: bool,
    /// How to reach the server (shared with the background sync).
    sync_settings: Option<std::sync::Arc<std::sync::RwLock<Settings>>>,
    home: Option<std::path::PathBuf>,
}

impl Shell {
    pub fn new(
        store: Rc<Store>,
        tray: tray_icon::TrayIcon,
        controller: Controller,
        hotkey_enabled: bool,
    ) -> Shell {
        let (tx, rx) = channel();
        Shell {
            store,
            tray,
            controller,
            bus: Rc::new(Bus::new(tx.clone())),
            tx,
            rx,
            view: None,
            polling: false,
            over_icon: false,
            frame: 0,
            visual: TrayVisual::Idle,
            hotkey: if hotkey_enabled { hotkey::Hotkey::register() } else { None },
            window_origin: None,
            notified: Vec::new(),
            menu: MenuSpec {
                status_line: String::new(),
                approvals: Vec::new(),
                paused: false,
                demo: false,
            },
            snapshot: None,
            last_frame: Instant::now(),
            dev_opened: false,
            sync_settings: None,
            home: None,
        }
    }

    /// Where API effects resolve their session; called once from main.
    pub fn attach_session_source(
        &mut self,
        sync_settings: std::sync::Arc<std::sync::RwLock<Settings>>,
        home: Option<std::path::PathBuf>,
    ) {
        self.sync_settings = Some(sync_settings);
        self.home = home;
    }

    /// Run `call(api)` on a background thread; the answer posts `ApiDone`.
    fn call_api(&self, call: impl FnOnce(&crate::api::Api) -> Result<(), String> + Send + 'static) {
        self.call_api_then(call, |ok| Input::ApiDone { ok });
    }

    /// Run `call(api)` on a background thread and post `done(succeeded)`. Without a session
    /// source the call fails at once.
    fn call_api_then(
        &self,
        call: impl FnOnce(&crate::api::Api) -> Result<(), String> + Send + 'static,
        done: impl FnOnce(bool) -> Input + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let source = self.api_source();
        if source.settings.is_none() {
            let _ = tx.send(done(false));
            return;
        }
        std::thread::spawn(move || {
            let ok = source.api().map(|api| call(&api).is_ok()).unwrap_or(false);
            let _ = tx.send(done(ok));
        });
    }

    fn api_source(&self) -> crate::api::ApiSource {
        crate::api::ApiSource { settings: self.sync_settings.clone(), home: self.home.clone() }
    }

    pub(crate) fn send(&self, input: Input) {
        let _ = self.tx.send(input);
    }

    /// Cloneable channel into the input pump (background threads post here).
    pub fn input_sender(&self) -> Sender<Input> {
        self.tx.clone()
    }

    /// One pump beat: drain inputs, step the controller, apply effects.
    pub fn tick(&mut self, cx: &AsyncApp) {
        let now = Instant::now();
        if !self.dev_opened {
            self.dev_opened = true;
            // Debug-only: `CAREER_ISLAND_AUTO_OPEN` opens the panel pinned under the
            // fallback anchor, for when the real icon hides behind the notch.
            if std::env::var_os("CAREER_ISLAND_AUTO_OPEN").is_some() {
                self.send(Input::MenuItem("open_island".into()));
                self.send(Input::PinToggled);
            }
            // Debug-only: `CAREER_ISLAND_OPEN_TRACKER` opens the tracker window at start-up,
            // as a tray left-click would; `CAREER_ISLAND_OPEN_MEMORY` opens it on Career
            // Memory, as the tray menu's item would; `CAREER_ISLAND_OPEN_AGENT` on Agent
            // Settings, as ⌘, would.
            if std::env::var_os("CAREER_ISLAND_OPEN_MEMORY").is_some() {
                self.open_tracker(crate::tracker::Page::CareerMemory, cx);
            } else if std::env::var_os("CAREER_ISLAND_OPEN_AGENT").is_some() {
                self.open_tracker(crate::tracker::Page::AgentSettings, cx);
            } else if std::env::var_os("CAREER_ISLAND_OPEN_TRACKER").is_some() {
                self.open_tracker(crate::tracker::Page::Tracker, cx);
            }
            // Debug-only: `CAREER_ISLAND_OPEN_QUICK_LOG` opens the Quick Log form at start-up,
            // as "+ Log ⌘N" would.
            if std::env::var_os("CAREER_ISLAND_OPEN_QUICK_LOG").is_some() {
                self.send(Input::OpenQuickLog);
            }
        }

        self.drain_tray();
        self.drain_menu();
        if self.hotkey.as_ref().is_some_and(|h| h.pressed()) {
            self.send(Input::Hotkey);
        }
        self.watch_icon();
        if self.polling {
            if let Some(at) = pointer() {
                self.send(Input::PointerSample { at });
            }
        }
        self.send(Input::Tick);

        // Tray art animates at ~10 fps while the controller drives the visual.
        if self.last_frame.elapsed() >= Duration::from_millis(100) {
            self.last_frame = Instant::now();
            self.frame = self.frame.wrapping_add(1);
            tray::set_state(&self.tray, self.visual, self.frame);
        }

        let mut effects = Vec::new();
        let mut pushed: Option<IslandSnapshot> = None;
        while let Ok(input) = self.rx.try_recv() {
            if let Input::Snapshot(snap) = &input {
                self.snapshot = Some((**snap).clone());
                pushed = Some((**snap).clone());
            }
            effects.extend(self.controller.step(input, now));
        }
        // Feed the live views the latest snapshot (background sync posts here).
        if let Some(snap) = pushed {
            let _ = cx.update(|cx| crate::tracker::push_snapshot(cx, &snap));
            self.set_view(cx, |v, _w, cx| v.set_snapshot(snap, cx));
        }
        for e in effects {
            self.apply(e, cx);
        }
    }

    /// Hover detection: tray-icon 0.26.1's `Enter` event does not arrive for this icon (seen
    /// on macOS with the pointer resting on it), so compare the pointer with the status item's
    /// rect each beat and report the outside→inside edge.
    fn watch_icon(&mut self) {
        let icon = self
            .tray
            .rect()
            .map(|r| tray::icon_zone(&r, tray::display_scale()));
        let over = match (icon, pointer()) {
            (Some(zone), Some(at)) => zone.contains(at),
            _ => false,
        };
        if let (true, false, Some(icon)) = (over, self.over_icon, icon) {
            self.send(Input::TrayEnter { icon });
        }
        self.over_icon = over;
    }

    fn drain_tray(&mut self) {
        let scale = tray::display_scale();
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            use tray_icon::TrayIconEvent as T;
            match event {
                T::Enter { .. } | T::Move { .. } | T::Leave { .. } => {}
                T::Click {
                    rect,
                    button,
                    button_state,
                    ..
                } => {
                    if button_state == MouseButtonState::Down {
                        let icon = tray::icon_zone(&rect, scale);
                        match button {
                            MouseButton::Left => {
                                self.send(Input::TrayClick {
                                    icon,
                                    button: TrayButton::Left,
                                });
                            }
                            MouseButton::Right => {
                                self.send(Input::TrayClick {
                                    icon,
                                    button: TrayButton::Right,
                                });
                            }
                            MouseButton::Middle => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn drain_menu(&self) {
        while let Ok(event) = muda::MenuEvent::receiver().try_recv() {
            self.send(Input::MenuItem(event.id().0.clone()));
        }
    }

    fn apply(&mut self, effect: Effect, cx: &AsyncApp) {
        match effect {
            Effect::Open { mode, anchor } => self.open_island(mode, anchor, cx),
            Effect::Resize(mode) => {
                self.set_view(cx, |v, _w, cx| v.set_mode(mode, cx));
                self.update_panel_zone();
            }
            Effect::Close => self.close_island(cx),
            Effect::SetTitle(t) => tray::set_title(&self.tray, t.as_deref()),
            Effect::SetTrayVisual(v) => {
                self.visual = v;
                tray::set_state(&self.tray, v, self.frame);
            }
            Effect::SetTrayLabel(l) => tray::set_label(&self.tray, &l),
            Effect::StartPointerPoll => self.polling = true,
            Effect::StopPointerPoll => self.polling = false,
            Effect::Notify(n) => self.send_notice(n),
            Effect::RebuildMenu(spec) => self.rebuild_menu(spec),
            // The controller always emits `Close` before this effect, so the island is already
            // gone and won't cover the tracker.
            Effect::OpenTracker => self.open_tracker(crate::tracker::Page::Tracker, cx),
            Effect::OpenCareerMemory => self.open_tracker(crate::tracker::Page::CareerMemory, cx),
            Effect::FocusPanel => self.focus_island(cx),
            Effect::SetAgentPaused(paused) => {
                if let Err(e) = self.store.set_setting("agent_paused", &paused.to_string()) {
                    eprintln!("shell: cannot persist agent_paused: {e}");
                }
                self.call_api(move |api| api.set_agent_paused(paused));
            }
            Effect::RunDiscovery => {
                self.call_api(|api| api.run_discovery());
            }
            Effect::SettingsChanged => {
                let mut s = Settings::load(&self.store).unwrap_or_default();
                s.island_pinned = self.controller.pinned();
                s.agent_paused = self.controller.agent_paused();
                if let Err(e) = s.save(&self.store) {
                    eprintln!("shell: cannot save settings: {e}");
                }
                self.hotkey = hotkey::sync(s.hotkey_enabled, self.hotkey.take());
            }
            Effect::DemoResolveApproval { id, approved } => {
                self.demo_resolve(&id, approved, cx);
            }
            Effect::MoveStage { id, status } => {
                self.call_api(move |api| api.set_status(id, status, None));
            }
            Effect::DemoMoveStage { id, status } => self.demo_move(id, status, cx),
            Effect::LogApplication(req) => {
                self.call_api_then(
                    move |api| {
                        api.log_application(&req)
                            .map(|_| ())
                            .inspect_err(|e| eprintln!("shell: quick log not saved: {e}"))
                    },
                    |ok| Input::LogSaved { ok },
                );
            }
            Effect::DemoLogApplication(req) => self.demo_log(&req, cx),
            Effect::QuickLog(outcome) => {
                self.set_view(cx, |v, _w, cx| v.set_log_outcome(outcome, cx));
            }
            Effect::Quit => {
                let _ = cx.update(|cx| cx.quit());
            }
        }
    }

    /// Push a fresh snapshot into controller + view.
    pub fn set_snapshot(&mut self, snap: IslandSnapshot, cx: &AsyncApp) {
        self.snapshot = Some(snap.clone());
        self.send(Input::Snapshot(Box::new(snap.clone())));
        if let Some(handle) = self.view {
            let _ = cx.update(|cx| {
                handle.update(cx, |v, _window, cx| v.set_snapshot(snap, cx))
            });
        }
    }

    /// Demo only: an approval resolved locally disappears from the snapshot.
    fn demo_resolve(&mut self, id: &str, approved: bool, cx: &AsyncApp) {
        let Some(mut snap) = self.snapshot.clone() else {
            return;
        };
        let before = snap.approvals.len();
        snap.approvals.retain(|a| a.id.to_string() != id);
        if snap.approvals.len() != before {
            snap.today.approvals_pending = snap.approvals.len() as u32;
            self.set_snapshot(snap, cx);
        }
        eprintln!("shell: demo approval {id} resolved (approved: {approved})");
    }

    /// Demo only: the application takes the new status and gains a timeline step.
    fn demo_move(&mut self, id: uuid::Uuid, status: ApplicationStatus, cx: &AsyncApp) {
        let Some(mut snap) = self.snapshot.clone() else {
            return;
        };
        let Some(app) = snap.applications.iter_mut().find(|a| a.id == id) else {
            return;
        };
        let now = chrono::Utc::now();
        app.status = status;
        app.column = BoardColumn::of(status);
        app.updated_at = now;
        // The finer label and next step described the old stage.
        app.stage_label = None;
        app.next_step = None;
        // Without recorded history the tracker derives the pipeline from the status alone.
        if !app.timeline.is_empty() {
            app.timeline.push(StageEvent { status, label: None, at: now });
        }
        self.set_snapshot(snap, cx);
    }

    /// Demo only: the logged application joins the snapshot as the server would add it.
    fn demo_log(&mut self, req: &career_protocol::LogApplicationRequest, cx: &AsyncApp) {
        let Some(mut snap) = self.snapshot.clone() else {
            return;
        };
        let today = chrono::Local::now().date_naive();
        crate::island::quick_log::apply_logged(&mut snap, req, uuid::Uuid::new_v4(), chrono::Utc::now(), today);
        self.set_snapshot(snap, cx);
    }

    fn set_view(
        &mut self,
        cx: &AsyncApp,
        f: impl FnOnce(&mut IslandView, &mut gpui::Window, &mut gpui::Context<IslandView>),
    ) {
        if let Some(handle) = self.view {
            let _ = cx.update(|cx| {
                handle.update(cx, |v, window, cx| f(v, window, cx))
            });
        }
    }

    fn open_island(&mut self, mode: Mode, anchor: Anchor, cx: &AsyncApp) {
        if self.view.is_some() {
            self.set_view(cx, |v, _w, cx| v.set_mode(mode, cx));
            return;
        }
        let origin = self.panel_origin(&anchor);
        let size = crate::island::window_size();
        let bus = self.bus.clone();
        let goals = self.controller.goals();
        let opened = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point {
                            x: gpui::px(origin.0),
                            y: gpui::px(origin.1),
                        },
                        size,
                    })),
                    kind: WindowKind::PopUp,
                    window_background: WindowBackgroundAppearance::Transparent,
                    focus: false,
                    show: true,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    drop_window_shadow(window);
                    cx.new(|cx| IslandView::new(bus, goals, cx))
                },
            )
        });
        match opened {
            Ok(Ok(handle)) => {
                eprintln!("shell: island window opened at {origin:?}");
                self.view = Some(handle);
                self.window_origin = Some(origin);
                self.set_view(cx, |v, _w, cx| v.open_mode(mode, cx));
                // Feed the view the snapshot we already hold.
                if let Some(snap) = self.snapshot.clone() {
                    let _ = cx.update(|cx| {
                        handle.update(cx, |v, _w, cx| v.set_snapshot(snap, cx))
                    });
                }
                self.update_panel_zone();
            }
            Ok(Err(e)) => eprintln!("shell: cannot open island window: {e}"),
            Err(e) => eprintln!("shell: app is gone: {e}"),
        }
    }

    fn panel_origin(&self, anchor: &Anchor) -> (f32, f32) {
        let screens = geometry::appkit::screens();
        // When the real icon's position is unknown (never hovered, hidden behind the notch),
        // the hotkey fallback anchors to the menu bar's right end.
        let icon = anchor
            .icon
            .or_else(|| Some(hotkey::fallback_icon(screen_width())));
        geometry::origin(&screens, icon.as_ref(), anchor.placement, geometry::WINDOW)
            .unwrap_or_else(|| {
                (
                    screen_width().unwrap_or(1440.0) / 2.0 - geometry::WINDOW.0 / 2.0,
                    80.0,
                )
            })
    }

    /// The card zone on screen: the window's top-left origin, the card margin, and the card's
    /// offset inside the window for the current mode.
    fn update_panel_zone(&mut self) {
        let Some(origin) = self.window_origin else {
            return;
        };
        let mode = self.controller.mode().unwrap_or(Mode::Log);
        let (x, y, w, h) = Controller::card_rect(mode);
        self.controller.set_panel_zone(Some(geometry::zone(
            (origin.0 + WINDOW_MARGIN + x, origin.1 + WINDOW_MARGIN + y),
            (w, h),
        )));
    }

    fn close_island(&mut self, cx: &AsyncApp) {
        if let Some(handle) = self.view.take() {
            let _ = cx.update(|cx| {
                handle.update(cx, |_, window, _| window.remove_window())
            });
        }
        self.window_origin = None;
    }

    fn focus_island(&mut self, cx: &AsyncApp) {
        if let Some(handle) = self.view {
            let _ = cx.update(|cx| {
                handle.update(cx, |v, window, _cx| {
                    window.activate_window();
                    v.grab_focus(window);
                })
            });
            let _ = cx.update(|cx| cx.activate(true));
        }
    }

    fn send_notice(&mut self, notice: Notice) {
        if self.notified.contains(&notice.id) {
            return;
        }
        self.notified.push(notice.id.clone());
        notify::notify(&notice);
    }

    fn rebuild_menu(&mut self, spec: MenuSpec) {
        if spec == self.menu {
            return;
        }
        self.menu = spec.clone();
        let menu = Menu::new();
        let status = MenuItem::with_id("status", &spec.status_line, false, None);
        let _ = menu.append(&status);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let island = MenuItem::with_id("open_island", "Open Island", true, None);
        let _ = menu.append(&island);
        let memory = MenuItem::with_id("career_memory", "Career Memory", true, None);
        let _ = menu.append(&memory);
        if !spec.approvals.is_empty() {
            let _ = menu.append(&PredefinedMenuItem::separator());
            for (id, label) in spec.approvals.iter().take(5) {
                let item = MenuItem::with_id(
                    format!("approval:{id}"),
                    format!("Needs you: {label}"),
                    true,
                    None,
                );
                let _ = menu.append(&item);
            }
        }
        let _ = menu.append(&PredefinedMenuItem::separator());
        let pause =
            CheckMenuItem::with_id("pause", "Pause agent", true, spec.paused, None);
        let _ = menu.append(&pause);
        let discover = MenuItem::with_id("run_discovery", "Run discovery now", true, None);
        let _ = menu.append(&discover);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let quit = MenuItem::with_id("quit", "Quit Career Island", true, None);
        let _ = menu.append(&quit);
        tray::set_menu(&self.tray, menu);
    }

    /// Open/focus the WorkCat window on `page`, showing the latest snapshot.
    fn open_tracker(&mut self, page: crate::tracker::Page, cx: &AsyncApp) {
        let empty;
        let snap = match &self.snapshot {
            Some(s) => s,
            None => {
                empty = crate::demo::empty();
                &empty
            }
        };
        let (goals, inputs, source) = (self.controller.goals(), self.tx.clone(), self.api_source());
        match cx.update(|cx| crate::tracker::open_or_focus(cx, snap, goals, inputs, source, page)) {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => eprintln!("tracker: cannot open window: {e}"),
            Err(e) => eprintln!("tracker: app is gone: {e}"),
        }
    }

    /// `careerisland://` links (notifications) open the tracker window.
    pub fn deep_link(&mut self, url: &str) {
        let Some(rest) = url.strip_prefix("careerisland://") else {
            return;
        };
        let rest = rest.trim_end_matches('/');
        if rest.starts_with("approval/") || rest.starts_with("app/") || rest == "agent" {
            self.send(Input::OpenTracker);
        }
    }
}

