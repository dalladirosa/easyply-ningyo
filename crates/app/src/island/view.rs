//! The island's root view: one always-expanded-size transparent window whose inner card
//! morphs between Compact and Expanded. All decisions come from the `Controller`; this
//! view only renders the snapshot the shell hands it and forwards clicks as `Input`s.

use crate::island::compact::compact_body;
use crate::island::controller::{Input, Mode, Tab};
use crate::island::expanded::expanded_body;
use crate::island::{Bus, Controller};
use crate::island::theme;
use career_protocol::IslandSnapshot;
use gpui::{
    div, ease_out_quint, prelude::*, px, rgb, Animation, AnimationExt, Context, FocusHandle,
    IntoElement, KeyDownEvent, Render, SharedString, Window,
};
use std::rc::Rc;
use std::time::Duration;

const CARD_RADIUS: f32 = 16.;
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
    tab: Tab,
    pinned: bool,
    font: SharedString,
    focus: FocusHandle,
}

impl IslandView {
    pub fn new(bus: Rc<Bus>, cx: &mut Context<Self>) -> IslandView {
        let font = crate::island::font_name(cx);
        IslandView {
            bus,
            snap: None,
            mode: Mode::Compact,
            prev_mode: Mode::Compact,
            morphs: 0,
            tab: Tab::Overview,
            pinned: false,
            font,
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

    pub fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
    }

    /// Hotkey/click/deep link wants this window key so Escape and typing land here.
    pub fn grab_focus(&self, window: &mut Window) {
        self.focus.focus(window);
    }

    pub fn bus(&self) -> Rc<Bus> {
        self.bus.clone()
    }

    fn send(&self, input: Input) {
        self.bus.send(input);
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
        let body: AnyElementCompat = match self.mode {
            Mode::Compact => compact_body(self.snap.as_ref(), &self.bus, cx),
            Mode::Expanded => expanded_body(
                self.snap.as_ref(),
                self.tab,
                self.pinned,
                &self.bus,
                cx,
            ),
        };
        let morphs = self.morphs;
        div()
            .id("island-root")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _window, cx| {
                if e.keystroke.key == "escape" {
                    this.send(Input::Escape);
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
                    .border_color(rgb(theme::DIVIDER))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .font_family(self.font.clone())
                    .text_color(rgb(theme::TEXT))
                    .shadow_lg()
                    .on_click(cx.listener(|this, _e, _window, _cx| {
                        this.send(Input::CardClicked);
                    }))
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

/// The island view renders children as `AnyElement` so compact/expanded share one card type.
type AnyElementCompat = gpui::AnyElement;
