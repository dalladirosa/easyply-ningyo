//! Drawing of the Profile page.

use super::profile_model::{RowKind, RowVm};
use super::profile_page::ProfilePage;
use super::profile_state::{Field, Panel, Task};
use super::PipPage;
use crate::popover::theme;
use crate::text_field;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, Stateful, Window};

const PASTE_COLS: usize = 70;
const PASTE_ROWS: usize = 6;

pub(super) fn button(
    id: impl Into<gpui::ElementId>,
    text: &str,
    primary: bool,
    on: bool,
) -> Stateful<Div> {
    let (bg, fg) = match (primary, on) {
        (true, true) => (theme::ACCENT, theme::ON_ACCENT),
        (false, true) => (theme::CHIP, 0xd4d4d8),
        (_, false) => (theme::CHIP, theme::FAINT),
    };
    div()
        .id(id)
        .flex_none()
        .px(px(14.))
        .py(px(6.))
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.to_string())
}

pub(super) fn field_box(focused: bool) -> Div {
    div()
        .w_full()
        .flex()
        .px(px(10.))
        .py(px(7.))
        .overflow_hidden()
        .rounded(px(10.))
        .bg(rgb(0x000000))
        .border_1()
        .border_color(rgb(if focused { theme::ACCENT } else { theme::CHIP }))
        .text_size(px(13.))
}

fn chip(text: &'static str, colour: u32) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded_full()
        .border_1()
        .border_color(rgb(colour))
        .text_color(rgb(colour))
        .text_size(px(10.))
        .child(text)
}

impl ProfilePage {
    /// The page came into view: facts may have changed on the CVs page, the key on Connection.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.reload();
        cx.notify();
    }

    /// `None` while the Keychain check runs; the Connection page updates it on save and remove.
    pub(super) fn connected(&self) -> Option<bool> {
        self.signals.key_known.get()
    }

    fn fact_row(&self, n: usize, row: &RowVm, cx: &mut Context<Self>) -> Stateful<Div> {
        let (indent, colour, weight) = match row.kind {
            RowKind::Role => (0., theme::TEXT, FontWeight::SEMIBOLD),
            RowKind::Bullet => (14., theme::TEXT, FontWeight::NORMAL),
            _ => (0., theme::TEXT, FontWeight::NORMAL),
        };
        let mut d = div()
            .id(("row", n))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(indent))
            .py(px(3.))
            .text_size(px(13.))
            .text_color(rgb(colour))
            .font_weight(weight)
            .child(div().flex_1().min_w_0().child(row.text.clone()))
            .child(chip(row.tag, theme::FAINT));
        if row.differs {
            d = d.child(chip("differs", theme::ACCENT));
        }
        let on = self.can_change();
        if let (Some(id), Some(_)) = (row.id, self.confirm.filter(|c| Some(*c) == row.id)) {
            return d
                .child(
                    div()
                        .text_color(rgb(theme::BAD))
                        .text_size(px(12.))
                        .child(self.delete_prompt(id)),
                )
                .child(
                    button(("del-yes", n), "Delete", true, on)
                        .py(px(2.))
                        .on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))),
                )
                .child(
                    button(("del-no", n), "Cancel", false, true)
                        .py(px(2.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm = None;
                            cx.notify();
                        })),
                );
        }
        if let (Some(id), true) = (row.id, row.editable()) {
            d =
                d.child(button(("edit", n), "Edit", false, on).py(px(2.)).on_click(
                    cx.listener(move |this, _, window, cx| this.open_edit(id, window, cx)),
                ));
        }
        if let Some(id) = row.id {
            d = d.child(
                button(("del", n), "Delete", false, on)
                    .py(px(2.))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_delete(id, cx))),
            );
        }
        d
    }

    fn import_bar(&self, cx: &mut Context<Self>) -> Div {
        let on = self.can_import();
        let connect = (self.connected() == Some(false)).then(|| {
            div()
                .id("connect-first")
                .text_size(px(12.))
                .text_color(rgb(theme::ACCENT))
                .child("Connect a model first")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.signals.open_pip.set(Some(PipPage::Connection));
                    cx.notify();
                }))
        });
        let status = self.status.clone().map(|(good, text)| {
            div()
                .text_size(px(12.5))
                .text_color(rgb(if good { theme::GOOD } else { theme::BAD }))
                .child(text)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        button("import-cv", "Import CV (PDF)", true, on)
                            .on_click(cx.listener(|this, _, _, cx| this.start(Task::Cv, cx))),
                    )
                    .child(
                        button("import-li-pdf", "Import LinkedIn (PDF)", false, on).on_click(
                            cx.listener(|this, _, _, cx| this.start(Task::LinkedInPdf, cx)),
                        ),
                    )
                    .child(
                        button("import-li-text", "Import LinkedIn (paste)", false, true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.paste_open = !this.paste_open;
                                cx.notify();
                            }),
                        ),
                    )
                    .children(connect),
            )
            .children(status)
    }

    fn paste_box(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.paste_open {
            return None;
        }
        let focused = self.paste_focus.is_focused(window);
        let target = self.paste_focus.clone();
        let ready = self.can_import() && self.paste_ready();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    field_box(focused)
                        .id("paste")
                        .track_focus(&self.paste_focus)
                        .child(text_field::view(
                            &self.paste,
                            focused,
                            "Paste your LinkedIn profile text here",
                            self.font.clone(),
                            PASTE_COLS,
                            PASTE_ROWS,
                        ))
                        .on_click(cx.listener(move |_, _, window, _| window.focus(&target)))
                        .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                            this.type_into(Field::Paste, e, window, cx)
                        })),
                )
                .child(
                    div()
                        .flex()
                        .child(button("import-pasted", "Import", true, ready).on_click(
                            cx.listener(|this, _, _, cx| this.start(Task::LinkedInText, cx)),
                        )),
                ),
        )
    }
}

impl Render for ProfilePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards: Vec<Div> = {
            let mut n = 0;
            let mut out = Vec::new();
            for sec in &self.sections {
                let mut card = div()
                    .bg(rgb(theme::CARD))
                    .rounded(px(16.))
                    .p(px(14.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(sec.title),
                    );
                for row in &sec.rows {
                    card = card.child(self.fact_row(n, row, cx));
                    n += 1;
                }
                out.push(card);
            }
            out
        };
        let empty = cards.is_empty().then(|| {
            div()
                .text_size(px(13.))
                .text_color(rgb(theme::MUTED))
                .child("Import your CV to start your profile.")
        });
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .p(px(24.))
                    .child(self.import_bar(cx))
                    .children(self.paste_box(window, cx))
                    .child(
                        div()
                            .id("facts")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .children(cards)
                            .children(empty),
                    ),
            )
            .children(self.overlay(window, cx))
    }
}

impl ProfilePage {
    fn overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let card = match &self.panel {
            Panel::Idle => return None,
            Panel::Consent(task) => self.consent_card(*task, cx),
            Panel::Review(_, lists) => self.review_card(lists, cx),
            Panel::Edit { fields, active, .. } => self.edit_card(fields, *active, window, cx),
        };
        Some(
            div()
                .id("overlay")
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0x000000b3))
                .child(card),
        )
    }
}
