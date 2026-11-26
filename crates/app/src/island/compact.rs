//! The compact card (306×388) the menu-bar hover opens: the funnel, 28-day momentum against
//! the daily/weekly goals, the latest events, and links into the dashboard. Matches the
//! pen.dev "Popover" frame.

use crate::island::theme;
use crate::island::view::{IslandView, CARD_RADIUS};
use crate::island::{Bus, DashboardDest, Goals, Input, Tab, MONO_FONT};
use crate::l10n::{plural, tr, Key};
use career_protocol::{ActivityItem, IslandSnapshot, Pipeline};
use chrono::{Datelike, Utc};
use gpui::{
    div, prelude::*, px, relative, rgb, rgba, svg, AnyElement, Context, FontWeight, IntoElement,
    SharedString,
};
use std::rc::Rc;

const RECENT_ROWS: usize = 3;
const PAD_X: f32 = 16.;
/// Momentum cells per grid row; two rows cover `MOMENTUM_DAYS`.
const CELLS_PER_ROW: usize = 14;

pub fn compact_body(
    snap: Option<&IslandSnapshot>,
    goals: Goals,
    bus: &Rc<Bus>,
    cx: &mut Context<IslandView>,
) -> AnyElement {
    let Some(snap) = snap else {
        return empty_card();
    };
    let p = &snap.pipeline;
    div()
        .flex()
        .flex_col()
        .size_full()
        // gpui's default line height is ~1.6; the design's rows assume the font's natural ~1.25.
        .line_height(relative(1.25))
        .child(hero(snap, cx))
        .child(funnel(p))
        .child(divider())
        .child(momentum(p, goals, chrono::Local::now().weekday().num_days_from_monday()))
        .child(divider())
        .child(recent(&snap.activity))
        // Spare card height goes above the footer's divider, not between it and the footer.
        .child(divider().mt_auto())
        .child(footer(bus))
        .into_any_element()
}

fn hero(snap: &IslandSnapshot, cx: &mut Context<IslandView>) -> impl IntoElement {
    let p = &snap.pipeline;
    let sub = div()
        .text_size(px(11.))
        .text_color(rgb(theme::MUTED))
        .child(SharedString::from(format!(
            "{} {} · {}% {}",
            p.sent,
            tr(Key::Sent),
            reply_pct(p),
            tr(Key::Reply)
        )));

    let approvals = snap.today.approvals_pending;
    let badge = if approvals > 0 {
        Some(
            badge(theme::WARNING, theme::WARNING, format!("{approvals} {}", tr(Key::NeedYou)))
                .id("needs-you")
                .cursor_pointer()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.set_tab(Tab::Approvals, cx);
                    this.bus().send(Input::CardClicked);
                    cx.stop_propagation();
                }))
                .into_any_element(),
        )
    } else if p.offer > 0 {
        let word = plural(p.offer, tr(Key::Offer), tr(Key::Offers));
        Some(badge(theme::SUCCESS, theme::TEAL_INK, format!("{} {word}", p.offer)).into_any_element())
    } else {
        None
    };

    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(PAD_X))
        .pt(px(14.))
        .pb(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(format!("{} {}", active(p), tr(Key::Active)))),
                )
                .child(sub),
        )
        .children(badge)
}

fn badge(dot: u32, ink: u32, label: String) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(div().size(px(5.)).rounded_full().bg(rgb(dot)))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(ink))
                .child(SharedString::from(label)),
        )
}

fn funnel(p: &Pipeline) -> impl IntoElement {
    // Bars share one scale: the largest stage fills 80% of its track, as in the design.
    let full = [p.applied, p.assessment, p.interview, p.offer].into_iter().max().unwrap_or(0).max(1)
        as f32
        * 1.25;
    let stages = [
        (Key::StageApplied, p.applied, theme::INDIGO),
        (Key::StageScreening, p.assessment, theme::WARNING),
        (Key::StageInterview, p.interview, theme::ACCENT),
        (Key::StageOffers, p.offer, theme::SUCCESS),
    ];
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .px(px(PAD_X))
        .pt(px(2.))
        .pb(px(13.))
        .children(stages.into_iter().map(|(label, n, colour)| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(64.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::SECONDARY))
                        .child(tr(label)),
                )
                .child(meter(n as f32 / full, colour, 4.))
                .child(
                    div()
                        .w(px(20.))
                        .flex()
                        .justify_end()
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(n.to_string())),
                )
        }))
}

/// A rounded track filled to `fraction` (clamped to 0..=1).
fn meter(fraction: f32, colour: u32, height: f32) -> impl IntoElement {
    div()
        .flex_1()
        .h(px(height))
        .rounded_full()
        .bg(rgb(theme::RAISED))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.)))
                .rounded_full()
                .bg(rgb(colour)),
        )
}

fn momentum(p: &Pipeline, goals: Goals, days_into_week: u32) -> impl IntoElement {
    let days = streak(&p.momentum);
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::Momentum)),
        )
        .children((days > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    svg()
                        .path("icons/flame.svg")
                        .size(px(10.))
                        .text_color(rgb(theme::TEAL_INK)),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEAL_INK))
                        .child(SharedString::from(format!("{days}{}", tr(Key::DayStreak)))),
                )
        }));

    let cells: Vec<u32> = padded_momentum(&p.momentum);
    let grid = div().flex().flex_col().gap(px(4.)).children(cells.chunks(CELLS_PER_ROW).map(|row| {
        div().flex().justify_between().children(
            row.iter()
                .map(|&n| div().w(px(15.)).h(px(9.)).rounded(px(3.)).bg(rgba(heat(n, goals.daily)))),
        )
    }));

    let today = p.momentum.last().copied().unwrap_or(0);
    let week = week_sent(&p.momentum, days_into_week);
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .px(px(PAD_X))
        .pt(px(11.))
        .pb(px(13.))
        .child(head)
        .child(grid)
        .child(
            div()
                .flex()
                .gap(px(16.))
                .pt(px(3.))
                .child(goal(Key::Daily, today, goals.daily, theme::INDIGO))
                .child(goal(Key::Weekly, week, goals.weekly, theme::SUCCESS)),
        )
}

fn goal(label: Key, done: u32, target: u32, colour: u32) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::SECONDARY))
                        .child(tr(label)),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(format!("{done} / {target}"))),
                ),
        )
        .child(div().flex().child(meter(done as f32 / target.max(1) as f32, colour, 3.)))
}

fn recent(activity: &[ActivityItem]) -> impl IntoElement {
    let now = Utc::now();
    let head = div()
        .text_size(px(9.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::MUTED))
        .child(tr(Key::Recent));
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(PAD_X))
        .pt(px(10.))
        .pb(px(11.))
        .child(head);
    if activity.is_empty() {
        col = col.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::NoActivity)),
        );
    }
    col.children(activity.iter().take(RECENT_ROWS).map(|e| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(5.)).flex_none().rounded_full().bg(rgb(dot_colour(&e.kind))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT))
                    .child(SharedString::from(e.message.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(MONO_FONT)
                    .text_size(px(10.))
                    .text_color(rgb(theme::MUTED))
                    .child(SharedString::from(ago(now - e.at))),
            )
    }))
}

fn footer(bus: &Rc<Bus>) -> impl IntoElement {
    let link = |id: &'static str, input: Input| {
        let bus = bus.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(5.))
            .cursor_pointer()
            .on_click(move |_e, _w, cx| {
                bus.send(input.clone());
                cx.stop_propagation();
            })
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(PAD_X))
        .pt(px(9.))
        .pb(px(11.))
        .bg(rgb(theme::SURFACE))
        // Inside the card's 1 px border, so one point less than its radius.
        .rounded_b(px(CARD_RADIUS - 1.))
        .child(
            link("log", Input::OpenDashboard(DashboardDest::Page("applications")))
                .child(svg().path("icons/plus.svg").size(px(11.)).text_color(rgb(theme::TEXT)))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::TEXT))
                        .child(tr(Key::Log)),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(10.))
                        .text_color(rgb(theme::MUTED))
                        .child("⌘N"),
                ),
        )
        .child(
            link("tracker", Input::OpenTracker)
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::SECONDARY))
                        .child(tr(Key::Tracker)),
                )
                .child(
                    svg()
                        .path("icons/arrow-up-right.svg")
                        .size(px(11.))
                        .text_color(rgb(theme::MUTED)),
                ),
        )
}

fn divider() -> gpui::Div {
    div().h(px(1.)).flex_none().bg(rgb(theme::DIVIDER))
}

fn empty_card() -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .child(tr(Key::Setup))
        .into_any_element()
}

/// Applications still in play after submission.
pub(crate) fn active(p: &Pipeline) -> u32 {
    p.applied + p.assessment + p.interview + p.offer
}

pub(crate) fn reply_pct(p: &Pipeline) -> u32 {
    if p.sent == 0 {
        0
    } else {
        (p.responded.min(p.sent) as f32 * 100. / p.sent as f32).round() as u32
    }
}

/// Consecutive days with a submission, ending today — or yesterday while today is still 0,
/// so the streak survives until the day is over.
pub(crate) fn streak(momentum: &[u32]) -> u32 {
    let days = match momentum.split_last() {
        Some((0, earlier)) => earlier,
        _ => momentum,
    };
    days.iter().rev().take_while(|&&n| n > 0).count() as u32
}

/// Submissions since Monday; `days_into_week` is 0 on Monday.
pub(crate) fn week_sent(momentum: &[u32], days_into_week: u32) -> u32 {
    let days = (days_into_week as usize + 1).min(momentum.len());
    momentum[momentum.len() - days..].iter().sum()
}

/// The grid always shows `MOMENTUM_DAYS` cells; missing history reads as empty days.
pub(crate) fn padded_momentum(momentum: &[u32]) -> Vec<u32> {
    let n = career_protocol::MOMENTUM_DAYS;
    let tail = &momentum[momentum.len().saturating_sub(n)..];
    let mut cells = vec![0; n - tail.len()];
    cells.extend_from_slice(tail);
    cells
}

/// A day's cell colour as 0xRRGGBBAA: orange in four strengths, where meeting the daily goal
/// is the third and beating it the fourth.
pub(crate) fn heat(n: u32, daily_goal: u32) -> u32 {
    const ORANGE: u32 = theme::ACCENT << 8;
    const ALPHAS: [u32; 4] = [0x33, 0x66, 0xaa, 0xff];
    if n == 0 {
        return (theme::RAISED << 8) | 0xff;
    }
    let level = (4 * n).div_ceil(daily_goal.max(1) + 1).clamp(1, 4);
    ORANGE | ALPHAS[level as usize - 1]
}

fn dot_colour(kind: &str) -> u32 {
    match kind {
        k if k.contains("offer") => theme::SUCCESS,
        k if k.contains("interview") => theme::ACCENT,
        k if k.contains("reply") || k.contains("assessment") => theme::WARNING,
        k if k.contains("submitted") => theme::INDIGO,
        _ => theme::MUTED,
    }
}

/// "now", "5m", "2h", "3d", "2w".
fn ago(elapsed: chrono::Duration) -> String {
    let m = elapsed.num_minutes().max(0);
    match m {
        0 => "now".into(),
        1..=59 => format!("{m}m"),
        60..=1439 => format!("{}h", m / 60),
        1440..=10079 => format!("{}d", m / 1440),
        _ => format!("{}w", m / 10080),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streak_survives_an_empty_today() {
        assert_eq!(streak(&[0, 1, 2, 3]), 3);
        assert_eq!(streak(&[1, 0, 2, 3, 0]), 2);
        assert_eq!(streak(&[1, 1, 0, 0]), 0);
        assert_eq!(streak(&[]), 0);
    }

    #[test]
    fn week_counts_from_monday() {
        let m = [5, 5, 1, 2, 3];
        assert_eq!(week_sent(&m, 0), 3);
        assert_eq!(week_sent(&m, 2), 6);
        // Short history never indexes past the start.
        assert_eq!(week_sent(&m, 6), 16);
    }

    #[test]
    fn momentum_pads_old_days_and_keeps_today_last() {
        let cells = padded_momentum(&[4, 7]);
        assert_eq!(cells.len(), career_protocol::MOMENTUM_DAYS);
        assert_eq!(&cells[cells.len() - 2..], &[4, 7]);
        assert!(cells[..cells.len() - 2].iter().all(|&n| n == 0));
    }

    #[test]
    fn heat_steps_through_the_daily_goal() {
        let alpha = |n| heat(n, 3) & 0xff;
        assert_eq!([alpha(1), alpha(2), alpha(3), alpha(4), alpha(9)], [0x33, 0x66, 0xaa, 0xff, 0xff]);
        assert_eq!(heat(1, 9) & 0xff, 0x33);
        assert_eq!(heat(0, 3) >> 8, theme::RAISED);
    }

    #[test]
    fn reply_rate_rounds_and_handles_nothing_sent() {
        let p = Pipeline { sent: 28, responded: 11, ..Default::default() };
        assert_eq!(reply_pct(&p), 39);
        assert_eq!(reply_pct(&Pipeline::default()), 0);
    }

    #[test]
    fn ago_picks_the_largest_unit() {
        assert_eq!(ago(chrono::Duration::seconds(20)), "now");
        assert_eq!(ago(chrono::Duration::minutes(5)), "5m");
        assert_eq!(ago(chrono::Duration::hours(2)), "2h");
        assert_eq!(ago(chrono::Duration::days(1)), "1d");
        assert_eq!(ago(chrono::Duration::days(15)), "2w");
    }
}
