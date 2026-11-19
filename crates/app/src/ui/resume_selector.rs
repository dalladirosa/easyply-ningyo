//! The resume/CV picker: one row per stored CV with a name, size, and active radio.

use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString, Window};
use crate::island::theme;

pub struct ResumeRow {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub active: bool,
}

/// `resume_selector(&rows, cx, |this, _, _, cx, i| this.pick_cv(i))`.
pub fn resume_selector<V: 'static>(
    rows: &[ResumeRow],
    cx: &mut Context<V>,
    on_pick: std::rc::Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static>,
    on_delete: std::rc::Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static>,
) -> impl IntoElement {
    let mut col = div().flex().flex_col().gap(px(4.));
    for (i, r) in rows.iter().enumerate() {
        col = col.child(
            div()
                .id(gpui::ElementId::Name(format!("cv-{i}").into()))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(r.active, |d| d.bg(rgb(theme::RAISED)))
                .when(!r.active, |d| d.hover(|d| d.bg(rgb(theme::SURFACE))))
                .child(
                    div()
                        .size(px(8.))
                        .rounded_full()
                        .bg(rgb(if r.active { theme::ACCENT } else { theme::DIVIDER }))
                        .flex_none(),
                )
                .child(
                    div()
                        .flex_1()
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(theme::TEXT))
                                .child(SharedString::from(r.name.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(SharedString::from(r.detail.clone())),
                        ),
                )
                .child(
                    div()
                        .id(gpui::ElementId::Name(format!("cv-del-{i}").into()))
                        .px(px(4.))
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child("×")
                        .on_click(cx.listener({
                            let on_delete = on_delete.clone();
                            move |v, _e, w, cx| {
                                cx.stop_propagation();
                                on_delete(v, i, w, cx)
                            }
                        })),
                )
                .on_click(cx.listener({
                    let on_pick = on_pick.clone();
                    move |v, _e, w, cx| on_pick(v, i, w, cx)
                })),
        );
    }
    col
}
