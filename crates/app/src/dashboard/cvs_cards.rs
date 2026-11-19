//! The cards of the CVs page: new post, past tailorings, requirements, gaps, preview.

use super::cv_preview::{document, preview};
use super::cvs_page::{CvsPage, Field};
use super::cvs_state::{day_label, removed_summary, requirement_marks};
use super::cvs_view::{card, heading, label};
use super::profile_view::button;
use super::DashboardPage;
use crate::dashboard::theme;
use crate::text_field;
use gpui::{div, prelude::*, px, rgb, Context, Div, Stateful, Window};
use career_core::tailored::open_gaps;
use career_core::tailoring_store::{recheck, GapAnswer};

impl CvsPage {
    pub(super) fn new_card(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let connect = (self.connected() == Some(false) && !super::cvs_fake::enabled()).then(|| {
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
        let ready = self.can_tailor();
        let tailor_text = if self.busy() {
            "Tailoring\u{2026}"
        } else {
            "Tailor my CV"
        };
        let status = self.status.clone().map(|(good, text)| {
            div()
                .text_size(px(12.))
                .text_color(rgb(if good { theme::GOOD } else { theme::BAD }))
                .child(text)
        });
        card()
            .child(label("Job post"))
            .child(self.input(Field::Paste, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("tailor", tailor_text, true, ready)
                            .on_click(cx.listener(|this, _, _, cx| this.tailor_new(cx))),
                    )
                    .child(
                        button("clear", "Clear", false, !self.busy()).on_click(cx.listener(
                            |this, _, _, cx| {
                                if !this.busy() {
                                    this.paste =
                                        text_field::TextEdit::new(true, this.paste.max_chars);
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .children(connect),
            )
            .children(status)
    }

    pub(super) fn list_card(&self, cx: &mut Context<Self>) -> Div {
        let rows: Vec<Stateful<Div>> = self
            .list
            .iter()
            .map(|t| {
                let id = t.id;
                let on = self.current.as_ref().map(|c| c.id) == Some(id);
                let title = format!("{} \u{b7} {}", t.company, t.role);
                let confirming = self.confirm == Some(id);
                let mut row = div()
                    .id(("tailoring", id as usize))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id(("open", id as usize))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(12.5))
                            .text_color(rgb(if on { theme::ACCENT } else { theme::TEXT }))
                            .child(title)
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::FAINT))
                                    .child(day_label(t.created_at)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.busy() {
                                    this.select(id);
                                    cx.notify();
                                }
                            })),
                    );
                if confirming {
                    row = row
                        .child(
                            button(("del-yes", id as usize), "Delete", true, !self.busy())
                                .py(px(2.))
                                .on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))),
                        )
                        .child(
                            button(("del-no", id as usize), "Cancel", false, true)
                                .py(px(2.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm = None;
                                    cx.notify();
                                })),
                        );
                } else {
                    row = row.child(
                        button(("del", id as usize), "Delete", false, !self.busy())
                            .py(px(2.))
                            .on_click(cx.listener(move |this, _, _, cx| this.ask_delete(id, cx))),
                    );
                }
                row
            })
            .collect();
        let empty = rows.is_empty().then(|| {
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child("No tailored CVs yet.")
        });
        card()
            .child(heading("Past tailorings"))
            .children(rows)
            .children(empty)
    }

    pub(super) fn requirements_card(&self, t: &career_core::tailoring_store::Tailoring) -> Div {
        let rows = requirement_marks(&t.requirements, &self.facts)
            .into_iter()
            .map(|(text, covered)| {
                let (mark, colour) = if covered {
                    ("in profile", theme::GOOD)
                } else {
                    ("gap", theme::ACCENT)
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .child(div().flex_1().min_w_0().child(text))
                    .child(div().text_size(px(10.)).text_color(rgb(colour)).child(mark))
            });
        card().child(heading("The job asks for")).children(rows)
    }

    pub(super) fn gap_card(
        &self,
        t: &career_core::tailoring_store::Tailoring,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let gaps = open_gaps(&t.requirements, &self.facts, &t.skipped);
        if gaps.is_empty() {
            return None;
        }
        let on = !self.busy();
        let mut out = card().child(heading("Gaps")).child(
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child("Career Island leaves these out. Tell Career Island if you have one and it goes in."),
        );
        for (n, g) in gaps.into_iter().enumerate() {
            let text = g.text.clone();
            let asking = self.gap.as_ref().is_some_and(|(r, _)| *r == g.text);
            let (yes, no, skip) = (text.clone(), text.clone(), text.clone());
            let mut block = div().flex().flex_col().gap(px(6.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().text_size(px(12.5)).child(g.text))
                    .child(
                        button(("yes", n), "Yes, add a line", false, on)
                            .py(px(2.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_yes(yes.clone(), window, cx)
                            })),
                    )
                    .child(button(("no", n), "No", false, on).py(px(2.)).on_click(
                        cx.listener(move |this, _, _, cx| this.answer(&no, GapAnswer::No, cx)),
                    ))
                    .child(button(("skip", n), "Skip", false, on).py(px(2.)).on_click(
                        cx.listener(move |this, _, _, cx| this.answer(&skip, GapAnswer::Skip, cx)),
                    )),
            );
            if asking {
                block = block.child(self.input(Field::Gap, window, cx)).child(
                    div().flex().gap(px(8.)).child(
                        button("gap-add", "Add and tailor again", true, on)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_yes(cx))),
                    ),
                );
            }
            out = out.child(block);
        }
        Some(out)
    }

    pub(super) fn preview_card(
        &self,
        t: &career_core::tailoring_store::Tailoring,
        cx: &mut Context<Self>,
    ) -> Div {
        let again = (self.state.retry() == Some(t.id)).then(|| {
            let id = t.id;
            button("tailor-again", "Tailor again", true, !self.busy())
                .on_click(cx.listener(move |this, _, _, cx| this.tailor_again(id, cx)))
        });
        // Checked again against the profile as it is now, so the footer line stays true.
        let Some((cv, removed)) = recheck(t, &self.facts) else {
            return card()
                .child(div().text_color(rgb(theme::MUTED)).child("No CV yet."))
                .children(again);
        };
        let lines = removed_summary(&removed);
        let removed = (!lines.is_empty()).then(|| {
            let open = self.removed_open;
            let mut d = div().flex().flex_col().gap(px(3.)).child(
                div()
                    .id("removed-toggle")
                    .text_size(px(12.))
                    .text_color(rgb(theme::ACCENT))
                    .child(format!(
                        "Career Island removed {} {} it could not back up {}",
                        lines.len(),
                        if lines.len() == 1 { "line" } else { "lines" },
                        if open { "(hide)" } else { "(show)" }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.removed_open = !this.removed_open;
                        cx.notify();
                    })),
            );
            if open {
                for l in lines {
                    d = d.child(
                        div()
                            .pl(px(10.))
                            .text_size(px(11.5))
                            .text_color(rgb(theme::MUTED))
                            .child(l),
                    );
                }
            }
            d
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(again)
            .child(document(&preview(&cv, &self.facts)))
            .children(removed)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::GOOD))
                    .child("Every line comes from your profile."),
            )
    }
}
