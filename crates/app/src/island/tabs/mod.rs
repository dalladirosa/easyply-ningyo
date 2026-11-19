//! The island tab row: Overview · Applications · Approvals · Activity · Agent with a
//! sliding highlight. Tab clicks are view-local; the controller only hears deep links.

use crate::island::view::IslandView;
use crate::island::{Tab, theme};
use gpui::{div, prelude::*, px, rgb, Context, IntoElement, SharedString};



pub fn tab_bar(active: Tab, cx: &mut Context<IslandView>) -> impl IntoElement {
    let mut row = div()
        .flex()
        .gap(px(2.))
        .px(px(10.))
        .py(px(6.))
        .border_b_1()
        .border_color(rgb(theme::DIVIDER));
    for tab in Tab::ALL {
        let on = tab == active;
        row = row.child(
            div()
                .id(gpui::ElementId::Name(format!("tab-{}", tab.label().to_lowercase()).into()))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(8.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT))
                })
                .when(!on, |d| d.text_color(rgb(theme::MUTED)))
                .child(SharedString::from(tab.label()))
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.set_tab(tab, cx);
                })),
        );
    }
    row
}
