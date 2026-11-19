//! The search field + status filter row used on the Applications and Agent pages.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, Window};
use crate::island::theme;

/// `search_filter(field, chips)` → styled row wrapping a caller-built field element.
pub fn search_filter(field: impl IntoElement, chips: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .px(px(10.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::DIVIDER))
                .text_size(px(13.))
                .child(field),
        )
        .child(chips)
}

/// One filter chip; `active` fills it.
pub fn chip<V: 'static>(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    active: bool,
    cx: &mut Context<V>,
    on_click: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.))
        .py(px(3.))
        .rounded_full()
        .text_size(px(11.))
        .cursor_pointer()
        .when(active, |d| {
            d.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT))
        })
        .when(!active, |d| {
            d.bg(rgb(theme::RAISED)).text_color(rgb(theme::MUTED))
        })
        .child(label.into())
        .on_click(cx.listener(on_click))
}
