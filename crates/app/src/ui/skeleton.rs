//! Loading placeholders: grey rounded blocks in a card's silhouette.

use gpui::{div, prelude::*, px, rgb, Div};
use crate::island::theme;

fn bar(w: f32, h: f32) -> Div {
    div()
        .w(px(w))
        .h(px(h))
        .rounded(px(4.))
        .bg(rgb(theme::RAISED))
}

/// `skeleton_card()` → three grey bars approximating a row.
pub fn skeleton_card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .rounded(px(12.))
        .bg(rgb(theme::SURFACE))
        .child(bar(180.0, 12.0))
        .child(bar(280.0, 10.0))
        .child(bar(120.0, 10.0))
}

/// `skeleton_rows(n)` → n stacked card skeletons.
pub fn skeleton_rows(n: usize) -> Div {
    let mut col = div().flex().flex_col().gap(px(8.));
    for _ in 0..n {
        col = col.child(skeleton_card());
    }
    col
}
