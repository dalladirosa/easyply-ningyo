//! A status pill: word + colour, used for application statuses and agent states.

use gpui::{div, prelude::*, px, rgb, Div, Rgba};
use crate::island::theme;

/// A ~18%-opacity wash of `color` for badge backgrounds.
fn wash(color: u32) -> Rgba {
    let c = rgb(color);
    Rgba { a: 0.20, ..c }
}

/// The badge's colour by kind.
pub fn color_for(kind: &str) -> u32 {
    match kind {
        "shortlisted" | "applied" | "submitted" | "offer" => theme::SUCCESS,
        "preparing" | "prepared" | "awaiting_approval" | "ready_to_submit" | "submitting"
        | "manual_handoff" | "assessment" | "interview" => theme::ACCENT,
        "rejected" | "failed" | "needs_review" | "error" => theme::ERROR,
        "unconfirmed" | "withdrawn" => theme::WARNING,
        _ => theme::MUTED,
    }
}

/// `status_badge("interview", "Interview")` → a pill with a tinted background.
pub fn status_badge(status: &str, label: impl Into<gpui::SharedString>) -> Div {
    let color = color_for(status);
    div()
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .text_size(px(11.))
        .text_color(rgb(color))
        .bg(wash(color))
        .child(label.into())
}
