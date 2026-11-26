//! The menu-bar island: a transparent, always-expanded-size window whose inner card
//! morphs between the compact peek and the full tabbed panel. `Controller` decides
//! (pure); `view` paints; the shell pumps pointers, timers and effects.

pub mod compact;
pub mod controller;
pub mod expanded;
pub mod geometry;
pub mod tabs;
pub mod theme;
pub mod title;
pub mod view;

pub use controller::{
    Anchor, Controller, ControllerSettings, DashboardDest, Effect, Goals, Input, Link, MenuSpec,
    Mode, Notice, Priority, Tab, TrayButton,
};
pub use view::IslandView;

use gpui::{px, App, SharedString};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

/// Loaded at start-up; falls back to the system UI font.
pub const FALLBACK_FONT: &str = ".SystemUIFont";

/// The island's typefaces from the pen.dev design, bundled and registered by `register_fonts`.
pub const ISLAND_FONT: &str = "Sora";
/// Numbers and timestamps: fixed-width so columns line up.
pub const MONO_FONT: &str = "Roboto Mono";

/// Register the bundled fonts (Sora, Roboto Mono; both OFL) with gpui's text system; the
/// island and the tracker window both use them.
/// Call once before the first window opens; on failure text falls back per glyph.
pub fn register_fonts(cx: &mut App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        include_bytes!("../../assets/fonts/Sora-Regular.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/Sora-Medium.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/Sora-SemiBold.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/Sora-Bold.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/RobotoMono-Regular.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/RobotoMono-Medium.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/RobotoMono-SemiBold.ttf").as_slice().into(),
        include_bytes!("../../assets/fonts/RobotoMono-Bold.ttf").as_slice().into(),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("island: cannot register bundled fonts: {e}");
    }
}

/// The font needs `cx` at first call, so `OnceLock`, not `LazyLock`.
static FONT: OnceLock<SharedString> = OnceLock::new();

pub(crate) fn font_name(cx: &mut App) -> SharedString {
    FONT.get_or_init(|| {
        let installed = cx.text_system().all_font_names();
        if installed.iter().any(|f| f == "SF Pro Text") {
            "SF Pro Text".into()
        } else {
            FALLBACK_FONT.into()
        }
    })
    .clone()
}

/// The island view's channel back to the controller; every click lands as an `Input`.
pub(crate) struct Bus {
    tx: Sender<Input>,
}

impl Bus {
    pub fn new(tx: Sender<Input>) -> Bus {
        Bus { tx }
    }

    /// Send an input to the island controller (clicks, edits, links).
    pub fn send(&self, input: Input) {
        let _ = self.tx.send(input);
    }
}

/// The island window size: always the expanded card's bounds; the card inside shrinks.
pub fn window_size() -> gpui::Size<gpui::Pixels> {
    gpui::size(px(geometry::EXPANDED.0 + 16.0), px(geometry::EXPANDED.1 + 16.0))
}

