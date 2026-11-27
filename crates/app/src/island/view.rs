//! The island's root view: one transparent window whose inner card morphs between the
//! overview card and the Quick Log form. All decisions come from the `Controller`; this view
//! only renders the snapshot the shell hands it, owns the form's draft, and forwards clicks
//! as `Input`s.

use crate::island::compact::compact_body;
use crate::island::controller::{Goals, Input, LogOutcome, Mode};
use crate::island::quick_log::{Action, Field, Form, SaveState, Stage, WorkArrangement};
use crate::island::quick_log_view::quick_log_body;
use crate::island::{Bus, Controller};
use crate::island::theme;
use career_protocol::IslandSnapshot;
use gpui::{
    div, ease_out_quint, prelude::*, px, rgb, Animation, AnimationExt, Context, FocusHandle,
    IntoElement, KeyDownEvent, Render, Window,
};
use std::rc::Rc;
use std::time::Duration;

/// The card's corner radius; children that paint a fill on an edge must round to match,
/// since gpui's `overflow_hidden` clips to the rectangle, not the rounded outline.
pub(crate) const CARD_RADIUS: f32 = 14.;
/// Breathing room around the card inside the window.
const CARD_MARGIN: f32 = 8.;
const MORPH_MS: u64 = 200;

pub struct IslandView {
    bus: Rc<Bus>,
    snap: Option<IslandSnapshot>,
    mode: Mode,
    prev_mode: Mode,
    /// Bumped on every mode change; the with_animation id re-runs the morph.
    morphs: u64,
    goals: Goals,
    /// The Quick Log draft; kept across Esc so reopening resumes it, cleared once saved.
    log: Form,
    focus: FocusHandle,
}

impl IslandView {
    pub fn new(bus: Rc<Bus>, goals: Goals, cx: &mut Context<Self>) -> IslandView {
        IslandView {
            bus,
            snap: None,
            mode: Mode::Compact,
            prev_mode: Mode::Compact,
            morphs: 0,
            goals,
            log: Form::new(today()),
            focus: cx.focus_handle(),
        }
    }

    /// The shell feeds the latest snapshot through; repaint follows.
    pub fn set_snapshot(&mut self, snap: IslandSnapshot, cx: &mut Context<Self>) {
        self.snap = Some(snap);
        cx.notify();
    }

    /// Resize effect applied: animate the card from the previous mode.
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == self.mode {
            return;
        }
        self.prev_mode = self.mode;
        self.mode = mode;
        self.morphs += 1;
        cx.notify();
    }

    /// Mode without animation (fresh open).
    pub fn open_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.prev_mode = mode;
        self.mode = mode;
        cx.notify();
    }

    /// Hotkey/menu/Quick Log wants this window key so Escape and typing land here.
    pub fn grab_focus(&self, window: &mut Window) {
        self.focus.focus(window);
    }

    pub fn bus(&self) -> Rc<Bus> {
        self.bus.clone()
    }

    fn send(&self, input: Input) {
        self.bus.send(input);
    }

    pub(crate) fn focus_log_field(&mut self, field: Field, cx: &mut Context<Self>) {
        self.log.focus(field);
        cx.notify();
    }

    pub(crate) fn select_log_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.log.select_stage(stage);
        cx.notify();
    }

    pub(crate) fn select_log_currency(&mut self, currency: &str, cx: &mut Context<Self>) {
        if self.log.save != SaveState::Saving {
            self.log.select_currency(currency);
            cx.notify();
        }
    }

    pub(crate) fn select_log_work_arrangement(&mut self, arrangement: WorkArrangement, cx: &mut Context<Self>) {
        if self.log.save != SaveState::Saving {
            self.log.select_work_arrangement(arrangement);
            cx.notify();
        }
    }

    /// Save: a valid draft goes to the controller and waits; otherwise the caret moves to
    /// the first field that needs fixing.
    pub(crate) fn submit_log(&mut self, cx: &mut Context<Self>) {
        if self.log.save == SaveState::Saving {
            return;
        }
        match self.log.request(today()) {
            Ok(req) => {
                self.log.save = SaveState::Saving;
                self.send(Input::SaveLog(Box::new(req)));
            }
            Err(invalid) => {
                self.log.focus = invalid[0];
                self.log.invalid = invalid;
            }
        }
        cx.notify();
    }

    /// The shell reports how the last save ended.
    pub fn set_log_outcome(&mut self, outcome: LogOutcome, cx: &mut Context<Self>) {
        match outcome {
            LogOutcome::Saved => self.log = Form::new(today()),
            LogOutcome::Failed => self.log.save = SaveState::Failed,
        }
        cx.notify();
    }

    /// Every key while the form shows: Esc backs out, ↵ saves, the rest edits the draft.
    fn log_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        cx.stop_propagation();
        // The draft is frozen while the server decides; only Esc still works.
        if self.log.save == SaveState::Saving && k.key != "escape" {
            return;
        }
        let cmd = k.modifiers.platform || k.modifiers.control;
        match self.log.key(&k.key, k.key_char.as_deref(), cmd, k.modifiers.shift, today()) {
            Action::None => {}
            Action::Submit => return self.submit_log(cx),
            Action::Cancel => return self.send(Input::Escape),
            Action::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.log.paste(&text);
                }
            }
        }
        cx.notify();
    }

    fn card_geometry(&self) -> (f32, f32, f32, f32) {
        let (x, y, w, h) = Controller::card_rect(self.mode);
        (x + CARD_MARGIN, y + CARD_MARGIN, w, h)
    }

    fn card_geometry_for(mode: Mode) -> (f32, f32, f32, f32) {
        let (x, y, w, h) = Controller::card_rect(mode);
        (x + CARD_MARGIN, y + CARD_MARGIN, w, h)
    }
}

impl Render for IslandView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (x, y, w, h) = self.card_geometry();
        let (px_, py, pw, ph) = Self::card_geometry_for(self.prev_mode);
        let body: gpui::AnyElement = match self.mode {
            Mode::Compact => compact_body(self.snap.as_ref(), self.goals, &self.bus, cx),
            Mode::Log => quick_log_body(&self.log, self.snap.as_ref(), self.goals, cx),
        };
        let morphs = self.morphs;
        div()
            .id("island-root")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _window, cx| {
                if this.mode == Mode::Log {
                    this.log_key(e, cx);
                } else if e.keystroke.key == "escape" {
                    this.send(Input::Escape);
                    cx.stop_propagation();
                } else if e.keystroke.key == "n" && e.keystroke.modifiers.platform {
                    // ⌘N: the compact card's "+ Log" link.
                    this.send(Input::OpenQuickLog);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("island-card")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(CARD_RADIUS))
                    .bg(rgb(theme::BG))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .font_family(crate::island::ISLAND_FONT)
                    .text_color(rgb(theme::TEXT))
                    .shadow_lg()
                    .child(body)
                    .with_animation(
                        ("morph", morphs),
                        Animation::new(Duration::from_millis(MORPH_MS))
                            .with_easing(ease_out_quint()),
                        move |el, t| {
                            let lerp = |a: f32, b: f32| a + (b - a) * t;
                            el.left(px(lerp(px_, x)))
                                .top(px(lerp(py, y)))
                                .w(px(lerp(pw, w)))
                                .h(px(lerp(ph, h)))
                        },
                    ),
            )
    }
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}
