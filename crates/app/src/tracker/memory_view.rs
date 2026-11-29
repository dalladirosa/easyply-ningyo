//! Paints the app sidebar (Tracker, Career Memory, Job Hunter, Tailor CV), shared by every
//! page, and the Career Memory page's studio column ("Ultra-Minimal Editorial Studio": base
//! CV strip, career story, verified building blocks).

use career_protocol::facts::FactKind;
use super::hunter_view::link;
use super::memory::{story_lines, Block, ImportReview, Note, ReviewItem, ReviewRow, StoryLine, StorySave};
use super::model::Nav;
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, page_header, text};
use super::{Page, TrackerWindow};
use gpui::{
    div, img, prelude::*, px, relative, rgb, Context, Div, FontWeight, HighlightStyle,
    SharedString, Stateful, StyledText, Window,
};

/// Caret drawn inside the story's text so it wraps with the words around it.
const CARET: &str = "|";

/// A sidebar badge: text and colour on a tint of `tone` (or of ink for neutral counts).
struct Badge {
    label: String,
    bg: gpui::Rgba,
    fg: u32,
}

fn badge(b: Badge) -> Div {
    div()
        .flex_none()
        .px(px(5.5))
        .py(px(1.5))
        .rounded_full()
        .bg(b.bg)
        .child(mono(8., FontWeight::SEMIBOLD, rgb(b.fg)).child(b.label))
}

/// A header button, sized like the tracker's "Log".
fn header_button(id: &'static str, icon_path: &'static str, label: &'static str, dark: bool) -> Stateful<Div> {
    let (bg, fg, glyph) = if dark { (t::INK, t::SURFACE, t::SURFACE) } else { (t::PANEL, t::INK, t::ACCENT) };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(11.))
        .py(px(6.))
        .rounded(px(8.))
        .bg(rgb(bg))
        .when(!dark, |d| d.border_1().border_color(ink(0x18)))
        .child(icon(icon_path, 11., glyph))
        .child(text(10.5, FontWeight::SEMIBOLD, rgb(fg)).child(label))
}

/// Mono small-caps label ("CAREER STORY · …").
fn eyebrow(label: &'static str, color: u32) -> Div {
    mono(9., FontWeight::SEMIBOLD, rgb(color)).child(label)
}

/// One story paragraph at the design's 1.6 line height; the caret, when here, in accent.
fn paragraph(line: StoryLine<'_>, color: u32) -> Div {
    let p = text(12., FontWeight::NORMAL, rgb(color)).line_height(relative(1.6));
    match line.caret {
        Some(at) => {
            let mut s = String::with_capacity(line.text.len() + CARET.len());
            s.push_str(&line.text[..at]);
            s.push_str(CARET);
            s.push_str(&line.text[at..]);
            let caret = HighlightStyle { color: Some(rgb(t::ACCENT).into()), ..Default::default() };
            p.child(StyledText::new(s).with_highlights([(at..at + CARET.len(), caret)]))
        }
        // An empty paragraph still takes a line.
        None if line.text.is_empty() => p.child(" "),
        None => p.child(SharedString::from(line.text.to_string())),
    }
}

fn block_row(b: &Block, cx: &mut Context<TrackerWindow>) -> Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .gap(px(12.))
        .px(px(2.))
        .py(px(9.))
        .border_b_1()
        .border_color(ink(0x10))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .child(dot(5., rgb(t::TEAL)))
                .child(
                    text(11., FontWeight::SEMIBOLD, rgb(t::INK))
                        .w(px(82.))
                        .flex_none()
                        .truncate()
                        .child(b.org.clone()),
                )
                .child(
                    text(11., FontWeight::NORMAL, rgb(t::INK_BODY))
                        .min_w_0()
                        .truncate()
                        .child(b.fact.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .child(mono(9., FontWeight::MEDIUM, rgb(t::TEAL_INK)).child(b.source.label()))
                // Wrong extraction: remove it so no tailored CV uses it (and re-imports skip it).
                .when_some(b.id, |d, id| {
                    d.child(
                        mono(9., FontWeight::MEDIUM, rgb(t::INK_3))
                            .id(("memory-remove-block", id as u64))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(t::RED)))
                            .on_click(cx.listener(move |this, _, _, cx| this.memory_remove(id, cx)))
                            .child("Remove"),
                    )
                }),
        )
}

/// One candidate: its text, what it is, and Accept / Reject.
fn review_row(idx: usize, item: &ReviewItem, nested: bool, cx: &mut Context<TrackerWindow>) -> Div {
    let accepted = item.accept;
    let pill = |id: &'static str, label: &'static str, on: bool, tone: u32| {
        let pill = div()
            .id((id, idx))
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .child(mono(9., FontWeight::SEMIBOLD, rgb(if on { t::SURFACE } else { t::INK_2 })).child(label));
        match item.skip {
            // The server would skip it: nothing to choose.
            Some(_) => pill.opacity(0.4),
            None => pill
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(tone)))
                .when(!on, |d| d.bg(ink(0x0c)).hover(|s| s.bg(ink(0x18)))),
        }
    };
    let role = item.kind == FactKind::Role;
    let detail = match (&item.org, &item.dates) {
        _ if !role => None,
        (Some(org), Some(dates)) => Some(format!("{org} · {dates}")),
        (Some(org), None) => Some(org.clone()),
        (None, Some(dates)) => Some(dates.clone()),
        (None, None) => None,
    };
    div()
        .flex()
        .justify_between()
        .items_center()
        .gap(px(12.))
        .py(px(7.))
        .pl(px(if nested { 22. } else { 2. }))
        .pr(px(2.))
        .border_b_1()
        .border_color(ink(0x10))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .child(dot(5., rgb(if accepted { t::TEAL } else { t::INK_3 })))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            text(11., if role { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, rgb(if accepted { t::INK_BODY } else { t::INK_3 }))
                                .when(!accepted, |d| d.line_through())
                                .child(item.text.clone()),
                        )
                        .children(detail.map(|d| text(9.5, FontWeight::NORMAL, rgb(t::INK_3)).truncate().child(d))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .children(item.skip.map(|s| mono(9., FontWeight::MEDIUM, rgb(t::AMBER)).child(s.label())))
                .child(pill("review-accept", "Accept", accepted, t::TEAL_INK).when(item.skip.is_none(), |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| this.memory_decide(idx, true, cx)))
                }))
                .child(pill("review-reject", "Reject", !accepted, t::RED).when(item.skip.is_none(), |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| this.memory_decide(idx, false, cx)))
                })),
        )
}

impl TrackerWindow {
    /// "Ready" once a base CV is indexed; until then the page asks to be set up.
    fn memory_badge(&self) -> Badge {
        if self.memory.cv.is_some() {
            Badge { label: "Ready".into(), bg: tint(t::ACCENT, 0x26), fg: t::ACCENT }
        } else {
            Badge { label: "Set up".into(), bg: ink(0x14), fg: t::INK_2 }
        }
    }

    fn app_nav_item(
        &self,
        id: &'static str,
        icon_path: &'static str,
        on: bool,
        badge_spec: Option<Badge>,
        go: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .justify_between()
            .items_center()
            .px(px(9.))
            .py(px(8.))
            .rounded(px(9.))
            .cursor_pointer()
            .when(on, |d| d.bg(tint(t::ACCENT, 0x1a)))
            .when(!on, |d| d.hover(|s| s.bg(ink(0x08))))
            .on_click(cx.listener(move |this, _, window, cx| go(this, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(icon_path, 13., if on { t::ACCENT } else { t::INK_2 }))
                    .child(if on {
                        text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(id)
                    } else {
                        text(11., FontWeight::NORMAL, rgb(t::INK_2)).child(id)
                    }),
            )
            .when_some(badge_spec, |d, b| d.child(badge(b)))
    }

    pub(super) fn app_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let count = |nav| self.model.count(nav);
        // Job Hunter and Tailor CV count what they open; nothing to count, no badge.
        let some = |n: usize, label: &str, tone: u32| {
            (n > 0).then(|| Badge { label: format!("{n} {label}"), bg: tint(tone, 0x14), fg: tone })
        };
        let tracker = self.page == Page::Tracker;
        let on = |nav: Nav| tracker && self.nav == nav;
        div()
            .w(px(200.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(14.))
            .bg(rgb(t::SIDEBAR))
            .border_r_1()
            .border_color(ink(0x14))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    // The native traffic lights sit on the left of this row.
                    .child(
                        div()
                            .h(px(17.))
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap(px(5.))
                            .child(img("brand/workcat.svg").w(px(14.96)).h(px(17.)).flex_none())
                            .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).child("WorkCat")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(self.app_nav_item(
                                "Tracker",
                                "icons/lucide/layers.svg",
                                tracker && Nav::ALL.contains(&self.nav),
                                Some(Badge {
                                    label: count(Nav::All).to_string(),
                                    bg: ink(0x14),
                                    fg: t::INK_2,
                                }),
                                |this, window, cx| this.show_tracker(Nav::All, window, cx),
                                cx,
                            ))
                            .child(self.app_nav_item(
                                "Career Memory",
                                "icons/lucide/book-open.svg",
                                self.page == Page::CareerMemory,
                                Some(self.memory_badge()),
                                |this, window, cx| this.set_page(Page::CareerMemory, window, cx),
                                cx,
                            ))
                            .child(self.app_nav_item(
                                "Job Hunter",
                                "icons/lucide/radar.svg",
                                self.page == Page::JobHunter,
                                some(self.hunter.queue.len().max(count(Nav::JobHunter)), "new", t::ACCENT),
                                |this, window, cx| this.set_page(Page::JobHunter, window, cx),
                                cx,
                            ))
                            .child(self.app_nav_item(
                                "Tailor CV",
                                "icons/lucide/sparkles.svg",
                                on(Nav::TailorCv),
                                some(count(Nav::TailorCv), "ready", t::INDIGO),
                                |this, window, cx| this.show_tracker(Nav::TailorCv, window, cx),
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    // The same footer on every page.
                    .child(self.facts_card())
                    .child(self.momentum_card())
                    .child(self.cfg_nav(cx)),
            )
    }

    /// The Career Memory page's promise above the momentum card.
    fn facts_card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(tint(t::TEAL, 0x12))
            .border_1()
            .border_color(tint(t::TEAL, 0x2e))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(icon("icons/lucide/shield-check.svg", 12., t::TEAL_INK))
                    .child(
                        text(10., FontWeight::SEMIBOLD, rgb(t::TEAL_INK))
                            .child("Never Invents Facts"),
                    ),
            )
            .child(
                text(9.5, FontWeight::NORMAL, rgb(t::INK_BODY))
                    .line_height(relative(1.35))
                    .child("Tailored CVs only use your base CV & story."),
            )
    }

    pub(super) fn memory_studio(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let note = self.memory_sync.note.as_ref().map(|(ok, msg)| {
            text(9.5, FontWeight::MEDIUM, rgb(if *ok { t::TEAL_INK } else { t::RED })).truncate().child(msg.clone())
        });
        let busy = self.memory_sync.busy;
        let actions = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .children(note)
            // Voice input is not built yet: the button is the design's, without an action.
            .child(header_button("memory-speak", "icons/lucide/mic.svg", "Speak", false))
            .child(
                header_button("memory-update-cv", "icons/lucide/upload.svg", if busy { "Indexing…" } else { "Update CV" }, true)
                    .when(!busy, |d| d.cursor_pointer())
                    .on_click(cx.listener(|this, _, _, cx| this.memory_update_cv(cx))),
            );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t::SURFACE))
            .child(page_header(
                "Career Memory",
                "Your Base CV + Career Story — WorkCat tailors every application strictly from this page.",
                actions,
            ))
            .child(
                div()
                    .id("memory-studio")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .p(px(20.))
                    .children(self.memory_sync.review.as_ref().map(|review| self.review_panel(review, cx)))
                    .child(self.cv_strip(cx))
                    .child(self.story_editor(window, cx))
                    .child(self.building_blocks(cx))
                    .child(self.preference_notes(window, cx)),
            )
    }

    /// The candidates a CV import found, each to accept or reject before anything is added.
    fn review_panel(&self, review: &ImportReview, cx: &mut Context<Self>) -> Div {
        let busy = self.memory_sync.busy;
        let total = review.items.len();
        let button = |id: &'static str, label: &'static str, primary: bool| {
            let b = div()
                .id(id)
                .px(px(11.))
                .py(px(6.))
                .rounded(px(8.))
                .when(busy, |d| d.opacity(0.5))
                .when(!busy, |d| d.cursor_pointer())
                .child(text(10.5, FontWeight::SEMIBOLD, rgb(if primary { t::SURFACE } else { t::INK })).child(label));
            if primary {
                b.bg(rgb(t::INK))
            } else {
                b.bg(rgb(t::PANEL)).border_1().border_color(ink(0x18))
            }
        };
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(2.))
            .p(px(14.))
            .rounded(px(11.))
            .bg(rgb(t::PANEL))
            .border_1()
            .border_color(tint(t::ACCENT, 0x40))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(12.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w_0()
                            .child(eyebrow("REVIEW WHAT WAS FOUND IN YOUR CV", t::ACCENT))
                            .child(
                                text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(format!(
                                    "{} · {} of {} will be added to Career Memory",
                                    review.file,
                                    review.accepted(),
                                    total
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                button("review-cancel", "Cancel", false)
                                    .on_click(cx.listener(|this, _, _, cx| this.memory_cancel_review(cx))),
                            )
                            .child(
                                button("review-accept-all", "Accept all", false)
                                    .on_click(cx.listener(|this, _, _, cx| this.memory_accept_all(cx))),
                            )
                            .child(
                                button("review-apply", if busy { "Applying…" } else { "Apply" }, true)
                                    .on_click(cx.listener(|this, _, _, cx| this.memory_apply_review(cx))),
                            ),
                    ),
            )
            .children(review.rows().into_iter().map(|row| match row {
                ReviewRow::Heading(label) => div().pt(px(10.)).pb(px(4.)).child(eyebrow(label, t::INK_3)),
                ReviewRow::Item { idx, nested } => review_row(idx, &review.items[idx], nested, cx),
            }))
    }

    fn cv_strip(&self, cx: &mut Context<Self>) -> Div {
        let strip = div()
            .flex()
            .flex_none()
            .justify_between()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(11.))
            .rounded(px(11.))
            .bg(rgb(t::PANEL))
            .border_1()
            .border_color(ink(0x12));
        let Some(cv) = &self.memory.cv else {
            return strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("icons/lucide/file-text.svg", 15., t::INK_3))
                    .child(text(11.5, FontWeight::MEDIUM, rgb(t::INK_2)).child("No base CV yet"))
                    .child(
                        text(10.5, FontWeight::NORMAL, rgb(t::INK_3))
                            .child("Update CV to index your roles and bullets"),
                    ),
            );
        };
        let tailored = self.model.count(Nav::TailorCv);
        strip
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("icons/lucide/file-text.svg", 15., t::TEAL_INK))
                    .child(
                        mono(11.5, FontWeight::BOLD, rgb(t::INK))
                            .min_w_0()
                            .truncate()
                            .child(cv.file.clone()),
                    )
                    .child(
                        text(10.5, FontWeight::MEDIUM, rgb(t::TEAL_INK))
                            .flex_none()
                            .child(format!("✓ {} roles · {} bullets indexed", cv.roles, cv.bullets)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(
                        text(10., FontWeight::MEDIUM, rgb(t::INK_2))
                            .id("memory-preview-cv")
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(t::INK)))
                            .on_click(cx.listener(|this, _, _, cx| this.memory_preview(cx)))
                            .child(if cv.file.to_ascii_lowercase().ends_with(".pdf") { "Preview PDF" } else { "Open CV" }),
                    )
                    .when(tailored > 0, |d| {
                        let plural = if tailored == 1 { "" } else { "s" };
                        d.child(text(10., FontWeight::MEDIUM, rgb(t::INK_2)).child("  ·  ")).child(
                            text(10., FontWeight::MEDIUM, rgb(t::INK_2))
                                .id("tailored-cvs")
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(t::INK)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_tracker(Nav::TailorCv, window, cx)
                                }))
                                .child(format!("{tailored} tailored CV{plural} ↗")),
                        )
                    }),
            )
    }

    fn story_editor(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.story_focus.is_focused(window);
        let text_now = &self.story.text;
        let body: Vec<Div> = if text_now.is_empty() && !focused {
            vec![text(12., FontWeight::NORMAL, rgb(t::INK_3)).line_height(relative(1.6)).child(
                "Tell WorkCat what your CV leaves out: side projects, impact, the context behind the numbers.",
            )]
        } else {
            story_lines(text_now, focused.then_some(self.story.cursor))
                .into_iter()
                .enumerate()
                .map(|(i, line)| paragraph(line, if i == 0 { t::INK } else { t::INK_BODY }))
                .collect()
        };
        div()
            .id("career-story")
            .flex()
            .flex_none()
            .cursor_text()
            .track_focus(&self.story_focus)
            .on_click(cx.listener(|this, _, window, cx| this.focus_story(window, cx)))
            .on_key_down(cx.listener(Self::type_story))
            .child(div().w(px(2.5)).flex_none().bg(rgb(t::ACCENT)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(8.))
                    .pt(px(4.))
                    .pb(px(14.))
                    .pl(px(16.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(eyebrow("CAREER STORY · CLICK ANYWHERE TO WRITE", t::ACCENT))
                            .child(mono(9., FontWeight::NORMAL, rgb(t::INK_3)).child(self.story_status())),
                    )
                    .children(body),
            )
    }

    /// The story's save state, beside "CAREER STORY".
    fn story_status(&self) -> &'static str {
        if self.memory.demo {
            return "Auto-saved";
        }
        if !self.memory_saves() {
            return "Not saved — no server";
        }
        match self.memory_sync.save {
            StorySave::Saved => "Auto-saved",
            StorySave::Pending => "Editing…",
            StorySave::Saving => "Saving…",
            StorySave::Failed => "Not saved",
        }
    }

    /// The notes the agent learned from your choices. Pending ones wait for your verdict;
    /// approved ones steer scoring and drafting as preferences, never as CV facts.
    fn preference_notes(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let m = &self.memory;
        let pending = m.notes.iter().filter(|n| !n.approved).count();
        let ready = m.new_signals > 0 && !m.demo;
        let head = div()
            .flex()
            .justify_between()
            .items_center()
            .pb(px(6.))
            .child(mono(9., FontWeight::SEMIBOLD, rgb(t::INK_3)).child(if pending > 0 {
                format!("WHAT WORKCAT LEARNED · {pending} TO REVIEW")
            } else {
                "WHAT WORKCAT LEARNED".to_string()
            }))
            .child(if m.new_signals == 0 {
                mono(9., FontWeight::NORMAL, rgb(t::INK_3)).child("Learns from your skips, edits and replies")
            } else {
                mono(9., FontWeight::MEDIUM, rgb(t::ACCENT)).child(format!(
                    "{} new choice{} to learn from",
                    m.new_signals,
                    if m.new_signals == 1 { "" } else { "s" }
                ))
            });
        let learn = ready.then(|| {
            link("memory-learn", "Learn now →", t::ACCENT).on_click(cx.listener(|this, _, _, cx| this.memory_learn(cx)))
        });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(2.))
            .child(head)
            .children(m.notes.iter().enumerate().map(|(i, n)| self.note_row(n, i, window, cx)))
            .when(m.notes.is_empty(), |d| {
                d.child(
                    text(11., FontWeight::NORMAL, rgb(t::INK_3)).py(px(9.)).child(
                        "Skip a job with a reason, or rewrite a drafted answer: WorkCat proposes a short note, and only the ones you approve are used.",
                    ),
                )
            })
            .children(learn.map(|l| div().flex().justify_end().pt(px(6.)).child(l)))
    }

    fn note_row(&self, n: &Note, row: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = n.id.clone();
        let editing = self.note_edit.as_ref().is_some_and(|(e, _)| Some(e) == id.as_ref());
        let verdict = |label: &'static str, color: u32, key: &'static str, approve: Option<bool>, cx: &mut Context<Self>| {
            let id = id.clone();
            mono(9., FontWeight::MEDIUM, rgb(color))
                .id((key, row))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(t::INK)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let Some(id) = id.clone() else {
                        this.memory_say(false, super::memory::MEMORY_DEMO_NOTE);
                        return cx.notify();
                    };
                    match approve {
                        Some(yes) => this.memory_note_decide(id, yes, cx),
                        None if key == "memory-note-edit" => this.memory_note_edit(id, window, cx),
                        None => this.memory_note_delete(id, cx),
                    }
                }))
                .child(label)
        };
        let actions = if n.approved {
            div()
                .flex()
                .flex_none()
                .gap(px(10.))
                .child(verdict("Edit", t::INK_3, "memory-note-edit", None, cx))
                .child(verdict("Delete", t::INK_3, "memory-note-delete", None, cx))
        } else {
            div()
                .flex()
                .flex_none()
                .gap(px(10.))
                .child(verdict("Approve", t::TEAL_INK, "memory-note-approve", Some(true), cx))
                .child(verdict("Edit", t::INK_3, "memory-note-edit", None, cx))
                .child(verdict("Reject", t::INK_3, "memory-note-reject", Some(false), cx))
        };
        let body = match &self.note_edit {
            Some((_, edit)) if editing => {
                let focused = self.note_focus.is_focused(window);
                let (shown, col) = crate::text_field::single_line_window(&edit.text, edit.cursor, 80);
                let chars: Vec<char> = shown.chars().collect();
                let at = col.min(chars.len());
                let (before, after): (String, String) = (chars[..at].iter().collect(), chars[at..].iter().collect());
                div()
                    .id("memory-note-input")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .bg(rgb(t::PANEL))
                    .border_1()
                    .border_color(if focused { tint(t::ACCENT, 0x66) } else { ink(0x18) })
                    .cursor_text()
                    .track_focus(&self.note_focus)
                    .on_key_down(cx.listener(Self::type_note))
                    .child(
                        text(11., FontWeight::NORMAL, rgb(t::INK))
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .child(before)
                            .when(focused, |d| d.child(div().w(px(1.5)).h(px(13.)).flex_none().bg(rgb(t::ACCENT))))
                            .child(after),
                    )
                    .into_any_element()
            }
            _ => div().flex_1().min_w_0().child(text(11., FontWeight::NORMAL, rgb(t::INK_BODY)).child(n.text.clone())).into_any_element(),
        };
        let (badge_label, badge_color) = if n.approved { ("In use", t::TEAL_INK) } else { ("Pending", t::AMBER) };
        div()
            .flex()
            .justify_between()
            .items_center()
            .gap(px(12.))
            .px(px(2.))
            .py(px(9.))
            .border_b_1()
            .border_color(ink(0x10))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .child(dot(5., rgb(badge_color)))
                    .child(mono(9., FontWeight::MEDIUM, rgb(badge_color)).w(px(44.)).flex_none().child(badge_label))
                    .child(body),
            )
            .child(if editing {
                div()
                    .flex()
                    .flex_none()
                    .gap(px(10.))
                    .child(link("memory-note-save", "Save", t::ACCENT).on_click(cx.listener(|this, _, window, cx| this.memory_note_save(window, cx))))
                    .child(link("memory-note-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.memory_note_cancel(window, cx))))
            } else {
                actions
            })
    }

    fn building_blocks(&self, cx: &mut Context<Self>) -> Div {
        let blocks = &self.memory.blocks;
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pb(px(6.))
                    .child(eyebrow("VERIFIED BUILDING BLOCKS AVAILABLE FOR CV TAILORING", t::INK_3))
                    .when(!blocks.is_empty(), |d| {
                        d.child(eyebrow("All grounded · 0 invented", t::TEAL_INK))
                    }),
            )
            .when(blocks.is_empty(), |d| {
                d.child(
                    text(11., FontWeight::NORMAL, rgb(t::INK_3))
                        .py(px(9.))
                        .child("Building blocks appear once your base CV is indexed."),
                )
            })
            .children(blocks.iter().map(|b| block_row(b, cx)))
    }
}
