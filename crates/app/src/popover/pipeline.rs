//! Pipeline sections: Overview (today and the live job side by side) and Jobs.

use super::jobs::job_list;
use super::snapshot::{week_letters, Snapshot};
use super::theme;
use gpui::{canvas, div, point, prelude::*, px, rgb, Div, PathBuilder, Pixels, Point, Window};
use career_core::Application;

const BAR_AREA: f32 = 30.0;
const LEFT_WIDTH: f32 = 180.0;
const RING_SIZE: f32 = 52.0;
const RING_STROKE: f32 = 7.0;
const RING_SEGMENTS: usize = 64;
const STEPS: [&str; 5] = ["Found", "Matched", "Tailoring", "Review", "Submit"];
const LOGO_COLOURS: [u32; 5] = [0x7c5cff, 0x0ea5e9, 0x10b981, 0xf59e0b, 0x64748b];

/// The two pipeline sections: an overview (today's numbers and the live job) and the job list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Overview,
    Jobs,
}

pub fn view(snap: &Snapshot, section: Section) -> Div {
    let body = match section {
        Section::Overview => overview(snap),
        Section::Jobs => job_list(snap),
    };
    div().flex().flex_col().flex_1().min_h_0().child(body)
}

pub(super) fn card() -> Div {
    div().bg(rgb(theme::CARD)).rounded(px(16.)).p(px(10.))
}

fn overview(snap: &Snapshot) -> Div {
    div()
        .flex()
        .gap(px(10.))
        .items_start()
        .child(today_card(snap))
        .child(div().flex_1().min_w_0().child(live_section(snap)))
}

fn live_section(snap: &Snapshot) -> Div {
    match snap.live() {
        Some((app, step)) => live_card(app, step),
        None => card()
            .py(px(20.))
            .text_size(px(13.))
            .text_color(rgb(theme::MUTED))
            .child("Nothing in progress. Career Island will show the job it is working on here."),
    }
}

fn today_card(snap: &Snapshot) -> Div {
    let s = &snap.pipeline.summary;
    let letters = week_letters(snap.now, snap.tz_offset_secs);
    let peak = s.week.iter().copied().max().unwrap_or(0).max(1) as f32;
    let bars = s.week.iter().enumerate().map(|(i, &n)| {
        let colour = if i == 6 { theme::ACCENT } else { theme::CHIP };
        let height = (n as f32 / peak * BAR_AREA).max(4.0);
        div().flex_1().h(px(height)).rounded(px(5.)).bg(rgb(colour))
    });
    let day_labels = letters.iter().map(|c| div().child(c.to_string()));
    card()
        .w(px(LEFT_WIDTH))
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(ring(s.ring_fraction()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(26.))
                                .line_height(px(26.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(s.applied_today.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(format!("of {} daily goal", s.goal)),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(6.))
                .h(px(BAR_AREA))
                .mt(px(8.))
                .mb(px(3.))
                .children(bars),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(10.))
                .text_color(rgb(theme::FAINT))
                .children(day_labels),
        )
        .child(
            div()
                .flex()
                .gap(px(5.))
                .mt(px(8.))
                .child(stat(s.waiting, "waiting", theme::TEXT))
                .child(stat(s.interviews, "interview", theme::GOOD))
                .child(stat(s.rejected, "rejected", theme::TEXT)),
        )
}

fn stat(n: u32, label: &'static str, colour: u32) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .py(px(4.))
        .rounded(px(10.))
        .bg(rgb(theme::STAT_TILE))
        .text_size(px(10.))
        .text_color(rgb(theme::MUTED))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(colour))
                .child(n.to_string()),
        )
        .child(label)
}

/// Points on a circle, clockwise from 12 o'clock, `fraction` of the way round.
fn arc_points(centre: Point<Pixels>, radius: f32, fraction: f32) -> Vec<Point<Pixels>> {
    let steps = ((RING_SEGMENTS as f32 * fraction).ceil() as usize).max(1);
    (0..=steps)
        .map(|i| {
            let angle = (i as f32 / steps as f32 * fraction) * std::f32::consts::TAU
                - std::f32::consts::FRAC_PI_2;
            point(
                centre.x + px(radius * angle.cos()),
                centre.y + px(radius * angle.sin()),
            )
        })
        .collect()
}

fn paint_arc(window: &mut Window, centre: Point<Pixels>, radius: f32, fraction: f32, colour: u32) {
    let points = arc_points(centre, radius, fraction);
    let mut builder = PathBuilder::stroke(px(RING_STROKE));
    builder.add_polygon(&points, fraction >= 1.0);
    match builder.build() {
        Ok(path) => window.paint_path(path, rgb(colour)),
        Err(e) => eprintln!("popover: cannot draw ring: {e}"),
    }
}

/// Track plus a clockwise progress arc; an empty store draws only the track.
fn ring(fraction: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let centre = bounds.center();
            let radius = (RING_SIZE - RING_STROKE) / 2.0;
            paint_arc(window, centre, radius, 1.0, theme::RING_TRACK);
            if fraction > 0.0 {
                paint_arc(window, centre, radius, fraction, theme::ACCENT);
            }
        },
    )
    .size(px(RING_SIZE))
    .flex_none()
}

pub(super) fn logo(name: &str, id: i64, size: f32) -> Div {
    let letter = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let colour = LOGO_COLOURS[id.rem_euclid(LOGO_COLOURS.len() as i64) as usize];
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(rgb(colour))
        .text_color(rgb(0xffffff))
        .font_weight(gpui::FontWeight::BOLD)
        .text_size(px(12.5))
        .child(letter)
}

fn live_card(app: &Application, current: usize) -> Div {
    let steps = STEPS
        .iter()
        .enumerate()
        .map(|(i, label)| step(i, current, label));
    div()
        .flex_none()
        .p(px(10.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgb(0x26232f))
        .bg(rgb(0x14121a))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .mb(px(8.))
                .child(logo(&app.company, app.id, 28.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(app.role.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(app.company.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_end()
                        .child(
                            div()
                                .text_size(px(18.))
                                .text_color(rgb(theme::GOOD))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("{}%", app.match_pct)),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(rgb(theme::MUTED))
                                .child("match"),
                        ),
                ),
        )
        .child(div().flex().items_center().children(steps))
}

fn step(i: usize, current: usize, label: &'static str) -> Div {
    let done = i < current;
    let now = i == current;
    let (circle_bg, circle_fg, text) = match (done, now) {
        (true, _) => (theme::ACCENT, theme::ON_ACCENT, 0xd4d4d8),
        (_, true) => (theme::BG, theme::ACCENT, 0xffffff),
        _ => (theme::CHIP, theme::FAINT, theme::FAINT),
    };
    let mut circle = div()
        .size(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(circle_bg))
        .text_color(rgb(circle_fg))
        .text_size(px(10.))
        .child(if done {
            "✓".to_string()
        } else {
            (i + 1).to_string()
        });
    if now {
        circle = circle.border_2().border_color(rgb(theme::ACCENT));
    }
    // Lines sit in the row beside the circle, never under it, so nothing can strike through a digit.
    let (left, right) = rails(i, current, STEPS.len());
    let rail = |colour: Option<u32>| {
        div()
            .flex_1()
            .h(px(2.))
            .when_some(colour, |d, c| d.bg(rgb(c)))
    };
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.))
        .text_size(px(10.5))
        .text_color(rgb(text))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .child(rail(left))
                .child(circle)
                .child(rail(right)),
        )
        .child(label)
}

/// Colours of the line before and after step `i`: none at the two ends, accent up to the current step.
fn rails(i: usize, current: usize, total: usize) -> (Option<u32>, Option<u32>) {
    let colour = |reached: bool| if reached { theme::ACCENT } else { theme::CHIP };
    let left = (i > 0).then(|| colour(i <= current));
    let right = (i + 1 < total).then(|| colour(i < current));
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rails_stop_at_the_ends() {
        assert_eq!(rails(0, 2, 5).0, None);
        assert_eq!(rails(4, 2, 5).1, None);
    }

    #[test]
    fn rails_are_accent_up_to_the_current_step_and_faint_after() {
        let (a, c) = (theme::ACCENT, theme::CHIP);
        // current = 2 (Tailoring): the lines into steps 1 and 2 are accent, the rest faint.
        assert_eq!(rails(1, 2, 5), (Some(a), Some(a)));
        assert_eq!(rails(2, 2, 5), (Some(a), Some(c)));
        assert_eq!(rails(3, 2, 5), (Some(c), Some(c)));
    }
}
