//! The Job Hunter detail pane: 1. Fit Brief, 2. Review & Apply (with the tailored CV, see
//! `cv`), the submit-in-browser step and the submitted receipt. Fields only the design
//! fixture carries (`tags`, `gap`, `follow_up`) render when present; live data has none.

use super::cv::{cv_card, cv_summary, Say};
use super::hunter::{
    ago, comp_label, filled, first_question, id_of, parse_ts, proof, question_count, status_line, url_label, HuntField,
    HuntTab, FIELDS_SHOWN,
};
use super::hunter_view::{chip, link, pill, plain, primary};
use super::model::Nav;
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, text};
use super::TrackerWindow;
use chrono::Utc;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, SharedString, Stateful, Window};
use serde_json::Value;

fn str_of<'a>(d: &'a Value, k: &str) -> &'a str {
    d[k].as_str().unwrap_or("")
}

fn eyebrow(label: impl Into<SharedString>, color: u32) -> Div {
    mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label.into())
}

fn check(size: f32) -> gpui::Svg {
    icon("icons/lucide/check.svg", size, t::TEAL_INK)
}

/// Above the footer; scrolls so the footer's actions stay on screen.
fn body(id: &'static str) -> Stateful<Div> {
    div().id(id).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(13.)).pt(px(13.))
}

fn footer() -> Div {
    div().flex_none().flex().items_center().justify_between().pt(px(12.)).border_t_1().border_color(ink(0x14))
}

/// "Remote (US)  ·  $195k  ·  H-1B Sponsor  ·  Design Systems".
fn role_meta(d: &Value) -> String {
    let mut parts: Vec<String> = vec![d["location"].as_str().unwrap_or("Location not listed").to_string()];
    parts.extend(comp_label(&d["compensation"]));
    parts.extend(d["tags"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)));
    parts.join("  ·  ")
}

impl TrackerWindow {
    pub(super) fn hunt_detail(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(d) = self.hunter.detail.clone() else {
            let msg = if self.hunter.selected.is_some() { "Loading…" } else { "Pick a match from the queue." };
            return text(10.5, FontWeight::NORMAL, rgb(t::INK_3)).child(msg);
        };
        let status = str_of(&d, "status");
        let page = div().flex_1().min_h_0().flex().flex_col();
        if matches!(status, "submitted" | "unconfirmed") {
            return page.child(self.hunt_receipt(&d, cx));
        }
        let pane = if status == "submitting" {
            self.hunt_submitting(&d, cx)
        } else {
            match self.hunter.tab {
                HuntTab::Brief => self.hunt_brief(&d, window, cx),
                HuntTab::Review => self.hunt_review(&d, window, cx),
            }
        };
        page.child(self.hunt_heading(&d, cx)).child(pane)
    }

    fn hunt_heading(&self, d: &Value, cx: &mut Context<Self>) -> Div {
        let questions = question_count(d);
        let tab = |id: &'static str, label: &'static str, which: HuntTab| {
            let on = self.hunter.tab == which;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .pt(px(2.))
                .pb(px(8.))
                .border_b_2()
                .border_color(if on { rgb(t::ACCENT).into() } else { tint(t::ACCENT, 0) })
                .cursor_pointer()
                .child(text(11., if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, rgb(if on { t::INK } else { t::INK_3 })).child(label))
                .on_click(cx.listener(move |this, _, _, cx| this.hunt_tab(which, cx)))
        };
        let badge = (questions > 0).then(|| {
            div()
                .px(px(6.))
                .py(px(1.5))
                .rounded_full()
                .bg(tint(t::ACCENT, 0x1f))
                .child(mono(8., FontWeight::SEMIBOLD, rgb(t::ACCENT)).child(if questions == 1 { "1 question".into() } else { format!("{questions} questions") }))
        });
        let mut kicker = vec![str_of(d, "company").to_uppercase(), url_label(str_of(d, "url")).to_string()];
        kicker.extend(d["updated_at"].as_str().and_then(parse_ts).map(|at| ago(at, Utc::now())));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(13.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(mono(9., FontWeight::SEMIBOLD, rgb(t::ACCENT)).truncate().child(kicker.join("  ·  ")))
                            .children(d["score"].as_u64().map(|s| chip(format!("{s}% Career Memory Fit"), t::TEAL_INK, t::TEAL, 8.5))),
                    )
                    .child(text(19., FontWeight::SEMIBOLD, rgb(t::INK)).child(str_of(d, "title").to_string()))
                    .child(text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(role_meta(d))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .border_b_1()
                    .border_color(ink(0x14))
                    .child(tab("hunt-tab-brief", "1. Fit Brief", HuntTab::Brief))
                    .child(tab("hunt-tab-review", "2. Review & Apply", HuntTab::Review).children(badge)),
            )
    }

    fn hunt_brief(&self, d: &Value, window: &Window, cx: &mut Context<Self>) -> Div {
        let proofs: Vec<_> = d["reasons"].as_array().into_iter().flatten().filter_map(proof).collect();
        let rows: Vec<Div> = proofs
            .iter()
            .map(|(title, rest, source)| {
                div()
                    .flex()
                    .justify_between()
                    .gap(px(10.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(ink(0x0f))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(px(8.))
                            .child(div().pt(px(1.)).child(check(12.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .children(title.clone().map(|h| text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(h)))
                                    .child(text(10., FontWeight::NORMAL, rgb(t::INK_BODY)).child(rest.clone())),
                            ),
                    )
                    .children(source.clone().map(|s| mono(8.5, FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).flex_none().child(s)))
            })
            .collect();
        let empty = rows.is_empty().then(|| text(10., FontWeight::NORMAL, rgb(t::INK_3)).child("Not scored yet — WorkCat is reading the job post."));
        let gap = d["gap"].as_str().map(|g| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(9.))
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x12))
                .child(eyebrow("ONE HONEST GAP · NEVER INVENTED", t::INK_3))
                .child(text(10., FontWeight::NORMAL, rgb(t::INK_BODY)).child(g.to_string()))
        });
        let (done, total) = filled(d);
        let questions = question_count(d);
        let cv = if d["cv"].is_object() { "tailored CV & " } else { "" };
        let strip = (total > 0).then(|| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(9.))
                .bg(tint(t::TEAL, 0x10))
                .border_1()
                .border_color(tint(t::TEAL, 0x2e))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon("icons/lucide/sparkles.svg", 12., t::TEAL_INK))
                        .child(text(10., FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child(format!("Agent prepared {cv}{done}/{total} ATS fields"))),
                )
                .children((questions > 0).then(|| eyebrow(format!("{questions} question{} paused for you", if questions == 1 { "" } else { "s" }), t::ACCENT)))
        });
        let next = match str_of(d, "status") {
            _ if total > 0 => primary("hunt-next", "Review & Apply →", true).on_click(cx.listener(|this, _, _, cx| this.hunt_tab(HuntTab::Review, cx))),
            "evaluated" | "shortlisted" | "needs_review" => {
                primary("hunt-next", "Prepare with Agent →", !self.hunter.busy).on_click(cx.listener(|this, _, _, cx| this.hunt_prepare(cx)))
            }
            "preparing" => primary("hunt-next", "Agent drafting…", false),
            _ => primary("hunt-next", "Reading job post…", false),
        };
        let url = str_of(d, "url").to_string();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                body("hunt-brief-body")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .child(eyebrow("WHY YOU FIT · FROM YOUR CAREER MEMORY", t::TEAL_INK))
                                    .child(mono(8.5, FontWeight::MEDIUM, rgb(t::INK_3)).child(format!("{} verified proofs", proofs.len()))),
                            )
                            .children(rows)
                            .children(empty),
                    )
                    .children(gap)
                    .children(strip),
            )
            .child(
                footer()
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(14.))
                            .children(if self.hunter.skip.is_some() {
                                vec![self.hunt_skip_why(window, cx).into_any_element()]
                            } else {
                                vec![
                                    link("hunt-skip", "Not for me", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.hunt_ask_why(window, cx))).into_any_element(),
                                    link("hunt-jd", "Open original JD →", t::INK_2).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))).into_any_element(),
                                ]
                            }),
                    )
                    // While asking why, the field takes the row; Enter skips and Esc cancels.
                    .children(self.hunter.skip.is_none().then(|| {
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .child(plain("hunt-save", "Save to Tracker").on_click(cx.listener(|this, _, window, cx| this.hunt_save_to_tracker(window, cx))))
                            .child(next)
                    })),
            )
    }

    /// "Not for me" asking why: an optional reason the agent learns from, then Skip.
    fn hunt_skip_why(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.hunter.focus_of(HuntField::Reason).is_focused(window);
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(rgb(t::PANEL))
                    .border_1()
                    .border_color(if focused { tint(t::ACCENT, 0x66) } else { ink(0x18) })
                    .child(self.hunt_input(HuntField::Reason, "Why not? (optional, helps WorkCat learn)", 60, window, cx)),
            )
            .child(link("hunt-skip-go", "Skip", t::ACCENT).on_click(cx.listener(|this, _, window, cx| this.hunt_skip(window, cx))))
            .child(link("hunt-skip-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.hunt_cancel_skip(window, cx))))
    }

    fn hunt_review(&self, d: &Value, window: &Window, cx: &mut Context<Self>) -> Div {
        let fields: Vec<&Value> = d["package"].as_array().into_iter().flatten().collect();
        let value = |f: &Value| f["value"].as_str().filter(|v| !v.trim().is_empty()).map(str::to_string);
        let verified = fields.iter().filter(|f| value(f).is_some()).count();
        // Unanswered fields are the paused questions below; "Inspect all" lists them too.
        let listed: Vec<Div> = fields
            .iter()
            .filter(|f| self.hunter.inspect_all || value(f).is_some())
            .take(if self.hunter.inspect_all { usize::MAX } else { FIELDS_SHOWN })
            .map(|f| {
                let v = value(f);
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .pt(px(5.))
                    .pb(px(7.))
                    .border_b_1()
                    .border_color(ink(0x10))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(text(10., FontWeight::SEMIBOLD, rgb(t::INK)).w(px(112.)).flex_none().child(f["label"].as_str().unwrap_or("?").to_string()))
                            .child(text(10., FontWeight::NORMAL, rgb(if v.is_some() { t::INK_BODY } else { t::INK_3 })).flex_1().min_w_0().truncate().child(v.clone().unwrap_or_else(|| "Needs you".into()))),
                    )
                    .when(v.is_some(), |r| r.child(check(12.)))
            })
            .collect();
        let empty = fields.is_empty().then(|| text(10., FontWeight::NORMAL, rgb(t::INK_3)).child("No draft yet. Prepare with Agent from the Fit Brief."));
        let inspect = (fields.len() > FIELDS_SHOWN).then(|| {
            div()
                .id("hunt-inspect")
                .cursor_pointer()
                .child(mono(8.5, FontWeight::MEDIUM, rgb(t::INK_3)).child(if self.hunter.inspect_all { "Show fewer ↑".to_string() } else { format!("Inspect all {verified} →") }))
                .on_click(cx.listener(|this, _, _, cx| this.hunt_toggle_inspect(cx)))
        });
        let (app, file) = (id_of(d), d["cv"]["file"].as_str().unwrap_or("CV.pdf").to_string());
        let cv = cv_card(d, cx.listener(move |this, _, _, cx| this.cv_download(app.clone(), file.clone(), Say::Hunter, cx)));
        let question = first_question(d).map(|q| self.hunt_question(q, str_of(d, "company"), window, cx));
        let ready = !fields.is_empty()
            && question_count(d) == 0
            && matches!(str_of(d, "status"), "awaiting_approval" | "prepared" | "ready_to_submit")
            && !self.hunter.busy;
        let url = str_of(d, "url").to_string();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                body("hunt-review-body")
                    .children(cv)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .child(eyebrow(format!("PRE-FILLED ATS FORM · {verified}/{verified} VERIFIED FROM MEMORY"), t::TEAL_INK))
                                    .children(inspect),
                            )
                            .children(listed)
                            .children(empty),
                    )
                    .children(question),
            )
            .child(
                footer()
                    .child(link("hunt-ats", "Open ATS in Browser →", t::INK_2).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(mono(8.5, FontWeight::NORMAL, rgb(t::INK_3)).child("Auto-logs to Tracker"))
                            .child(
                                pill("hunt-submit", Some("icons/lucide/send.svg"), "Confirm & Submit via Agent", t::ACCENT, t::SURFACE)
                                    .px(px(16.))
                                    .py(px(8.))
                                    .when(!ready, |b| b.opacity(0.45).cursor_default())
                                    .when(ready, |b| b.on_click(cx.listener(|this, _, _, cx| this.hunt_confirm(cx)))),
                            ),
                    ),
            )
    }

    fn hunt_question(&self, q: &Value, company: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let hint = match q["proposed"].as_str() {
            Some(p) => format!("From your Career Memory: “{p}” — press Enter to accept, or type your own."),
            None => "Not in your Career Memory — WorkCat paused here instead of fabricating a story.".into(),
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(7.))
            .px(px(14.))
            .py(px(11.))
            .rounded(px(10.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(tint(t::ACCENT, 0x66))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().flex().items_center().gap(px(6.)).child(dot(5., rgb(t::ACCENT))).child(eyebrow("NEEDS YOUR ANSWER · AGENT PAUSED", t::ACCENT)))
                    .child(mono(8.5, FontWeight::NORMAL, rgb(t::INK_3)).child(format!("Required by {company} ATS"))),
            )
            .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).child(format!("“{}”", q["question"].as_str().unwrap_or("?"))))
            .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(hint))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .px(px(11.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .bg(rgb(t::PANEL))
                    .border_1()
                    .border_color(if self.hunter.focus_of(HuntField::Answer).is_focused(window) { tint(t::ACCENT, 0x66) } else { ink(0x18) })
                    .child(self.hunt_input(HuntField::Answer, "Type your answer, then press Enter…", 52, window, cx).flex_1().min_w_0())
                    .child(
                        div()
                            .id("hunt-seed")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(9.))
                            .py(px(4.))
                            .rounded_full()
                            .bg(rgb(t::SURFACE))
                            .border_1()
                            .border_color(ink(0x1a))
                            .cursor_pointer()
                            .child(icon("icons/lucide/sparkles.svg", 10., t::ACCENT))
                            .child(text(9., FontWeight::SEMIBOLD, rgb(t::INK)).child("Seed from WorkCat story"))
                            .on_click(cx.listener(|this, _, window, cx| this.hunt_seed(window, cx))),
                    ),
            )
    }

    /// Status `submitting`: the ATS is open in the browser; WorkCat waits for your word.
    fn hunt_submitting(&self, d: &Value, cx: &mut Context<Self>) -> Div {
        let mine = self.hunter.session.as_ref().is_some_and(|(app, _)| *app == id_of(d));
        let url = str_of(d, "url").to_string();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                body("hunt-submitting-body").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .px(px(14.))
                        .py(px(11.))
                        .rounded(px(10.))
                        .bg(tint(t::ACCENT, 0x0d))
                        .border_1()
                        .border_color(tint(t::ACCENT, 0x40))
                        .child(div().flex().items_center().gap(px(6.)).child(dot(5., rgb(t::ACCENT))).child(eyebrow("SUBMITTING IN YOUR BROWSER", t::ACCENT)))
                        .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).child("Click submit in the ATS, then tell WorkCat here."))
                        .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(if mine {
                            "WorkCat holds the submit lease so nothing else touches this application meanwhile."
                        } else {
                            "Opened from another window — finish there, or wait for the lease to lapse."
                        })),
                ),
            )
            .child(
                footer()
                    .child(link("hunt-ats-again", "Open ATS again →", t::INK_2).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))))
                    .child(div().flex().items_center().gap(px(8.)).when(mine, |row| {
                        row.child(plain("hunt-cancel-submit", "Cancel submit").on_click(cx.listener(|this, _, _, cx| this.hunt_finish(false, cx))))
                            .child(primary("hunt-sent", "I submitted it", !self.hunter.busy).on_click(cx.listener(|this, _, _, cx| this.hunt_finish(true, cx))))
                    })),
            )
    }

    fn hunt_receipt(&self, d: &Value, cx: &mut Context<Self>) -> Div {
        let (done, total) = filled(d);
        let id = id_of(d);
        let confirmed = str_of(d, "status") == "submitted";
        let at = d["submitted_at"].as_str().or(d["updated_at"].as_str()).and_then(parse_ts);
        let when = at.map(|t| t.with_timezone(&chrono::Local).format(" at %-I:%M %p").to_string()).unwrap_or_default();
        let how = if confirmed { format!("Confirmed by {} ATS{when}", super::hunter::host(str_of(d, "url"))) } else { format!("Reported by you{when}") };
        let daily = self.model.momentum.daily;
        let goal = if daily.done >= daily.goal {
            chip(format!("Daily Goal Hit {}/{} ✓", daily.done, daily.goal), t::TEAL_INK, t::TEAL, 8.5)
        } else {
            chip(format!("Daily {}/{}", daily.done, daily.goal), t::INDIGO, t::INDIGO, 8.5)
        };
        let row = |label: &'static str, value: String, color: u32, action: Option<Stateful<Div>>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .py(px(9.))
                .border_b_1()
                .border_color(ink(0x12))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(text(10., FontWeight::SEMIBOLD, rgb(t::INK)).w(px(112.)).flex_none().child(label))
                        .child(text(10., FontWeight::NORMAL, rgb(color)).flex_1().min_w_0().truncate().child(value)),
                )
                .children(action)
        };
        let action = |id: &'static str, label: &'static str| div().id(id).flex_none().cursor_pointer().child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(label));
        let entry = self.model.count(Nav::All);
        let parsed = id.parse::<uuid::Uuid>().ok();
        let next = self.hunter.queue.iter().find(|a| id_of(a) != id).cloned();
        let next_card = next.as_ref().map(|n| {
            let nid = id_of(n);
            let (line, _) = status_line(n["status"].as_str().unwrap_or(""), self.hunter.questions.get(&nid).copied().unwrap_or(0));
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .px(px(15.))
                .py(px(13.))
                .rounded(px(11.))
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x16))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(eyebrow(format!("NEXT IN YOUR QUEUE · {}", line.to_uppercase()), t::TEAL_INK))
                        .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).truncate().child(format!("{} — {}", str_of(n, "company"), str_of(n, "role"))))
                        .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(str_of(n, "location").to_string())),
                )
                .children(n["score"].as_u64().map(|s| chip(format!("{s}% Fit"), t::TEAL_INK, t::TEAL, 9.)))
        });
        let mut rows = vec![row(
            "Tracker Entry",
            format!("Applied · #{entry} ({} — {})", str_of(d, "company"), str_of(d, "title")),
            t::TEAL_INK,
            parsed.map(|uid| {
                action("hunt-view-tracker", "View in Tracker →").on_click(cx.listener(move |this, _, window, cx| {
                    this.show_tracker(Nav::All, window, cx);
                    this.select(Some(uid), window, cx);
                }))
            }),
        )];
        if d["cv"].is_object() {
            let (app, file) = (id.clone(), d["cv"]["file"].as_str().unwrap_or("CV.pdf").to_string());
            rows.push(row(
                "Tailored CV Sent",
                cv_summary(&d["cv"]),
                t::INK,
                Some(action("hunt-open-pdf", "Open PDF →").on_click(cx.listener(move |this, _, _, cx| {
                    this.cv_download(app.clone(), file.clone(), Say::Hunter, cx)
                }))),
            ));
        }
        rows.push(row("ATS Form Snapshot", format!("{done}/{total} fields confirmed"), t::INK, None));
        if let Some(f) = d["follow_up"].as_str() {
            rows.push(row("Follow-Up Reminder", f.to_string(), t::INK_2, None));
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                body("hunt-receipt-body")
                    .gap(px(16.))
                    .pt(px(0.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(38.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(tint(t::TEAL, 0x18))
                                    .border_1()
                                    .border_color(tint(t::TEAL, 0x36))
                                    .child(check(18.)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(div().flex().items_center().justify_between().child(text(18., FontWeight::SEMIBOLD, rgb(t::INK)).child("Application Submitted via Agent")).child(goal))
                                    .child(text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(format!("{} — {}  ·  {how}", str_of(d, "company"), str_of(d, "title")))),
                            ),
                    )
                    .child(div().flex().flex_col().gap(px(2.)).child(eyebrow("SUBMISSION RECEIPT · SAVED TO TRACKER", t::INK_3)).children(rows))
                    .children(next_card),
            )
            .child(
                footer()
                    .child(div())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(plain("hunt-open-tracker", "Open Tracker").on_click(cx.listener(|this, _, window, cx| this.show_tracker(Nav::All, window, cx))))
                            .children(next.map(|n| {
                                let nid = id_of(&n);
                                primary("hunt-next-match", format!("Next Match: {} →", str_of(&n, "company")), true)
                                    .on_click(cx.listener(move |this, _, _, cx| this.hunt_select(nid.clone(), cx)))
                            })),
                    ),
            )
    }
}
