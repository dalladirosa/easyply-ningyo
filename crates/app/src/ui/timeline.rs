//! The application timeline: dots down a rail, one entry per event with actor and time.

use gpui::{div, prelude::*, px, rgb, Div, SharedString};
use crate::island::theme;

pub struct TimelineEntry {
    pub label: String,
    pub actor: String,
    pub at: String,
}

/// `timeline(&entries)` → the rail; entries are already in display order (newest last).
pub fn timeline(entries: &[TimelineEntry]) -> Div {
    let mut col = div().flex().flex_col();
    for (i, e) in entries.iter().enumerate() {
        col = col.child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .mt(px(4.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(rgb(theme::ACCENT))
                                .flex_none(),
                        )
                        .when(i + 1 < entries.len(), |d| {
                            d.child(div().w(px(1.)).flex_1().bg(rgb(theme::DIVIDER)))
                        }),
                )
                .child(
                    div()
                        .pb(px(10.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(theme::TEXT))
                                .child(SharedString::from(e.label.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(SharedString::from(format!("{} · {}", e.actor, e.at))),
                        ),
                ),
        );
    }
    col
}
