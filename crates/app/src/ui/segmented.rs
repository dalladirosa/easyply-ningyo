//! A segmented control: one row of options, the selected one highlighted.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString, Window};
use crate::island::theme;

/// `segmented(id, &["copilot","approval-only"], 0, cx, |this, _, _, cx, i| this.pick(i))`.
/// The click handler receives the selected index via a closure the caller curries.
pub fn segmented<V: 'static>(
    id_prefix: &'static str,
    options: &[SharedString],
    selected: usize,
    cx: &mut Context<V>,
    on_pick: std::rc::Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static>,
) -> impl IntoElement {
    let mut row = div()
        .flex()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(9.))
        .bg(rgb(theme::RAISED));
    for (i, opt) in options.iter().enumerate() {
        let active = i == selected;
        row = row.child(
            div()
                .id(gpui::ElementId::Name(format!("{id_prefix}-{i}").into()))
                .px(px(10.))
                .py(px(3.))
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(12.))
                .when(active, |d| {
                    d.bg(rgb(theme::SURFACE)).text_color(rgb(theme::TEXT))
                })
                .when(!active, |d| d.text_color(rgb(theme::MUTED)))
                .child(opt.clone())
                .on_click(cx.listener({
                    let on_pick = on_pick.clone();
                    move |v, _e, w, cx| on_pick(v, i, w, cx)
                })),
        );
    }
    row
}
