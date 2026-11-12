//! The hover popover: a borderless pop-up window under the tray icon.

mod banner;
mod jobs;
pub mod needs_you;
mod pipeline;
pub mod snapshot;
mod theme;

use crate::hover::Zone;
use gpui::{
    div, point, prelude::*, px, rgb, rgba, size, App, Bounds, Context, FocusHandle, FontWeight,
    IntoElement, Render, SharedString, Subscription, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use ningyo_core::Store;
use snapshot::Snapshot;
use std::cell::Cell;
use std::rc::Rc;

pub const WIDTH: f32 = 720.0;
pub const HEIGHT: f32 = 500.0;
const GAP_BELOW_ICON: f32 = 6.0;
const FONT: &str = "Outfit";
const FALLBACK_FONT: &str = ".SystemUIFont";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Pipeline,
    NeedsYou,
    Rules,
    Cvs,
    Profile,
}

impl Tab {
    const ALL: [Tab; 5] = [
        Tab::Pipeline,
        Tab::NeedsYou,
        Tab::Rules,
        Tab::Cvs,
        Tab::Profile,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Pipeline => "Pipeline",
            Tab::NeedsYou => "Needs you",
            Tab::Rules => "Rules",
            Tab::Cvs => "CVs",
            Tab::Profile => "Profile",
        }
    }
}

/// Flags the view raises for the shell's polling loop (both run on the main thread).
#[derive(Default)]
pub struct Signals {
    /// The answer field has focus: pointer-leave must not close the popover.
    pub editing: Cell<Option<needs_you::Editing>>,
    /// The store changed: reload the snapshot, tray icon and popover now.
    pub refresh: Cell<bool>,
}

pub struct PopoverView {
    snap: Snapshot,
    tab: Tab,
    store: Rc<Store>,
    font: SharedString,
    signals: Rc<Signals>,
    draft: String,
    error: Option<SharedString>,
    field_focus: FocusHandle,
    _activation: Subscription,
}

/// Screen rectangle (points) the popover occupies for an icon, x clamped to the screen when its width is known.
pub fn zone_for(icon: &Zone, screen_width: Option<f32>) -> Zone {
    let centre = (icon.x0 + icon.x1) / 2.0;
    let max_x = screen_width.map_or(f32::MAX, |w| (w - WIDTH).max(0.0));
    let x0 = (centre - WIDTH / 2.0).clamp(0.0, max_x);
    let y0 = icon.y1 + GAP_BELOW_ICON;
    Zone {
        x0,
        y0,
        x1: x0 + WIDTH,
        y1: y0 + HEIGHT,
    }
}

/// Opens the popover under `icon`. Must run on the main thread.
pub fn open(
    cx: &mut App,
    icon: &Zone,
    store: Rc<Store>,
    snap: Snapshot,
    signals: Rc<Signals>,
) -> Result<WindowHandle<PopoverView>, String> {
    let screen_width = cx
        .primary_display()
        .map(|d| f32::from(d.bounds().size.width));
    let zone = zone_for(icon, screen_width);
    let installed = cx.text_system().all_font_names().iter().any(|n| n == FONT);
    let font: SharedString = if installed { FONT } else { FALLBACK_FONT }.into();
    cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(zone.x0), px(zone.y0)),
                size: size(px(WIDTH), px(HEIGHT)),
            })),
            kind: WindowKind::PopUp,
            focus: false,
            is_movable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                // Losing key status (a click in another app) ends editing.
                let activation =
                    cx.observe_window_activation(window, |this: &mut PopoverView, window, cx| {
                        dev_log!("panel key: {}", window.is_window_active());
                        if !window.is_window_active() && this.signals.editing.get().is_some() {
                            this.stop_editing(window);
                            cx.notify();
                        }
                    });
                PopoverView {
                    snap,
                    tab: Tab::Pipeline,
                    store,
                    font,
                    signals,
                    draft: String::new(),
                    error: None,
                    field_focus: cx.focus_handle(),
                    _activation: activation,
                }
            })
        },
    )
    .map_err(|e| e.to_string())
}

impl PopoverView {
    /// A periodic refresh keeps the draft; a different question starts clean.
    pub fn set_snapshot(&mut self, snap: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let question = |s: &Snapshot| s.needs.first.as_ref().map(|q| q.app_id);
        if question(&snap) != question(&self.snap) {
            self.draft.clear();
            self.error = None;
            self.stop_editing(window);
        }
        self.snap = snap;
        cx.notify();
    }

    fn toggle_running(&mut self, cx: &mut Context<Self>) {
        let next = !self.snap.running;
        match self.store.set_running(next) {
            Ok(()) => {
                self.snap.running = next;
                self.signals.refresh.set(true); // repaint the tray icon now
            }
            Err(e) => eprintln!("popover: cannot save running flag: {e}"),
        }
        cx.notify();
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_question = self.snap.needs.first.is_some();
        let tabs = Tab::ALL.into_iter().map(|tab| {
            let on = tab == self.tab;
            div()
                .id(tab.label())
                .flex()
                .items_center()
                .gap(px(7.))
                .px(px(14.))
                .py(px(7.))
                .rounded_full()
                .text_size(px(14.))
                .text_color(rgb(if on { 0xffffff } else { theme::MUTED }))
                .when(on, |t| {
                    t.bg(rgb(theme::CHIP)).font_weight(FontWeight::MEDIUM)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
                .child(tab.label())
                .when(tab == Tab::NeedsYou && has_question, |t| {
                    t.child(div().size(px(7.)).rounded_full().bg(rgb(theme::ACCENT)))
                })
        });
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(tabs)
            .child(div().flex_1())
            .child(self.run_switch(cx))
    }

    fn run_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.snap.running;
        let knob =
            div()
                .size(px(14.))
                .rounded_full()
                .bg(rgb(if on { 0x04210f } else { theme::MUTED }));
        let track = div()
            .id("running-switch")
            .w(px(34.))
            .h(px(20.))
            .px(px(3.))
            .flex()
            .items_center()
            .when(on, |t| t.justify_end())
            .rounded(px(10.))
            .bg(rgb(if on { theme::GOOD } else { theme::CHIP }))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_running(cx)))
            .child(knob);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(6.))
            .py(px(5.))
            .rounded_full()
            .bg(rgb(theme::RUN_PILL))
            .text_size(px(13.))
            .text_color(rgb(0xd4d4d8))
            .child(if on {
                "Pip is running"
            } else {
                "Pip is paused"
            })
            .child(track)
    }
}

impl Render for PopoverView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.tab {
            Tab::Pipeline => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(self.banner(window, cx))
                .child(pipeline::view(&self.snap)),
            _ => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(theme::MUTED))
                .child("Coming soon"),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .bg(rgb(theme::BG))
            .border_1()
            .border_color(rgba(0xffffff17))
            .rounded(px(28.))
            .overflow_hidden()
            .font_family(self.font.clone())
            .text_color(rgb(theme::TEXT))
            .child(self.tabs(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon_at(x0: f32) -> Zone {
        Zone {
            x0,
            y0: 0.0,
            x1: x0 + 24.0,
            y1: 24.0,
        }
    }

    #[test]
    fn zone_sits_under_icon_centred() {
        let z = zone_for(&icon_at(1000.0), Some(1512.0));
        assert_eq!((z.x0, z.y0, z.x1), (652.0, 30.0, 1372.0));
        assert_eq!(z.y1, 30.0 + HEIGHT);
    }

    #[test]
    fn zone_clamps_to_screen() {
        let right = zone_for(&icon_at(1480.0), Some(1512.0));
        assert_eq!((right.x0, right.x1), (1512.0 - WIDTH, 1512.0));
        let left = zone_for(&icon_at(10.0), Some(1512.0));
        assert_eq!(left.x0, 0.0);
        let unknown = zone_for(&icon_at(1480.0), None);
        assert_eq!(unknown.x0, 1492.0 - 360.0);
    }

    #[test]
    fn toggling_running_persists_in_store() {
        let store = Rc::new(Store::open_in_memory().unwrap());
        store.set_running(false).unwrap();
        assert!(!store.is_running().unwrap());
        store.set_running(true).unwrap();
        assert!(store.is_running().unwrap());
    }
}
