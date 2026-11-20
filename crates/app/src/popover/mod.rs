//! The hover popover: a borderless pop-up window under the tray icon.

mod banner;
mod cvs;
mod jobs;
pub mod needs_you;
mod pipeline;
mod profile;
mod rules;
mod rules_form;
pub mod snapshot;
mod tabs;
mod theme;

use crate::hover::Zone;
use gpui::{
    div, point, prelude::*, px, rgb, size, AnimationExt, App, Bounds, Context, FocusHandle,
    IntoElement, Render, SharedString, Subscription, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use ningyo_core::Store;
use snapshot::Snapshot;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tabs::{switch_animation, Tab};

pub const WIDTH: f32 = 600.0;
pub const HEIGHT: f32 = 252.0;
const GAP_BELOW_ICON: f32 = 6.0;
const FONT: &str = "DM Sans";
const FALLBACK_FONT: &str = ".SystemUIFont";

/// DM Sans (SIL OFL 1.1, licence in `assets/fonts/OFL.txt`), bundled because it is not installed
/// on most Macs. The four weights the popover uses: regular, medium, semibold, bold.
const BUNDLED_FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/DMSans-Regular.ttf"),
    include_bytes!("../../assets/fonts/DMSans-Medium.ttf"),
    include_bytes!("../../assets/fonts/DMSans-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/DMSans-Bold.ttf"),
];

/// Make the bundled font available to GPUI. Call once at startup, before opening a window.
/// On failure the popover falls back to the system font, so this only logs.
pub fn register_fonts(cx: &App) {
    let fonts = BUNDLED_FONTS
        .iter()
        .map(|f| std::borrow::Cow::Borrowed(*f))
        .collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("popover: cannot load bundled font, using the system font: {e}");
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CvImport {
    #[default]
    Idle,
    Requested,
    Picking,
    Finished,
}

impl CvImport {
    pub fn blocks_popover(self) -> bool {
        matches!(self, Self::Requested | Self::Picking)
    }
}

/// Flags the view raises for the shell's polling loop (both run on the main thread).
#[derive(Default)]
pub struct Signals {
    pub discovery: Option<crate::discovery::Discovery>,
    pub tailoring: Option<crate::tailoring::Tailoring>,
    /// A text field has focus: pointer-leave must not close the popover.
    pub editing: Cell<Option<needs_you::Editing>>,
    /// The store changed: reload the snapshot, tray icon and popover now.
    pub refresh: Cell<bool>,
    pub cv_import: Cell<CvImport>,
    pub import_error: RefCell<Option<String>>,
    pub reopen_profile: Cell<bool>,
}

pub struct PopoverView {
    snap: Snapshot,
    tab: Tab,
    /// The tab that was open before the last switch; the highlight slides from it.
    prev_tab: Tab,
    /// Bumped on every tab change; keys the switch animations so each change restarts them.
    switches: usize,
    store: Rc<Store>,
    font: SharedString,
    signals: Rc<Signals>,
    draft: String,
    error: Option<SharedString>,
    field_focus: FocusHandle,
    rules: rules::RulesTab,
    profile: profile::ProfileTab,
    cvs: cvs::CvsTab,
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
    dev_log!("popover font: {font}");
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
                let first_tab = if signals.reopen_profile.replace(false) {
                    Tab::Profile
                } else if std::env::var("NINGYO_TAB").as_deref() == Ok("cvs") {
                    Tab::Cvs
                } else if std::env::var("NINGYO_TAB").as_deref() == Ok("profile") {
                    Tab::Profile
                } else if snap.needs.first.is_some() {
                    Tab::NeedsYou
                } else {
                    Tab::Overview
                };
                PopoverView {
                    profile: profile::ProfileTab::load(&store, signals.import_error.take()),
                    cvs: cvs::CvsTab::load(&store),
                    snap,
                    tab: first_tab,
                    prev_tab: first_tab,
                    switches: 0,
                    store,
                    font,
                    signals,
                    draft: String::new(),
                    error: None,
                    field_focus: cx.focus_handle(),
                    rules: rules::RulesTab::default(),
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
            if self.tab == Tab::NeedsYou {
                self.stop_editing(window);
            }
        }
        self.snap = snap;
        self.profile.reload_cv(&self.store);
        self.cvs.refresh(&self.store);
        cx.notify();
    }

    fn toggle_running(&mut self, cx: &mut Context<Self>) {
        let next = !self.snap.running;
        match self.store.set_running(next) {
            Ok(()) => {
                self.snap.running = next;
                if let Some(worker) = &self.signals.discovery {
                    worker.wake(false);
                }
                if let Some(worker) = &self.signals.tailoring {
                    worker.wake(false);
                }
                self.signals.refresh.set(true); // repaint the tray icon now
            }
            Err(e) => eprintln!("popover: cannot save running flag: {e}"),
        }
        cx.notify();
    }

    fn run_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.snap.running;
        let knob =
            div()
                .size(px(12.))
                .rounded_full()
                .bg(rgb(if on { 0x04210f } else { theme::MUTED }));
        let track = div()
            .id("running-switch")
            .w(px(30.))
            .h(px(18.))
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
            .py(px(4.))
            .rounded_full()
            .bg(rgb(theme::RUN_PILL))
            .text_size(px(12.))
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
        let body = match (self.tab, self.tab.section()) {
            (_, Some(section)) => pipeline::view(&self.snap, section),
            (Tab::NeedsYou, None) => self.needs_you_section(window, cx),
            (Tab::Rules, None) => self.rules_section(window, cx),
            (Tab::Profile, None) => self.profile_section(window, cx),
            (Tab::Cvs, None) => self.cvs_section(cx),
            _ => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(theme::MUTED))
                .child("Coming soon"),
        };
        let body = body.with_animation(("tab-body", self.switches), switch_animation(), |el, t| {
            el.opacity(t).relative().top(px((1.0 - t) * 12.0))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .bg(rgb(theme::BG))
            // The window is a titled macOS window: the system clips it and draws its own rim,
            // so an inner border or corner radius would show as a second outline and a gap.
            .overflow_hidden()
            .font_family(self.font.clone())
            .text_color(rgb(theme::TEXT))
            .child(self.tabs(window, cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::pipeline::Section;
    use super::*;

    #[test]
    fn overview_and_jobs_are_the_first_tabs() {
        let labels: Vec<_> = Tab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(
            labels,
            ["Overview", "Jobs", "Needs you", "Rules", "CVs", "Profile"]
        );
        assert_eq!(Tab::Overview.section(), Some(Section::Overview));
        assert_eq!(Tab::Jobs.section(), Some(Section::Jobs));
        assert_eq!(Tab::NeedsYou.section(), None);
    }

    #[test]
    fn every_tab_has_an_embedded_icon() {
        use gpui::AssetSource;
        for tab in Tab::ALL {
            let bytes = crate::assets::Assets
                .load(tab.icon())
                .unwrap()
                .unwrap_or_else(|| panic!("no bundled icon for {}", tab.label()));
            assert!(bytes.starts_with(b"<svg"), "{} is not an SVG", tab.icon());
        }
    }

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
        // The icon centre is x = 1012; the popover is centred on it.
        assert_eq!(
            (z.x0, z.y0, z.x1),
            (1012.0 - WIDTH / 2.0, 30.0, 1012.0 + WIDTH / 2.0)
        );
        assert_eq!(z.y1, 30.0 + HEIGHT);
    }

    #[test]
    fn zone_clamps_to_screen() {
        let right = zone_for(&icon_at(1480.0), Some(1512.0));
        assert_eq!((right.x0, right.x1), (1512.0 - WIDTH, 1512.0));
        let left = zone_for(&icon_at(10.0), Some(1512.0));
        assert_eq!(left.x0, 0.0);
        let unknown = zone_for(&icon_at(1480.0), None);
        assert_eq!(unknown.x0, 1492.0 - WIDTH / 2.0);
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
