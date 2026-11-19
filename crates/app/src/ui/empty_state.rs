//! The centred "nothing here" message.

use gpui::{div, prelude::*, px, rgb, Div, SharedString};
use crate::island::theme;

pub fn empty_state(message: impl Into<SharedString>) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .py(px(24.))
        .text_size(px(13.))
        .text_color(rgb(theme::MUTED))
        .child(message.into())
}
