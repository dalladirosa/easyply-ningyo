//! The match score bar: 0–100, accent fill; the detail page pairs it with strengths/gaps.

use gpui::{div, prelude::*, px, rgb, Div};
use crate::island::theme;

/// `match_meter(Some(84))` → a thin bar filled to 84%.
pub fn match_meter(score: Option<u8>) -> Div {
    let (score, color) = match score {
        Some(s) => (s, theme::ACCENT),
        None => (0, theme::DIVIDER),
    };
    div()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(rgb(theme::DIVIDER))
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(gpui::relative(score as f32 / 100.0))
                .bg(rgb(color)),
        )
}
