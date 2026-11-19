//! The three panels over the Profile page: first-import consent, the import review, the fact editor.

use super::profile_model::ReviewList;
use super::profile_page::ProfilePage;
use super::profile_state::Panel;
use super::profile_state::{Field, Task, ROLE_LABELS};
use super::profile_view::{button, field_box};
use crate::dashboard::theme;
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
    pub(super) fn consent_card(&self, task: Task, text: &str, cx: &mut Context<Self>) -> Div {
        // A paste is sent at once; a PDF import opens the picker next.
        let go = if task == Task::LinkedInText {
            "Send and import"
        } else {
            "Choose PDF\u{2026}"
        };
        panel()
            .child(title("Before the first import"))
            .child(div().text_color(rgb(theme::MUTED)).child(text.to_string()))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        button("consent-ok", go, true, true).on_click(
                            cx.listener(move |this, _, _, cx| this.accept_consent(task, cx)),
                        ),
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
        let status = self
            .status
            .clone()
            .map(|(_, t)| div().text_color(rgb(theme::BAD)).child(t));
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
            .children(status)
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
        fields: &[TextEdit],
        active: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.edit_focus.is_focused(window);
        let status = self
            .status
            .clone()
            .map(|(_, t)| div().text_color(rgb(theme::BAD)).child(t));
        let many = fields.len() > 1;
        let boxes = fields.iter().enumerate().map(|(i, edit)| {
            let on = focused && i == active;
            let label = many.then(|| {
                div()
                    .text_size(px(11.))
                    .text_color(rgb(theme::FAINT))
                    .child(ROLE_LABELS.get(i).copied().unwrap_or(""))
            });
            div().flex().flex_col().gap(px(4.)).children(label).child(
                field_box(on)
                    .id(("edit-field", i))
                    .child(text_field::view(
                        edit,
                        on,
                        "",
                        self.font.clone(),
                        EDIT_COLS,
                        1,
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Panel::Edit { active, .. } = &mut this.panel {
                            *active = i;
                        }
                        window.focus(&this.edit_focus);
                        cx.notify();
                    })),
            )
        });
        panel()
            .child(title(if many { "Edit role" } else { "Edit fact" }))
            .child(
                div()
                    .id("edit-fields")
                    .track_focus(&self.edit_focus)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(boxes)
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
                            .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                    )
                    .child(
                        button("edit-cancel", "Cancel", false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    ),
            )
    }
}
