//! The on/off switch used for Pause agent, hotkey enable, launch-at-login.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, Window};
use crate::island::theme;

/// `toggle(id, on, cx, |this, _, _, cx| this.flip(cx))` → the pill + knob.
pub fn toggle<V: 'static>(
    id: &'static str,
    on: bool,
    label: impl Into<gpui::SharedString>,
    cx: &mut Context<V>,
    on_click: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .child(
            div()
                .w(px(30.))
                .h(px(17.))
                .rounded_full()
                .bg(rgb(if on { theme::ACCENT } else { theme::DIVIDER }))
                .child(
                    div()
                        .mt(px(2.))
                        .ml(px(if on { 15. } else { 2. }))
                        .size(px(13.))
                        .rounded_full()
                        .bg(rgb(theme::TEXT)),
                ),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(theme::TEXT))
                .child(label.into()),
        )
        .on_click(cx.listener(on_click))
}
