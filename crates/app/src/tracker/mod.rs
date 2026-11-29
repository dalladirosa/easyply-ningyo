//! The WorkCat window: the tracker (sidebar sections, a table or board, and an inspector
//! listing every application), opened from the hover card's "Tracker ↗" link or a left click
//! on the tray icon; the Career Memory page, opened from the tray menu or the sidebar; and the
//! Job Hunter page (the agent's queue of matches, Fit Brief and Review & Apply). It renders the island's `IslandSnapshot`; the shell pushes each new snapshot
//! while it is open.

mod agent;
mod agent_modal;
mod agent_view;
mod cv;
mod hunter;
mod hunter_demo;
mod hunter_detail;
mod hunter_rules;
mod hunter_view;
mod hunter_watch;
mod hunter_watch_view;
mod memory;
mod memory_view;
mod model;
mod theme;
mod view;

use crate::api::ApiSource;
use crate::island::{Goals, Input};
use agent::AgentCfg;
use hunter::Hunter;
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use career_protocol::{ApplicationStatus, IslandSnapshot};
use gpui::{
    point, prelude::*, px, size, App, Bounds, Context, FocusHandle, Global, KeyDownEvent,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use memory::{CareerMemory, MemorySync, STORY_MAX_CHARS};
use model::{Nav, TrackerModel};
use std::sync::mpsc::Sender;
use uuid::Uuid;

const SEARCH_MAX_CHARS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Table,
    Board,
}

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Tracker,
    CareerMemory,
    JobHunter,
    AgentSettings,
}

struct OpenTracker(WindowHandle<TrackerWindow>);
impl Global for OpenTracker {}

pub struct TrackerWindow {
    page: Page,
    /// Bumped on each page switch so the new page's crossfade replays.
    page_switches: usize,
    model: TrackerModel,
    memory: CareerMemory,
    story: TextEdit,
    story_focus: FocusHandle,
    /// Career Memory's story saves, CV import and last result.
    memory_sync: MemorySync,
    /// The preference note being edited: (its id, its text).
    note_edit: Option<(String, TextEdit)>,
    note_focus: FocusHandle,
    nav: Nav,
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
    /// The Job Hunter page's queue, selection and fields.
    hunter: Hunter,
    /// The Agent Settings page's tab, data and modal.
    agent: AgentCfg,
    /// Session for the Job Hunter and Agent Settings pages' own server calls.
    source: ApiSource,
    /// The Tailor CV page's selected application and its CV.
    cv: cv::CvPane,
}

/// Opens the window on `page`, or refreshes the open one, switches it to `page` and focuses
/// it. Must run on the main thread. Closing the window does not quit the app.
pub fn open_or_focus(
    cx: &mut App,
    snapshot: &IslandSnapshot,
    goals: Goals,
    inputs: Sender<Input>,
    source: ApiSource,
    page: Page,
) -> Result<WindowHandle<TrackerWindow>, String> {
    if let Some(OpenTracker(handle)) = cx.try_global::<OpenTracker>() {
        let handle = *handle;
        let shown = handle.update(cx, |t, window, cx| {
            t.goals = goals;
            t.set_snapshot(snapshot, cx);
            t.set_page(page, window, cx);
        });
        // Err: the window was closed since; open a new one below.
        if shown.is_ok() {
            crate::window_focus::bring_to_front(handle, cx);
            return Ok(handle);
        }
    }
    let model = TrackerModel::build(snapshot, goals, chrono::Local::now());
    let memory = CareerMemory::new(snapshot.demo);
    let demo = snapshot.demo;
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
                let view = cx.new(|cx| {
                    let hunter = Hunter::new(demo, cx);
                    let agent = AgentCfg::new(demo, cx);
                    TrackerWindow::new(model, memory, page, goals, inputs, (hunter, agent, source), cx)
                });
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
        memory: CareerMemory,
        page: Page,
        goals: Goals,
        inputs: Sender<Input>,
        (hunter, agent, source): (Hunter, AgentCfg, ApiSource),
        cx: &mut Context<Self>,
    ) -> Self {
        let story = TextEdit::new(true, STORY_MAX_CHARS).with_text(&memory.story);
        let mut t = TrackerWindow {
            page,
            page_switches: 0,
            model,
            memory,
            story,
            story_focus: cx.focus_handle(),
            memory_sync: MemorySync::default(),
            note_edit: None,
            note_focus: cx.focus_handle(),
            nav: Nav::All,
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
            hunter,
            agent,
            source,
            cv: cv::CvPane::default(),
        };
        t.selected = t.visible_ids().first().copied();
        t.hunt_shown(cx);
        t.memory_shown(cx);
        if page == Page::AgentSettings {
            t.cfg_refresh(cx);
        }
        t
    }

    /// Shows `page`; leaving a page drops the focus of its fields.
    fn set_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page != self.page {
            self.page = page;
            self.page_switches += 1;
            self.move_menu = false;
            self.hunter.add = None;
            self.hunter.rules = None;
            self.hunter.skip = None;
            self.note_edit = None;
            self.hunter.watch_modal = None;
            self.agent.modal = None;
            self.agent.picker = None;
            window.focus(&self.root_focus);
            self.hunt_shown(cx);
            self.memory_shown(cx);
            self.cv_shown(false, cx);
            if page == Page::AgentSettings {
                self.cfg_refresh(cx);
            }
        }
        cx.notify();
    }

    /// The sidebar's Tracker and Tailor CV entries.
    fn show_tracker(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        self.set_page(Page::Tracker, window, cx);
        self.set_nav(nav, cx);
    }

    /// "Click anywhere to write": focuses the story, the caret at its end on first focus.
    fn focus_story(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.story_focus.is_focused(window) {
            self.story = self.story.with_text(&self.story.text);
            window.focus(&self.story_focus);
        }
        cx.notify();
    }

    fn type_story(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let next = match apply_key(&self.story, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => self.story.paste(&text),
                None => return,
            },
            // Esc or ⌘↩ ends editing and saves now.
            KeyOutcome::Cancel | KeyOutcome::Submit => {
                cx.stop_propagation();
                window.focus(&self.root_focus);
                self.memory_flush(cx);
                cx.notify();
                return;
            }
            KeyOutcome::Ignore => return,
        };
        cx.stop_propagation();
        let edited = next.text != self.story.text;
        self.story = next;
        if edited {
            self.memory_story_edited(cx);
        }
        cx.notify();
    }

    fn set_snapshot(&mut self, snapshot: &IslandSnapshot, cx: &mut Context<Self>) {
        self.model = TrackerModel::build(snapshot, self.goals, chrono::Local::now());
        // The app starts on the demo snapshot until the server answers; a window opened
        // meanwhile must drop the fixtures once the real data arrives (or demo comes back).
        if snapshot.demo != self.memory.demo {
            self.memory = CareerMemory::new(snapshot.demo);
            self.story = TextEdit::new(true, STORY_MAX_CHARS).with_text(&self.memory.story);
            self.memory_sync = MemorySync::default();
            self.note_edit = None;
            self.hunter = Hunter::new(snapshot.demo, cx);
            self.agent = AgentCfg::new(snapshot.demo, cx);
            self.memory_shown(cx);
            if self.page == Page::AgentSettings {
                self.cfg_refresh(cx);
            }
        }
        // A selection whose application left the snapshot falls back to the first row.
        if self.selected.is_some_and(|id| self.model.row(id).is_none()) {
            self.selected = self.visible_ids().first().copied();
        }
        // Any server change may move the hunter's queue (drafted, answered, submitted).
        self.hunt_shown(cx);
        self.cv_shown(true, cx);
        cx.notify();
    }

    fn visible_ids(&self) -> Vec<Uuid> {
        self.model
            .visible(self.nav, &self.search.text)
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
        self.reselect();
        self.cv_shown(false, cx);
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
        self.cv_shown(false, cx);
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
        self.cv_shown(false, cx);
        cx.notify();
    }

    /// Window-wide keys: ⌘K focuses search (from any page), ↑/↓ move the selection, Esc
    /// closes the stage menu or clears the search.
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.key == "k" && k.modifiers.platform {
            self.set_page(Page::Tracker, window, cx);
            window.focus(&self.search_focus);
            return;
        }
        // ⌘, opens Agent Settings from any page, like a macOS app's Settings.
        if k.key == "," && k.modifiers.platform {
            self.cfg_show(agent::CfgTab::General, window, cx);
            return;
        }
        if self.page == Page::AgentSettings {
            match k.key.as_str() {
                "escape" if self.agent.modal.is_some() => self.cfg_close_modal(window, cx),
                "escape" if self.agent.picker.is_some() => {
                    self.agent.picker = None;
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        if self.page == Page::JobHunter {
            match k.key.as_str() {
                "j" | "down" => self.hunt_step(1, cx),
                "k" | "up" => self.hunt_step(-1, cx),
                "escape" if self.hunter.add.is_some() => self.hunt_close_add(window, cx),
                "escape" if self.hunter.rules.is_some() => self.hunt_close_rules(window, cx),
                "escape" if self.hunter.watch_modal.is_some() => self.hunt_close_watch(window, cx),
                _ => {}
            }
            return;
        }
        if self.page != Page::Tracker {
            return;
        }
        match k.key.as_str() {
            "up" => self.step_selection(-1, cx),
            "down" => self.step_selection(1, cx),
            "escape" if self.move_menu => self.set_move_menu(false, cx),
            "escape" if !self.search.text.is_empty() => {
                self.search = self.search.with_text("");
                self.reselect();
                self.cv_shown(false, cx);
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
        self.cv_shown(false, cx);
        cx.notify();
    }

    /// "Log" / "Log Application": the hover card's Quick Log form, like its "+ Log ⌘N".
    fn log_application(&self) {
        let _ = self.inputs.send(Input::OpenQuickLog);
    }

    /// "Open ↗": the posting in the browser; nothing to open without one.
    fn open_selected(&self, cx: &mut Context<Self>) {
        if let Some(url) = self.selected.and_then(|id| self.model.row(id)).and_then(|r| r.url.clone()) {
            cx.open_url(&url);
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
