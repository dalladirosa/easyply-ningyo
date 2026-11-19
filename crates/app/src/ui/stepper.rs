//! A number stepper: ‹ N › with click handlers; the caller owns the value.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString, Window};
use crate::island::theme;

fn arrow<V: 'static>(
    id: &'static str,
    glyph: &'static str,
    cx: &mut Context<V>,
    on_click: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(20.))
        .h(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(rgb(theme::TEXT))
        .bg(rgb(theme::RAISED))
        .child(glyph)
        .on_click(cx.listener(on_click))
}

/// `stepper("3/day", cx, on_minus, on_plus)`.
pub fn stepper<V: 'static>(
    value: impl Into<SharedString>,
    cx: &mut Context<V>,
    on_minus: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
    on_plus: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(arrow("step-minus", "‹", cx, on_minus))
        .child(
            div()
                .min_w(px(44.))
                .text_center()
                .text_size(px(13.))
                .text_color(rgb(theme::TEXT))
                .child(value.into()),
        )
        .child(arrow("step-plus", "›", cx, on_plus))
}
