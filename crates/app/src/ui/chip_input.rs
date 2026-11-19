//! A list-of-short-values input: chips with × plus a small text field to add more.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString, Window};
use crate::island::theme;
use crate::text_field::TextEdit;
use crate::text_field;

/// `chip_input(items, edit, font, cx, on_remove, on_add)` → chips + the add field.
/// `on_remove` receives the chip index; `on_add` fires on Enter (handled by the caller's
/// key listener — this only renders).
pub fn chip_input<V: 'static>(
    items: &[String],
    edit: &TextEdit,
    focused: bool,
    placeholder: &'static str,
    font: SharedString,
    cx: &mut Context<V>,
    on_remove: std::rc::Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static>,
) -> impl IntoElement {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .p(px(6.))
        .rounded(px(8.))
        .bg(rgb(theme::RAISED))
        .border_1()
        .border_color(rgb(theme::DIVIDER));
    for (i, item) in items.iter().enumerate() {
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .pl(px(8.))
                .pr(px(4.))
                .py(px(2.))
                .rounded_full()
                .bg(rgb(theme::SURFACE))
                .text_size(px(11.))
                .text_color(rgb(theme::TEXT))
                .child(SharedString::from(item.clone()))
                .child(
                    div()
                        .id(gpui::ElementId::Name(format!("chip-x-{i}").into()))
                        .px(px(3.))
                        .rounded_full()
                        .cursor_pointer()
                        .text_color(rgb(theme::MUTED))
                        .on_click(cx.listener({
                            let on_remove = on_remove.clone();
                            move |v, _e, w, cx| on_remove(v, i, w, cx)
                        })),
                ),
        );
    }
    row.child(
        div().min_w(px(80.)).child(text_field::view(
            edit,
            focused,
            placeholder,
            font,
            14,
            1,
        )),
    )
}
