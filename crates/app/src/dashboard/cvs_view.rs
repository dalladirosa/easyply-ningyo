//! Drawing of the CVs page.

use super::cvs_page::{CvsPage, Field};
use super::profile_view::{button, field_box};
use crate::dashboard::theme;
use crate::text_field;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, Stateful, Window};

const PASTE_COLS: usize = 30;
const PASTE_ROWS: usize = 8;
const NAME_COLS: usize = 24;
const GAP_COLS: usize = 40;

pub(super) fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(14.))
        .rounded(px(16.))
        .bg(rgb(theme::CARD))
}

pub(super) fn label(text: &str) -> Div {
    div()
        .text_size(px(10.))
        .text_color(rgb(theme::FAINT))
        .child(text.to_uppercase())
}

pub(super) fn heading(text: &str) -> Div {
    div()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_string())
}

impl CvsPage {
    /// A text field for `field`; the box shape and hint depend on which field it is.
    pub(super) fn input(
        &self,
        field: Field,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, placeholder, cols, rows) = match field {
            Field::Paste => ("paste", "Paste the job post here", PASTE_COLS, PASTE_ROWS),
            Field::Company => ("company", "Company", NAME_COLS, 1),
            Field::Role => ("role", "Role", NAME_COLS, 1),
            Field::Gap => (
                "gap-detail",
                "Name it and say how you used it, e.g. Airflow: scheduled nightly jobs",
                GAP_COLS,
                1,
            ),
        };
        let handle = self.focus_of(field).clone();
        let focused = handle.is_focused(window);
        let target = handle.clone();
        let edit = match field {
            Field::Paste => &self.paste,
            Field::Company => &self.company,
            Field::Role => &self.role,
            Field::Gap => match &self.gap {
                Some((_, e)) => e,
                None => &self.paste,
            },
        };
        field_box(focused)
            .min_h(px(if rows > 1 { 130. } else { 0. }))
            .id(id)
            .track_focus(&handle)
            .child(text_field::view(
                edit,
                focused,
                placeholder,
                self.font.clone(),
                cols,
                rows,
            ))
            .on_click(cx.listener(move |_, _, window, _| window.focus(&target)))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                this.type_into(field, e, window, cx)
            }))
    }

    fn detail(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(t) = &self.current else {
            return div()
                .text_size(px(13.))
                .text_color(rgb(theme::MUTED))
                .child("Paste a job post to tailor your CV.");
        };
        let export = button("export", "Export PDF", true, self.can_export())
            .on_click(cx.listener(|this, _, _, cx| this.export(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label("Company"))
                            .child(self.input(Field::Company, window, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label("Role"))
                            .child(self.input(Field::Role, window, cx)),
                    )
                    .child(export),
            )
            .child(self.requirements_card(t))
            .children(self.gap_card(t, window, cx))
            .child(self.preview_card(t, cx))
    }
}

impl Render for CvsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .gap(px(16.))
            .p(px(20.))
            .child(
                div()
                    .id("cvs-left")
                    .w(px(280.))
                    .flex_none()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.new_card(window, cx))
                    .child(self.list_card(cx)),
            )
            .child(
                div()
                    .id("cvs-right")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(self.detail(window, cx)),
            )
    }
}
