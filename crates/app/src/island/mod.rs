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
    Anchor, Controller, ControllerSettings, DashboardDest, Effect, Input, Link, MenuSpec, Mode,
    Notice, Priority, Tab, TrayButton,
};
pub use view::IslandView;

use gpui::{px, App, SharedString};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

/// Loaded at start-up; falls back to the system UI font.
pub const FALLBACK_FONT: &str = ".SystemUIFont";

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

