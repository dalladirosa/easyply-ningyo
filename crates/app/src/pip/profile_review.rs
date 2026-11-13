//! The three panels over the Profile page: first-import consent, the import review, the fact editor.

use super::profile_model::ReviewList;
use super::profile_page::{Field, ProfilePage, Task};
use super::profile_view::{button, field_box};
use crate::popover::theme;
use crate::text_field::{self, TextEdit};
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, Window};

const EDIT_COLS: usize = 56;

fn panel() -> Div {
    div()
        .w(px(520.))
        .max_h(px(440.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(18.))
        .rounded(px(16.))
        .bg(rgb(theme::CARD))
        .border_1()
        .border_color(rgb(theme::CHIP))
        .text_size(px(13.))
}

fn title(text: &str) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_string())
}

impl ProfilePage {
    pub(super) fn consent_card(&self, task: Task, cx: &mut Context<Self>) -> Div {
        panel()
            .child(title("Before the first import"))
            .child(div().text_color(rgb(theme::MUTED)).child(
                "Pip sends your CV to Command Code (the connected provider) to read it. Nothing is sent anywhere else.",
            ))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        button("consent-ok", "Send and import", true, true)
                            .on_click(cx.listener(move |this, _, _, cx| this.accept_consent(task, cx))),
                    )
                    .child(
                        button("consent-no", "Cancel", false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    ),
            )
    }

    pub(super) fn review_card(&self, lists: &[ReviewList], cx: &mut Context<Self>) -> Div {
        let groups = lists.iter().map(|l| {
            l.items.iter().fold(
                div().flex().flex_col().gap(px(2.)).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l.label.clone()),
                ),
                |d, item| {
                    d.child(
                        div()
                            .pl(px(10.))
                            .text_color(rgb(theme::MUTED))
                            .child(item.clone()),
                    )
                },
            )
        });
        panel()
            .child(title("Import review"))
            .child(
                div()
                    .id("review-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(groups),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        button("review-save", "Save", true, true)
                            .on_click(cx.listener(|this, _, _, cx| this.save_review(cx))),
                    )
                    .child(
                        button("review-discard", "Discard", false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    ),
            )
    }

    pub(super) fn edit_card(
        &self,
        edit: &TextEdit,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.edit_focus.is_focused(window);
        let target = self.edit_focus.clone();
        let status = self
            .status
            .clone()
            .map(|(_, t)| div().text_color(rgb(theme::BAD)).child(t));
        panel()
            .child(title("Edit fact"))
            .child(
                field_box(focused)
                    .id("edit-field")
                    .track_focus(&self.edit_focus)
                    .child(text_field::view(
                        edit,
                        focused,
                        "",
                        self.font.clone(),
                        EDIT_COLS,
                        1,
                    ))
                    .on_click(cx.listener(move |_, _, window, _| window.focus(&target)))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        this.type_into(Field::Edit, e, window, cx)
                    })),
            )
            .children(status)
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        button("edit-save", "Save", true, true)
                            .on_click(cx.listener(|this, _, _, cx| this.save_edit_clicked(cx))),
                    )
                    .child(
                        button("edit-cancel", "Cancel", false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    ),
            )
    }
}
