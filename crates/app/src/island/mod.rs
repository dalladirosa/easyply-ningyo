//! The menu-bar island: a transparent window whose inner card morphs between the compact
//! overview and the Quick Log form. `Controller` decides (pure); `view` paints; the shell
//! pumps pointers, timers and effects.

pub mod compact;
pub mod controller;
pub mod geometry;
pub mod quick_log;
pub mod quick_log_view;
pub mod theme;
pub mod title;
pub mod view;

pub use controller::{
    Anchor, Controller, ControllerSettings, Effect, Goals, Input, MenuSpec, Mode, Notice,
    Priority, TrayButton,
};
pub use view::IslandView;

use gpui::{px, App};
use std::sync::mpsc::Sender;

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

/// The island window size: room for the largest card; the visible card inside is smaller.
pub fn window_size() -> gpui::Size<gpui::Pixels> {
    gpui::size(px(geometry::WINDOW.0 + 16.0), px(geometry::WINDOW.1 + 16.0))
}

