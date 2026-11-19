//! A notification list row: unread dot, title, body, local time.

use gpui::{div, prelude::*, px, rgb, Div, SharedString};
use crate::island::theme;

/// `notification_row(unread, title, body, time)` → one row.
pub fn notification_row(
    unread: bool,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    time: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .gap(px(8.))
        .py(px(6.))
        .items_start()
        .child(
            div()
                .mt(px(5.))
                .size(px(6.))
                .rounded_full()
                .bg(rgb(if unread { theme::ACCENT } else { theme::DIVIDER }))
                .flex_none(),
        )
        .child(
            div()
                .flex_1()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::TEXT))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(body.into()),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(time.into()),
        )
}
