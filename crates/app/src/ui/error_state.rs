//! An inline error block with a retry hook.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString, Window};
use crate::island::theme;

/// `error_state("could not load", cx, |this, _, _, cx| this.retry(cx))`.
pub fn error_state<V: 'static>(
    message: impl Into<SharedString>,
    cx: &mut Context<V>,
    on_retry: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .size_full()
        .py(px(24.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(theme::ERROR))
                .child(message.into()),
        )
        .child(
            div()
                .id("retry")
                .px(px(10.))
                .py(px(4.))
                .rounded(px(7.))
                .bg(rgb(theme::RAISED))
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT))
                .cursor_pointer()
                .child("Try again")
                .on_click(cx.listener(on_retry)),
        )
}
