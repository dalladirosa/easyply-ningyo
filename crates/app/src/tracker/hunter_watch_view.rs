//! Paints Job Hunter's Matches / Watchlist switch, the Watchlist and the "Watch a Company"
//! modal, at the sizes of the pen.dev Watchlist frames.

use super::hunter::HuntField;
use super::hunter_rules::close_button;
use super::hunter_view::{link, pill};
use super::hunter_watch::{ats_label, board_url, closed_banner, watch_row, HuntView, PillTone, WatchAction, WatchRow, WatchTab};
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, text};
use super::TrackerWindow;
use chrono::Utc;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, SharedString, Stateful, Window};

/// Amber for broken boards and closed listings (Tailwind amber-700 / -800 / -100).
const WARN: u32 = 0xb45309;
const WARN_INK: u32 = 0x92400e;
const WARN_BG: u32 = 0xfef3c7;

fn eyebrow(label: impl Into<SharedString>, color: u32) -> Div {
    mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label.into())
}

/// Small round outline action ("Review →").
fn row_action(id: SharedString, label: &'static str, warn: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(11.))
        .py(px(5.))
        .rounded_full()
        .border_1()
        .map(|d| if warn { d.bg(rgb(WARN_BG)).border_color(tint(0xd97706, 0x66)) } else { d.bg(rgb(t::PANEL)).border_color(ink(0x1a)) })
        .cursor_pointer()
        .child(text(9.5, FontWeight::SEMIBOLD, rgb(if warn { WARN_INK } else { t::INK })).child(label))
}

fn status_pill(r: &WatchRow) -> Div {
    let (bg, fg, mark) = match r.tone {
        PillTone::Good => (tint(t::TEAL, 0x14), t::TEAL_INK, Some(t::TEAL)),
        PillTone::Muted => (ink(0x10), t::INK_2, Some(t::INK_3)),
        PillTone::Faint => (ink(0x0c), t::INK_3, Some(0xc4b5a9)),
        PillTone::Warn => (rgb(WARN_BG).into(), WARN, None),
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(9.))
        .py(px(3.))
        .rounded_full()
        .bg(bg)
        .map(|d| match mark {
            Some(c) => d.child(dot(5.5, rgb(c))),
            None => d.child(icon("icons/lucide/triangle-alert.svg", 10., WARN)),
        })
        .child(mono(8.5, FontWeight::SEMIBOLD, rgb(fg)).child(r.pill.clone()))
}

impl TrackerWindow {
    /// "Matches (3) | Watchlist (6)".
    pub(super) fn hunt_view_switch(&self, cx: &mut Context<Self>) -> Div {
        let watched = self.hunter.watch["sources"].as_array().map_or(0, Vec::len);
        let tab = |id: &'static str, label: String, view: HuntView| {
            let on = self.hunter.view == view;
            div()
                .id(id)
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .border_1()
                .map(|d| if on { d.bg(rgb(t::SURFACE)).border_color(ink(0x16)) } else { d.border_color(tint(t::INK, 0)) })
                .cursor_pointer()
                .child(text(9.5, if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }, rgb(if on { t::INK } else { t::INK_2 })).child(label))
                .on_click(cx.listener(move |this, _, _, cx| this.hunt_set_view(view, cx)))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.5))
            .rounded_full()
            .bg(rgb(t::PANEL))
            .border_1()
            .border_color(ink(0x14))
            .child(tab("hunt-view-matches", format!("Matches ({})", self.hunter.queue.len()), HuntView::Matches))
            .child(tab("hunt-view-watch", format!("Watchlist ({watched})"), HuntView::Watchlist))
    }

    fn hunt_watch_row(&self, r: WatchRow, cx: &mut Context<Self>) -> Div {
        let key = format!("{}-{}", r.ats, r.token);
        let action = match &r.action {
            WatchAction::Review(app) => {
                let app = app.clone();
                row_action(SharedString::from(format!("watch-review-{key}")), "Review →", false)
                    .on_click(cx.listener(move |this, _, _, cx| this.hunt_review_match(app.clone(), cx)))
                    .into_any_element()
            }
            WatchAction::UpdateUrl => {
                let old = (r.ats.clone(), r.token.clone());
                row_action(SharedString::from(format!("watch-update-{key}")), "Update URL →", true)
                    .on_click(cx.listener(move |this, _, window, cx| this.hunt_open_watch(Some(old.clone()), window, cx)))
                    .into_any_element()
            }
            WatchAction::Bell => {
                let (ats, token, next) = (r.ats.clone(), r.token.clone(), !r.alert);
                let color = if r.alert { t::TEAL_INK } else { t::INK_3 };
                div()
                    .id(SharedString::from(format!("watch-bell-{key}")))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(ink(0x08)))
                    .child(icon("icons/lucide/bell.svg", 11., color))
                    .child(mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(if r.alert { "Alert ON" } else { "Alert OFF" }))
                    .on_click(cx.listener(move |this, _, _, cx| this.hunt_bell(ats.clone(), token.clone(), next, cx)))
                    .into_any_element()
            }
        };
        let quiet = matches!(r.tone, PillTone::Muted | PillTone::Faint);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .py(px(10.))
            .border_b_1()
            .border_color(ink(0x12))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(text(12., FontWeight::SEMIBOLD, rgb(if quiet || r.warn { t::INK_BODY } else { t::INK })).child(r.name.clone()))
                            .child(mono(8.5, FontWeight::NORMAL, rgb(if r.warn { WARN } else { t::INK_3 })).child(r.tag.clone())),
                    )
                    .child(text(9.5, FontWeight::NORMAL, rgb(if r.warn { WARN_INK } else if quiet { t::INK_3 } else { t::INK_2 })).truncate().child(r.sub.clone())),
            )
            .child(div().flex_none().flex().items_center().gap(px(10.)).child(status_pill(&r)).child(action))
    }

    /// The Watchlist body: closed-role banner, filter tabs, one row per watched board.
    pub(super) fn hunt_watchlist(&self, cx: &mut Context<Self>) -> Div {
        let now = Utc::now();
        let rows: Vec<WatchRow> = self.hunter.watch["sources"].as_array().into_iter().flatten().map(|s| watch_row(s, &self.hunter.queue, now)).collect();
        let open = rows.iter().filter(|r| r.open).count();
        let total = rows.len();
        let banner = closed_banner(&self.hunter.watch, now).map(|msg| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(tint(0xfef3c7, 0x70))
                .border_1()
                .border_color(tint(0xd97706, 0x38))
                .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.)).child(icon("icons/lucide/archive.svg", 13., WARN)).child(text(10., FontWeight::MEDIUM, rgb(t::INK_BODY)).truncate().child(msg)))
                .child(
                    div()
                        .id("watch-archived")
                        .flex_none()
                        .cursor_pointer()
                        .child(mono(8.5, FontWeight::SEMIBOLD, rgb(WARN)).child("View archived →"))
                        .on_click(cx.listener(|this, _, window, cx| this.hunt_view_archived(window, cx))),
                )
        });
        let shown: Vec<Div> = rows
            .into_iter()
            .filter(|r| match self.hunter.watch_tab {
                WatchTab::All => true,
                WatchTab::Open => r.open,
                WatchTab::None => !r.open,
            })
            .map(|r| self.hunt_watch_row(r, cx))
            .collect();
        let tab = |id: &'static str, label: String, which: WatchTab| {
            let on = self.hunter.watch_tab == which;
            div()
                .id(id)
                .pb(px(8.))
                .border_b_2()
                .border_color(if on { rgb(t::ACCENT).into() } else { tint(t::ACCENT, 0) })
                .cursor_pointer()
                .child(text(11., if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, rgb(if on { t::INK } else { t::INK_3 })).child(label))
                .on_click(cx.listener(move |this, _, _, cx| this.hunt_watch_tab(which, cx)))
        };
        let empty = (total == 0).then(|| {
            text(10., FontWeight::NORMAL, rgb(t::INK_3)).pt(px(12.)).child("Nothing watched yet. Watch a company's Greenhouse, Lever or Ashby board — even from a closed job link.")
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .justify_between()
            .pt(px(18.))
            .px(px(36.))
            .pb(px(16.))
            .child(
                div()
                    .id("watch-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .children(banner)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(ink(0x14))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(20.))
                                    .child(tab("watch-tab-all", format!("All Watched ({total})"), WatchTab::All))
                                    .child(tab("watch-tab-open", format!("Open Now ({open})"), WatchTab::Open))
                                    .child(tab("watch-tab-none", format!("No Openings ({})", total - open), WatchTab::None)),
                            )
                            .child(div().pb(px(8.)).child(mono(8., FontWeight::SEMIBOLD, rgb(t::INK_3)).child("AUTO-MONITORS GREENHOUSE · LEVER · ASHBY"))),
                    )
                    .child(div().flex().flex_col().children(shown).children(empty)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(ink(0x14))
                    .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child("When a watched company opens a matching role, WorkCat alerts you and prepares a Fit Brief."))
                    .child(
                        div()
                            .id("watch-check-all")
                            .flex_none()
                            .cursor_pointer()
                            .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::ACCENT)).child(format!("Check all {total} now →")))
                            .on_click(cx.listener(|this, _, _, cx| this.hunt_sweep(cx))),
                    ),
            )
    }

    /// The "Watch a Company" modal, when open.
    pub(super) fn hunt_watch_modal(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let m = self.hunter.watch_modal.as_ref()?;
        let typed = m.url.text.trim();
        let resolved = m.resolved.as_ref().filter(|(u, _)| u == typed).map(|(_, v)| v);
        let listing = resolved.and_then(|v| v["listing"].as_str());
        let closed = listing == Some("closed");
        let company = resolved.and_then(|v| v["company"].as_str()).unwrap_or("").to_string();
        let board = resolved.map(|v| board_url(v["ats"].as_str().unwrap_or(""), v["token"].as_str().unwrap_or(""))).unwrap_or_default();
        let (tag, tag_fg, tag_bg) = match (m.checking, listing) {
            (true, _) => ("Checking…", t::INK_2, ink(0x0c)),
            (_, Some("closed")) => ("Listing closed", WARN, rgb(WARN_BG).into()),
            (_, Some("open")) => ("Listing open", t::TEAL_INK, tint(t::TEAL, 0x14)),
            (_, Some(_)) => ("Careers board", t::TEAL_INK, tint(t::TEAL, 0x14)),
            _ => ("⏎ to check", t::INK_3, rgb(t::PANEL).into()),
        };
        let border = if closed { tint(0xd97706, 0x88) } else if resolved.is_some() { tint(t::TEAL, 0x55) } else { tint(t::ACCENT, 0x99) };
        let card = resolved.map(|v| {
            let (open, matching) = (v["open_count"].as_i64().unwrap_or(0), v["matching_count"].as_i64().unwrap_or(0));
            let (title, body) = match listing {
                Some("closed") => (
                    "That job no longer exists — parent board found".to_string(),
                    format!("WorkCat resolved {board} ({open} other roles open, {matching} matching right now). Watch {company} to get alerted the moment a similar role opens."),
                ),
                Some("open") => (
                    "Listing is open — watching its board too".to_string(),
                    format!("{board} has {open} roles open, {matching} matching your roles. Add the listing itself from Matches → Add Job URL."),
                ),
                _ => ("Careers board found".to_string(), format!("{board} has {open} roles open, {matching} matching your roles right now.")),
            };
            let (fg, ink_c, bg, edge, glyph) = if closed {
                (WARN, WARN_INK, tint(0xfef3c7, 0x66), tint(0xd97706, 0x44), "icons/lucide/triangle-alert.svg")
            } else {
                (t::TEAL_INK, t::TEAL_INK, tint(t::TEAL, 0x10), tint(t::TEAL, 0x30), "icons/lucide/circle-check.svg")
            };
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .px(px(13.))
                .py(px(11.))
                .rounded(px(10.))
                .bg(bg)
                .border_1()
                .border_color(edge)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().flex().items_center().gap(px(7.)).child(icon(glyph, 13., fg)).child(text(11., FontWeight::SEMIBOLD, rgb(ink_c)).child(title)))
                        .child(mono(8.5, FontWeight::SEMIBOLD, rgb(fg)).child(format!("{} · {company}", ats_label(v["ats"].as_str().unwrap_or(""))))),
                )
                .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_BODY)).child(body))
        });
        let chips: Vec<_> = m
            .roles
            .iter()
            .map(|role| {
                let gone = role.clone();
                div()
                    .id(SharedString::from(format!("watch-role-{role}")))
                    .flex_none()
                    .px(px(10.))
                    .py(px(4.))
                    .rounded_full()
                    .bg(rgb(t::PANEL))
                    .border_1()
                    .border_color(ink(0x18))
                    .cursor_pointer()
                    .child(text(9.5, FontWeight::MEDIUM, rgb(t::INK_BODY)).child(format!("{role} ×")))
                    .on_click(cx.listener(move |this, _, _, cx| this.hunt_watch_remove_role(gone.clone(), cx)))
            })
            .collect();
        let add = match &m.tag {
            Some(_) => self.hunt_input(HuntField::WatchTag, "Role keyword", 18, window, cx).w(px(150.)).py(px(4.)).into_any_element(),
            None => div()
                .id("watch-role-add")
                .flex_none()
                .px(px(9.))
                .py(px(4.))
                .rounded_full()
                .border_1()
                .border_color(tint(t::ACCENT, 0x55))
                .cursor_pointer()
                .child(text(9.5, FontWeight::SEMIBOLD, rgb(t::ACCENT)).child("+ Add"))
                .on_click(cx.listener(|this, _, window, cx| this.hunt_watch_start_role(window, cx)))
                .into_any_element(),
        };
        let roles = resolved.map(|_| {
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(eyebrow(if closed { "AUTO-SEEDED FROM CLOSED LISTING" } else { "WATCHED ROLES" }, t::TEAL_INK))
                        .child(text(9., FontWeight::NORMAL, rgb(t::INK_3)).child(if m.roles.is_empty() { "Empty watches every role" } else { "Editable anytime" })),
                )
                .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(chips).child(add))
        });
        let toggle = resolved.map(|_| {
            div()
                .id("watch-alert")
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(9.))
                .bg(tint(t::TEAL, 0x10))
                .border_1()
                .border_color(tint(t::TEAL, 0x2e))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.hunt_watch_alert(cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child(format!("Alert me & pre-draft when {company} {} a match", if closed { "reopens" } else { "opens" })))
                        .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_BODY)).child(format!("Checks {board} on every sweep · Always pauses before submitting."))),
                )
                .child(
                    div()
                        .w(px(32.))
                        .h(px(19.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .p(px(2.5))
                        .rounded_full()
                        .map(|d| if m.alert { d.justify_end().bg(rgb(t::TEAL)) } else { d.justify_start().bg(ink(0x1f)) })
                        .child(div().size(px(14.)).rounded_full().bg(rgb(t::SURFACE))),
                )
        });
        let save_label = match (resolved.is_some(), closed) {
            (false, _) => "Check link".to_string(),
            (true, true) => format!("Watch {company} Board Instead"),
            (true, false) => format!("Watch {company}"),
        };
        let (title, sub) = match &m.replace {
            Some((ats, token)) => ("Update Watched URL", format!("{} stopped answering. Paste its new careers or job link.", board_url(ats, token))),
            None => ("Watch a Company", "Paste a company careers page or any job posting link.".to_string()),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(ink(0x2e))
                .child(
                    div()
                        .w(px(536.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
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
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                                        .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(sub)),
                                )
                                .child(close_button("watch-close").on_click(cx.listener(|this, _, window, cx| this.hunt_close_watch(window, cx)))),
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
                                .border_color(border)
                                .child(icon("icons/lucide/link-2.svg", 13., if closed { WARN } else { t::ACCENT }))
                                .child(self.hunt_input(HuntField::WatchUrl, "https://boards.greenhouse.io/company/jobs/…", 52, window, cx).flex_1().min_w_0())
                                .child(div().flex_none().px(px(8.)).py(px(2.5)).rounded_full().bg(tag_bg).child(mono(8.5, FontWeight::SEMIBOLD, rgb(tag_fg)).child(tag))),
                        )
                        .children(m.error.as_ref().map(|e| text(9.5, FontWeight::NORMAL, rgb(t::RED)).child(e.clone())))
                        .children(card)
                        .children(roles)
                        .children(toggle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(ink(0x14))
                                .child(link("watch-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.hunt_close_watch(window, cx))))
                                .child(
                                    pill("watch-save", Some("icons/lucide/bell-plus.svg"), save_label, t::ACCENT, t::SURFACE)
                                        .px(px(16.))
                                        .py(px(8.))
                                        .when(m.checking || self.hunter.busy, |d| d.opacity(0.45))
                                        .on_click(cx.listener(|this, _, window, cx| this.hunt_watch_save(window, cx))),
                                ),
                        ),
                ),
        )
    }
}
