//! Paints the Job Hunter page's workspace (header, queue, detail), the Add Job URL modal and
//! the sidebar's goals pill, at the sizes of the pen.dev "Job Hunter Option 2 v2" frames.

use super::hunter::{age, ago, ats_of, guess_role, id_of, parse_ts, status_line, HuntField, Tone};
use super::hunter_rules::{close_button, rules_count};
use super::hunter_watch::HuntView;
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, text};
use super::TrackerWindow;
use crate::text_field::{single_line_window, TextEdit};
use chrono::Utc;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, SharedString, Stateful, Window};
use serde_json::Value;

/// The queue column's warm tint, between the sidebar and the workspace.
const QUEUE_BG: u32 = 0xfaf5eb;

pub(super) fn tone(tn: Tone) -> u32 {
    match tn {
        Tone::Accent => t::ACCENT,
        Tone::Good => t::TEAL_INK,
        Tone::Muted => t::INK_3,
    }
}

/// Mono pill: `fg` text on a tint of `tint_of`.
pub(super) fn chip(label: impl Into<SharedString>, fg: u32, tint_of: u32, size: f32) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .py(px(2.5))
        .rounded_full()
        .bg(tint(tint_of, 0x14))
        .child(mono(size, FontWeight::SEMIBOLD, rgb(fg)).child(label.into()))
}

/// Round button: `bg` fill with `fg` text, optional leading icon.
pub(super) fn pill(id: &'static str, glyph: Option<&'static str>, label: impl Into<SharedString>, bg: u32, fg: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(15.))
        .py(px(7.))
        .rounded_full()
        .bg(rgb(bg))
        .cursor_pointer()
        .when_some(glyph, |d, g| d.child(icon(g, 11., fg)))
        .child(text(10., FontWeight::SEMIBOLD, rgb(fg)).child(label.into()))
}

/// The accent action; dimmed and inert when `on` is false.
pub(super) fn primary(id: &'static str, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    pill(id, None, label, t::ACCENT, t::SURFACE).when(!on, |d| d.opacity(0.45).cursor_default())
}

/// The quiet action: panel fill and a hairline.
pub(super) fn plain(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    pill(id, None, label, t::PANEL, t::INK).px(px(13.)).border_1().border_color(ink(0x1a))
}

pub(super) fn link(id: &'static str, label: impl Into<SharedString>, color: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .cursor_pointer()
        .child(text(10.5, FontWeight::MEDIUM, rgb(color)).child(label.into()))
}

/// A one-line field drawn like the tracker's search: text, caret in accent, placeholder.
fn line_field(edit: &TextEdit, focused: bool, placeholder: &str, cols: usize, size: f32, mono_text: bool) -> Div {
    let base = |color| if mono_text { mono(size, FontWeight::MEDIUM, rgb(color)) } else { text(size, FontWeight::NORMAL, rgb(color)) };
    if edit.text.is_empty() && !focused {
        return text(size, FontWeight::NORMAL, rgb(t::INK_3)).child(placeholder.to_string());
    }
    let (shown, col) = single_line_window(&edit.text, edit.cursor, cols);
    let chars: Vec<char> = shown.chars().collect();
    let at = col.min(chars.len());
    let (before, after): (String, String) = (chars[..at].iter().collect(), chars[at..].iter().collect());
    base(t::INK)
        .flex()
        .items_center()
        .whitespace_nowrap()
        .child(before)
        .when(focused, |d| d.child(div().w(px(1.5)).h(px(13.)).flex_none().bg(rgb(t::ACCENT))))
        .child(after)
}

impl TrackerWindow {
    /// One of the page's text fields; Enter submits it, Esc backs out (see `hunt_type`).
    pub(super) fn hunt_input(&self, field: HuntField, placeholder: &str, cols: usize, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let h = &self.hunter;
        let empty = TextEdit::new(false, 0);
        let (id, edit) = match field {
            HuntField::Answer => ("hunt-answer", &h.answer),
            HuntField::Url => ("hunt-url", h.add.as_ref().map_or(&empty, |(u, _)| u)),
            HuntField::Note => ("hunt-note", h.add.as_ref().map_or(&empty, |(_, n)| n)),
            HuntField::Tag => ("hunt-tag", h.rules.as_ref().and_then(|r| r.tag.as_ref()).unwrap_or(&empty)),
            HuntField::WatchUrl => ("hunt-watch-url", h.watch_modal.as_ref().map_or(&empty, |m| &m.url)),
            HuntField::WatchTag => ("hunt-watch-tag", h.watch_modal.as_ref().and_then(|m| m.tag.as_ref()).unwrap_or(&empty)),
        };
        let handle = h.focus_of(field);
        let focused = handle.is_focused(window);
        let target = handle.clone();
        let (size, is_mono) = if matches!(field, HuntField::Url | HuntField::WatchUrl) { (10., true) } else { (10., false) };
        let edit = edit.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(8.))
            .overflow_hidden()
            .cursor_text()
            .track_focus(handle)
            .on_click(cx.listener(move |_, _, window, cx| {
                window.focus(&target);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| this.hunt_type(field, e, window, cx)))
            .child(div().flex_1().min_w_0().overflow_hidden().child(line_field(&edit, focused, placeholder, cols, size, is_mono)))
            .map(|d| {
                // The answer and URL lines sit inside boxes their callers draw.
                if matches!(field, HuntField::Answer | HuntField::Url | HuntField::WatchUrl) {
                    d
                } else {
                    d.px(px(12.)).py(px(9.)).rounded(px(8.)).bg(rgb(t::PANEL)).border_1().border_color(if focused { tint(t::ACCENT, 0x66) } else { ink(0x16) })
                }
            })
    }

    fn hunt_header(&self, cx: &mut Context<Self>) -> Div {
        let note = self.hunter.note.as_ref().map(|(ok, msg)| {
            text(9.5, FontWeight::MEDIUM, rgb(if *ok { t::TEAL_INK } else { t::RED })).truncate().child(msg.clone())
        });
        let synced = self.hunter.synced_at.map_or("Sync".to_string(), |at| ago(at, Utc::now()));
        div()
            .h(px(54.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(24.))
            .border_b_1()
            .border_color(ink(0x14))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).flex_none().child("Job Hunter"))
                    .child(self.hunt_view_switch(cx))
                    .children((self.hunter.view == HuntView::Matches).then(|| {
                        div()
                            .id("hunt-guardrail")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(9.))
                            .py(px(3.))
                            .rounded_full()
                            .bg(tint(t::TEAL, 0x14))
                            .border_1()
                            .border_color(tint(t::TEAL, 0x2e))
                            .cursor_pointer()
                            .hover(|s| s.bg(tint(t::TEAL, 0x22)))
                            .child(icon("icons/lucide/shield-check.svg", 10., t::TEAL_INK))
                            .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child("Manual Approval · Agent Settings →"))
                            .on_click(cx.listener(|this, _, window, cx| this.cfg_show(super::agent::CfgTab::General, window, cx)))
                    }))
                    .child(
                        div()
                            .id("hunt-sync")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(6.))
                            .py(px(3.))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(ink(0x08)))
                            .child(icon("icons/lucide/refresh-cw.svg", 10., t::INK_3))
                            .child(mono(8.5, FontWeight::MEDIUM, rgb(t::INK_3)).child(synced))
                            .on_click(cx.listener(|this, _, _, cx| this.hunt_sweep(cx))),
                    )
                    .child(div().flex_1().min_w_0().children(note)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        pill("hunt-rules", Some("icons/lucide/sliders-horizontal.svg"), format!("Rules ({})", rules_count(&self.hunter.prefs)), t::PANEL, t::INK)
                            .gap(px(5.))
                            .px(px(12.))
                            .py(px(6.))
                            .border_1()
                            .border_color(ink(0x18))
                            .on_click(cx.listener(|this, _, _, cx| this.hunt_open_rules(cx))),
                    )
                    .child(
                        match self.hunter.view {
                            HuntView::Matches => pill("hunt-add", Some("icons/plus.svg"), "Add Job URL", t::INK, t::SURFACE)
                                .on_click(cx.listener(|this, _, window, cx| this.hunt_open_add(window, cx))),
                            HuntView::Watchlist => pill("hunt-watch", Some("icons/plus.svg"), "Watch Company", t::INK, t::SURFACE)
                                .on_click(cx.listener(|this, _, window, cx| this.hunt_open_watch(None, window, cx))),
                        }
                        .gap(px(5.))
                        .px(px(12.))
                        .py(px(6.)),
                    ),
            )
    }

    fn hunt_card(&self, app: &Value, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = id_of(app);
        let on = self.hunter.selected.as_deref() == Some(id.as_str());
        let (line, tn) = status_line(app["status"].as_str().unwrap_or(""), self.hunter.questions.get(&id).copied().unwrap_or(0));
        let score = app["score"].as_u64().map_or("—".to_string(), |s| format!("{s}%"));
        let meta: Vec<String> = [
            app["location"].as_str().map(str::to_string),
            app["compensation"].is_object().then(|| super::hunter::comp_label(&app["compensation"])).flatten(),
            app["updated_at"].as_str().and_then(parse_ts).map(|at| age(at, Utc::now())),
        ]
        .into_iter()
        .flatten()
        .collect();
        div()
            .id(SharedString::from(format!("hunt-card-{id}")))
            .flex()
            .flex_col()
            .gap(px(3.))
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .cursor_pointer()
            .map(|d| {
                if on {
                    d.bg(rgb(t::SURFACE)).border_color(tint(t::ACCENT, 0x59))
                } else {
                    d.border_color(rgb(QUEUE_BG)).hover(|s| s.bg(ink(0x06)))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.hunt_select(id.clone(), cx)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(text(11.5, FontWeight::SEMIBOLD, rgb(if on { t::ACCENT } else { t::INK })).child(app["company"].as_str().unwrap_or("?").to_string()))
                    .child(mono(9.5, FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child(score)),
            )
            .child(text(11., if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }, rgb(t::INK)).truncate().child(app["role"].as_str().unwrap_or("?").to_string()))
            .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(if meta.is_empty() { "Location not listed".into() } else { meta.join(" · ") }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .pt(px(3.))
                    .child(dot(5., rgb(tone(tn))))
                    .child(mono(8.5, FontWeight::SEMIBOLD, rgb(tone(tn))).truncate().child(line)),
            )
    }

    fn hunt_queue(&self, cx: &mut Context<Self>) -> Div {
        let cards: Vec<_> = self.hunter.queue.iter().map(|a| self.hunt_card(a, cx)).collect();
        let empty = cards.is_empty().then(|| {
            text(10., FontWeight::NORMAL, rgb(t::INK_3)).pt(px(6.)).child("No matches yet. Add a job URL, or sweep your sources.")
        });
        let skipped = &self.hunter.skipped;
        let log = (!skipped.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pt(px(11.))
                .px(px(4.))
                .pb(px(2.))
                .border_t_1()
                .border_color(ink(0x14))
                .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(format!("AUTO-SKIPPED TODAY · {}", skipped.len())))
                .children(skipped.iter().take(3).map(|(company, why)| {
                    text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(if why.is_empty() { format!("✕ {company}") } else { format!("✕ {company} · {why}") })
                }))
        });
        div()
            .w(px(286.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .px(px(14.))
            .py(px(16.))
            .bg(rgb(QUEUE_BG))
            .border_r_1()
            .border_color(ink(0x14))
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px(px(4.))
                            .pb(px(6.))
                            .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(format!("QUEUE · {} MATCHES", self.hunter.queue.len())))
                            .child(div().px(px(5.)).py(px(2.)).rounded(px(4.)).bg(ink(0x0f)).child(mono(8., FontWeight::SEMIBOLD, rgb(t::INK_2)).child("J / K"))),
                    )
                    .children(cards)
                    .children(empty),
            )
            .children(log)
    }

    /// The page's workspace column: header over queue + detail.
    pub(super) fn hunt_workspace(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.hunt_header(cx))
            .when(self.hunter.view == HuntView::Watchlist, |d| d.child(self.hunt_watchlist(cx)))
            .when(self.hunter.view == HuntView::Matches, |d| d.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.hunt_queue(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .pt(px(18.))
                            .px(px(28.))
                            .pb(px(16.))
                            .overflow_hidden()
                            .child(self.hunt_detail(window, cx)),
                    ),
            ))
    }

    /// The sidebar's compact goals line on this page: "Daily 2/3 · Wk 11/15".
    pub(super) fn hunt_goals_pill(&self) -> Div {
        let m = &self.model.momentum;
        div()
            .flex()
            .justify_between()
            .items_center()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(9.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(ink(0x12))
            .child(mono(9.5, FontWeight::SEMIBOLD, rgb(t::INDIGO)).child(format!("Daily {}/{}", m.daily.done, m.daily.goal)))
            .child(mono(9.5, FontWeight::SEMIBOLD, rgb(t::TEAL)).child(format!("Wk {}/{}", m.weekly.done, m.weekly.goal)))
    }

    /// The Add Job URL modal over the whole window.
    pub(super) fn hunt_modal(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let (url, _) = self.hunter.add.as_ref()?;
        let url = url.text.trim().to_string();
        let valid = url.starts_with("https://") || url.starts_with("http://");
        let ats = ats_of(&url);
        let form = if ats == "Career page" { "the application form".to_string() } else { format!("the {ats} form") };
        let preview = valid.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(13.))
                .py(px(11.))
                .rounded(px(10.))
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x14))
                .child(icon("icons/lucide/circle-check.svg", 14., t::TEAL_INK))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).truncate().child(guess_role(&url).unwrap_or_else(|| super::hunter::url_label(&url).to_string())))
                        .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(format!("{ats} detected  ·  WorkCat reads the full post next"))),
                )
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(ink(0x29))
                .child(
                    div()
                        .w(px(528.))
                        .flex()
                        .flex_col()
                        .gap(px(15.))
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(18.))
                        .rounded(px(14.))
                        .bg(rgb(t::SURFACE))
                        .border_1()
                        .border_color(ink(0x24))
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).child("Add a Job URL"))
                                        .child(text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).child("Paste any company page, Greenhouse, Lever, Ashby, or referral link.")),
                                )
                                .child(close_button("hunt-close").on_click(cx.listener(|this, _, window, cx| this.hunt_close_add(window, cx)))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(13.))
                                .py(px(11.))
                                .rounded(px(10.))
                                .bg(rgb(t::SURFACE))
                                .border_1()
                                .border_color(tint(t::ACCENT, 0x99))
                                .child(icon("icons/lucide/link-2.svg", 13., t::ACCENT))
                                .child(self.hunt_input(HuntField::Url, "https://…", 56, window, cx).flex_1().min_w_0())
                                .child(div().flex_none().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(rgb(t::PANEL)).child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_2)).child("⌘V"))),
                        )
                        .children(preview)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child("REFERRAL OR NOTE (OPTIONAL)"))
                                .child(self.hunt_input(HuntField::Note, "Referred by… — what should the agent emphasize?", 70, window, cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(11.))
                                .py(px(8.))
                                .rounded(px(8.))
                                .bg(tint(t::TEAL, 0x10))
                                .child(icon("icons/lucide/shield-check.svg", 12., t::TEAL_INK))
                                .child(text(9.5, FontWeight::MEDIUM, rgb(t::TEAL_INK)).flex_1().min_w_0().child(format!("Builds a Fit Brief + pre-fills {form}, then pauses for your approval."))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(ink(0x14))
                                .child(link("hunt-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.hunt_close_add(window, cx))))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(plain("hunt-brief-only", "Fit Brief Only").on_click(cx.listener(|this, _, window, cx| this.hunt_submit_url(false, window, cx))))
                                        .child(primary("hunt-analyze", "Analyze & Pre-Fill →", valid && !self.hunter.busy).on_click(cx.listener(|this, _, window, cx| this.hunt_submit_url(true, window, cx)))),
                                ),
                        ),
                ),
        )
    }
}
