//! The WorkCat tracker: a full window listing every application (sidebar sections, a
//! table or board, and an inspector), opened from the hover card's "Tracker ↗" link or a
//! left click on the tray icon. It renders the island's `IslandSnapshot`; the shell pushes
//! each new snapshot while it is open.

mod model;
mod theme;
mod view;

use crate::island::{DashboardDest, Goals, Input};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use career_protocol::{ApplicationStatus, IslandSnapshot};
use gpui::{
    point, prelude::*, px, size, App, Bounds, Context, FocusHandle, Global, KeyDownEvent,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use model::{Filter, Nav, TrackerModel};
use std::sync::mpsc::Sender;
use uuid::Uuid;

const SEARCH_MAX_CHARS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Table,
    Board,
}

struct OpenTracker(WindowHandle<TrackerWindow>);
impl Global for OpenTracker {}

pub struct TrackerWindow {
    model: TrackerModel,
    nav: Nav,
    filter: Filter,
    layout: Layout,
    /// The inspected application; `None` after the inspector is closed.
    selected: Option<Uuid>,
    search: TextEdit,
    search_focus: FocusHandle,
    root_focus: FocusHandle,
    /// System Settings → Accessibility → Display → Reduce motion, read when the window opens.
    reduce_motion: bool,
    /// Bumped on each Table/Board switch so the body's crossfade replays.
    layout_switches: usize,
    /// The inspector's "Move Stage" menu is open.
    move_menu: bool,
    /// Daily/weekly targets the momentum card measures against (shared with the hover card).
    goals: Goals,
    /// Into the shell's pump: stage moves and dashboard opens go through the controller.
    inputs: Sender<Input>,
}

/// Opens the tracker on `snapshot`, or refreshes and focuses the open one.
/// Must run on the main thread. Closing the window does not quit the app.
pub fn open_or_focus(
    cx: &mut App,
    snapshot: &IslandSnapshot,
    goals: Goals,
    inputs: Sender<Input>,
) -> Result<WindowHandle<TrackerWindow>, String> {
    if let Some(OpenTracker(handle)) = cx.try_global::<OpenTracker>() {
        let handle = *handle;
        let shown = handle.update(cx, |t, _, cx| {
            t.goals = goals;
            t.set_snapshot(snapshot, cx);
        });
        // Err: the window was closed since; open a new one below.
        if shown.is_ok() {
            crate::window_focus::bring_to_front(handle, cx);
            return Ok(handle);
        }
    }
    let model = TrackerModel::build(snapshot, goals, chrono::Local::now());
    let opened = cx
        .open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("WorkCat".into()),
                    appears_transparent: true,
                    // Native traffic lights sit where the design draws them.
                    traffic_light_position: Some(point(px(14.), px(16.))),
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1056.), px(598.)),
                    cx,
                ))),
                window_min_size: Some(size(px(900.), px(480.))),
                kind: WindowKind::Normal,
                // Made key by `bring_to_front` once the app is active (see `window_focus`).
                focus: false,
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| TrackerWindow::new(model, goals, inputs, cx));
                let root = view.read(cx).root_focus.clone();
                window.focus(&root);
                view
            },
        )
        .map_err(|e| e.to_string())?;
    crate::window_focus::bring_to_front(opened, cx);
    cx.set_global(OpenTracker(opened));
    Ok(opened)
}

/// Feeds a new snapshot to the tracker when it is open.
pub fn push_snapshot(cx: &mut App, snapshot: &IslandSnapshot) {
    if let Some(OpenTracker(handle)) = cx.try_global::<OpenTracker>() {
        let handle = *handle;
        let _ = handle.update(cx, |t, _, cx| t.set_snapshot(snapshot, cx));
    }
}

impl TrackerWindow {
    fn new(
        model: TrackerModel,
        goals: Goals,
        inputs: Sender<Input>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut t = TrackerWindow {
            model,
            nav: Nav::All,
            filter: Filter::All,
            layout: Layout::Table,
            selected: None,
            search: TextEdit::new(false, SEARCH_MAX_CHARS),
            search_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            reduce_motion: objc2_app_kit::NSWorkspace::sharedWorkspace()
                .accessibilityDisplayShouldReduceMotion(),
            layout_switches: 0,
            move_menu: false,
            goals,
            inputs,
        };
        t.selected = t.visible_ids().first().copied();
        t
    }

    fn set_snapshot(&mut self, snapshot: &IslandSnapshot, cx: &mut Context<Self>) {
        self.model = TrackerModel::build(snapshot, self.goals, chrono::Local::now());
        // A selection whose application left the snapshot falls back to the first row.
        if self.selected.is_some_and(|id| self.model.row(id).is_none()) {
            self.selected = self.visible_ids().first().copied();
        }
        cx.notify();
    }

    fn visible_ids(&self) -> Vec<Uuid> {
        self.model
            .visible(self.nav, self.filter, &self.search.text)
            .map(|r| r.id)
            .collect()
    }

    /// Keeps the selection when it is still listed, else selects the first listed row.
    fn reselect(&mut self) {
        let ids = self.visible_ids();
        if !self.selected.is_some_and(|id| ids.contains(&id)) {
            self.selected = ids.first().copied();
        }
    }

    fn set_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        self.nav = nav;
        self.filter = Filter::All;
        self.reselect();
        cx.notify();
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.reselect();
        cx.notify();
    }

    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if layout == self.layout {
            return;
        }
        self.layout = layout;
        self.layout_switches += 1;
        cx.notify();
    }

    fn select(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id;
        self.move_menu = false;
        window.focus(&self.root_focus);
        cx.notify();
    }

    /// Moves the selection `delta` rows through the listed applications.
    fn step_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids = self.visible_ids();
        if ids.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|id| ids.iter().position(|i| *i == id))
            .map_or(0, |i| (i as isize + delta).clamp(0, ids.len() as isize - 1) as usize);
        self.selected = Some(ids[at]);
        self.move_menu = false;
        cx.notify();
    }

    /// Window-wide keys: ⌘K focuses search, ↑/↓ move the selection, Esc closes the stage
    /// menu or clears the search.
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        match k.key.as_str() {
            "k" if k.modifiers.platform => {
                window.focus(&self.search_focus);
                cx.notify();
            }
            "up" => self.step_selection(-1, cx),
            "down" => self.step_selection(1, cx),
            "escape" if self.move_menu => self.set_move_menu(false, cx),
            "escape" if !self.search.text.is_empty() => {
                self.search = self.search.with_text("");
                self.reselect();
                window.focus(&self.root_focus);
                cx.notify();
            }
            _ => {}
        }
    }

    fn type_search(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let next = match apply_key(&self.search, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => self.search.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => {
                window.focus(&self.root_focus);
                cx.notify();
                return;
            }
            // Esc and the rest bubble to `on_key`.
            KeyOutcome::Cancel | KeyOutcome::Ignore => return,
        };
        cx.stop_propagation();
        self.search = next;
        self.reselect();
        cx.notify();
    }

    /// "Log" / "Log Application": the dashboard's Applications page, like the hover card's
    /// "Log ⌘N".
    fn log_application(&self) {
        let _ = self.inputs.send(Input::OpenDashboard(DashboardDest::Page("applications")));
    }

    /// "Open ↗": the posting in the browser, else the dashboard's full record.
    fn open_selected(&self, cx: &mut Context<Self>) {
        match self.selected.and_then(|id| self.model.row(id)).and_then(|r| r.url.clone()) {
            Some(url) => cx.open_url(&url),
            None => self.log_application(),
        }
    }

    fn set_move_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.move_menu = open;
        cx.notify();
    }

    /// "Move Stage" picked `status`; the shell applies it (server, or locally in demo).
    fn move_selected(&mut self, status: ApplicationStatus, cx: &mut Context<Self>) {
        if let Some(id) = self.selected {
            let _ = self.inputs.send(Input::MoveStage { id, status });
        }
        self.set_move_menu(false, cx);
    }
}
