//! Drawing of the Profile page.

use super::profile_model::{RowKind, RowVm};
use super::profile_page::ProfilePage;
use super::profile_state::{Field, Panel, Task};
use super::DashboardPage;
use crate::dashboard::theme;
use crate::text_field;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, Stateful, Window};
use career_core::profile::FactId;

const PASTE_COLS: usize = 70;
const PASTE_ROWS: usize = 6;
/// Hover group of one fact row; its controls brighten while the pointer is on the row.
const ROW_GROUP: &str = "fact-row";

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

    /// Inline "Delete? / Cancel" for a fact waiting on its second click; stays visible without hover.
    fn confirm_controls(&self, n: usize, id: FactId, cx: &mut Context<Self>) -> Div {
        let on = self.can_change();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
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
            )
    }

    fn confirming(&self, row: &RowVm) -> Option<FactId> {
        row.id.filter(|id| self.confirm == Some(*id))
    }

    /// `n` is page-wide so element ids stay unique; `first` is the row's place in its card.
    fn fact_row(
        &self,
        n: usize,
        first: bool,
        row: &RowVm,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (indent, weight, top) = match row.kind {
            RowKind::Role if !first => (0., FontWeight::SEMIBOLD, 10.),
            RowKind::Role => (0., FontWeight::SEMIBOLD, 0.),
            RowKind::Bullet => (14., FontWeight::NORMAL, 0.),
            _ => (0., FontWeight::NORMAL, 0.),
        };
        let text_colour = if row.kind == RowKind::Bullet {
            0xd4d4d8
        } else {
            theme::TEXT
        };
        let d = div()
            .id(("row", n))
            .group(ROW_GROUP)
            .flex()
            .items_center()
            .gap(px(8.))
            .mt(px(top))
            .py(px(3.))
            .pr(px(6.))
            .pl(px(6. + indent))
            .rounded(px(8.))
            .hover(|s| s.bg(rgb(theme::STAT_TILE)))
            .text_size(px(13.))
            .text_color(rgb(text_colour))
            .font_weight(weight)
            .children(
                (row.kind == RowKind::Bullet)
                    .then(|| div().text_color(rgb(theme::FAINT)).child("\u{2022}")),
            )
            .child(div().flex_1().min_w_0().child(row.text.clone()))
            .children(row.differs.then(|| chip("differs", theme::ACCENT)));
        if let Some(id) = self.confirming(row) {
            return d.child(self.confirm_controls(n, id, cx));
        }
        d.child(self.row_controls(n, row, cx))
    }

    /// Source tag (unless it is the CV, the usual case), Edit and Delete: faint until hovered.
    fn row_controls(&self, n: usize, row: &RowVm, cx: &mut Context<Self>) -> Div {
        let on = self.can_change();
        let tag = (row.tag != "CV").then(|| chip(row.tag, theme::FAINT));
        let edit = row.id.filter(|_| row.editable()).map(|id| {
            button(("edit", n), "Edit", false, on)
                .py(px(2.))
                .on_click(cx.listener(move |this, _, window, cx| this.open_edit(id, window, cx)))
        });
        let delete = row.id.map(|id| {
            button(("del", n), "Delete", false, on)
                .py(px(2.))
                .on_click(cx.listener(move |this, _, _, cx| this.ask_delete(id, cx)))
        });
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .opacity(0.)
            .group_hover(ROW_GROUP, |s| s.opacity(1.))
            .children(tag)
            .children(edit)
            .children(delete)
    }

    /// Skills as wrapped pills: click to edit, x to delete.
    fn skill_pills(&self, first: usize, rows: &[RowVm], cx: &mut Context<Self>) -> Div {
        let on = self.can_change();
        let pills = rows.iter().enumerate().map(|(i, row)| {
            let n = first + i;
            let pill = div()
                .id(("row", n))
                .group(ROW_GROUP)
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .pr(px(6.))
                .py(px(3.))
                .rounded_full()
                .bg(rgb(theme::CHIP))
                .text_size(px(12.5))
                .text_color(rgb(0xd4d4d8));
            let Some(id) = row.id else {
                return pill.pr(px(10.)).child(row.text.clone());
            };
            if self.confirming(row).is_some() {
                return pill
                    .child(row.text.clone())
                    .child(self.confirm_controls(n, id, cx));
            }
            let tag = (row.tag != "CV").then(|| chip(row.tag, theme::FAINT));
            pill.hover(|s| s.bg(rgb(0x33333a)))
                .child(div().id(("edit", n)).child(row.text.clone()).on_click(
                    cx.listener(move |this, _, window, cx| this.open_edit(id, window, cx)),
                ))
                .children(row.differs.then(|| chip("differs", theme::ACCENT)))
                .children(tag)
                .child(
                    div()
                        .id(("del", n))
                        .px(px(4.))
                        .text_color(rgb(theme::FAINT))
                        .hover(|s| s.text_color(rgb(theme::BAD)))
                        .child("\u{d7}")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if on {
                                this.ask_delete(id, cx)
                            }
                        })),
                )
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .pt(px(4.))
            .children(pills)
    }

    fn import_bar(&self, cx: &mut Context<Self>) -> Div {
        let on = self.can_import();
        // Once there is a profile, importing is done; the next step is tailoring for a job.
        let has_profile = !self.sections.is_empty();
        let tailor = has_profile.then(|| {
            button("go-tailor", "Tailor a CV for a job \u{2192}", true, true)
                .ml_auto()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.signals.open_dashboard.set(Some(DashboardPage::Cvs));
                    cx.notify();
                }))
        });
        let connect = (self.connected() == Some(false)).then(|| {
            div()
                .id("connect-first")
                .text_size(px(12.))
                .text_color(rgb(theme::ACCENT))
                .child("Connect a model first")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.signals.open_dashboard.set(Some(DashboardPage::Connection));
                    cx.notify();
                }))
        });
        let status = self.status.clone().map(|(good, text)| {
            // Progress is neutral: green is for a finished import only.
            let colour = match (self.importing, good) {
                (true, _) => theme::MUTED,
                (false, true) => theme::GOOD,
                (false, false) => theme::BAD,
            };
            let retry = (!good && self.retry.is_some()).then(|| {
                button("import-retry", "Try again", true, self.can_import())
                    .on_click(cx.listener(|this, _, _, cx| this.try_again(cx)))
            });
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(colour))
                        .child(text),
                )
                .children(retry)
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
                        button("import-cv", "Import CV (PDF)", !has_profile, on)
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
                    .children(connect)
                    .children(tailor),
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
        // The review opens from a background job with no window at hand, so focus it here.
        if matches!(self.panel, Panel::Consent(..) | Panel::Review(..))
            && !self.overlay_focus.is_focused(window)
        {
            window.focus(&self.overlay_focus);
        }
        let cards: Vec<Div> = {
            let mut n = 0;
            let mut out = Vec::new();
            for sec in &self.sections {
                let mut card = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .bg(rgb(theme::CARD))
                    .rounded(px(16.))
                    .p(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .mb(px(6.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(sec.title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::FAINT))
                                    .child(sec.rows.len().to_string()),
                            ),
                    );
                if sec.title == "Skills" {
                    card = card.child(self.skill_pills(n, &sec.rows, cx));
                    n += sec.rows.len();
                } else {
                    for (i, row) in sec.rows.iter().enumerate() {
                        card = card.child(self.fact_row(n, i == 0, row, cx));
                        n += 1;
                    }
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
            Panel::Consent(task, text) => self.consent_card(*task, text, cx),
            Panel::Review(_, lists) => self.review_card(lists, cx),
            Panel::Edit { fields, active, .. } => self.edit_card(fields, *active, window, cx),
        };
        Some(
            div()
                .id("overlay")
                .track_focus(&self.overlay_focus)
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.overlay_key(e, cx)))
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
