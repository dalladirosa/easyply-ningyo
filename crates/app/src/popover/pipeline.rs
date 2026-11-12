//! Pipeline tab: progress card on the left, live card and job list on the right.

use super::snapshot::{relative_time, week_letters, Snapshot};
use super::theme::{self, tone_bg, tone_text};
use gpui::{canvas, div, point, prelude::*, px, rgb, Div, PathBuilder, Pixels, Point, Window};
use ningyo_core::{Application, JobRow};

const LEFT_WIDTH: f32 = 230.0;
const BAR_AREA: f32 = 54.0;
const RING_SIZE: f32 = 76.0;
const RING_STROKE: f32 = 9.0;
const RING_SEGMENTS: usize = 64;
const STEPS: [&str; 5] = ["Found", "Matched", "Tailoring", "Review", "Submit"];
const LOGO_COLOURS: [u32; 5] = [0x7c5cff, 0x0ea5e9, 0x10b981, 0xf59e0b, 0x64748b];

pub fn view(snap: &Snapshot) -> Div {
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .gap(px(14.))
        .items_start()
        .child(left_column(snap))
        .child(right_column(snap))
}

fn card() -> Div {
    div().bg(rgb(theme::CARD)).rounded(px(20.)).p(px(14.))
}

fn left_column(snap: &Snapshot) -> Div {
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
                .gap(px(14.))
                .child(ring(s.ring_fraction()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(38.))
                                .line_height(px(38.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(s.applied_today.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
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
                .mt(px(14.))
                .mb(px(4.))
                .children(bars),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(10.5))
                .text_color(rgb(theme::FAINT))
                .children(day_labels),
        )
        .child(
            div()
                .flex()
                .gap(px(6.))
                .mt(px(12.))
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
        .py(px(7.))
        .rounded(px(12.))
        .bg(rgb(theme::STAT_TILE))
        .text_size(px(11.))
        .text_color(rgb(theme::MUTED))
        .child(
            div()
                .text_size(px(17.))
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

fn right_column(snap: &Snapshot) -> Div {
    let live = snap.live().map(|(app, step)| live_card(app, step));
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap(px(10.))
        .children(live)
        .child(job_list(snap))
}

fn logo(name: &str, id: i64, size: f32) -> Div {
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
        .rounded(px(10.))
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
        .p(px(14.))
        .rounded(px(20.))
        .border_1()
        .border_color(rgb(0x26232f))
        .bg(rgb(0x14121a))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .mb(px(12.))
                .child(logo(&app.company, app.id, 34.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(15.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(app.role.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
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
                                .text_size(px(22.))
                                .text_color(rgb(theme::GOOD))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("{}%", app.match_pct)),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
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
    let line = if done || now {
        theme::ACCENT
    } else {
        theme::CHIP
    };
    let (circle_bg, circle_fg, text) = match (done, now) {
        (true, _) => (theme::ACCENT, theme::ON_ACCENT, 0xd4d4d8),
        (_, true) => (theme::BG, theme::ACCENT, 0xffffff),
        _ => (theme::CHIP, theme::FAINT, theme::FAINT),
    };
    let mut circle = div()
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(circle_bg))
        .text_color(rgb(circle_fg))
        .text_size(px(11.))
        .child(if done {
            "✓".to_string()
        } else {
            (i + 1).to_string()
        });
    if now {
        circle = circle.border_2().border_color(rgb(theme::ACCENT));
    }
    div()
        .flex_1()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(5.))
        .text_size(px(11.5))
        .text_color(rgb(text))
        .when(i > 0, |s| {
            s.child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(gpui::relative(-0.5))
                    .w(gpui::relative(1.0))
                    .h(px(2.))
                    .bg(rgb(line)),
            )
        })
        .child(circle)
        .child(label)
}

fn job_list(snap: &Snapshot) -> Div {
    let rows: Vec<Div> = snap
        .pipeline
        .rows
        .iter()
        .zip(&snap.apps)
        .enumerate()
        .map(|(i, (row, app))| job_row(i, row, app, snap.now))
        .collect();
    let body = if rows.is_empty() {
        div()
            .py(px(24.))
            .text_color(rgb(theme::MUTED))
            .text_size(px(13.))
            .child("No jobs yet. Pip will list what it finds here.")
            .into_any_element()
    } else {
        div()
            .id("jobs")
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    };
    card()
        .flex_1()
        .min_h_0()
        .py(px(8.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(body)
}

fn job_row(index: usize, row: &JobRow, app: &Application, now: i64) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(11.))
        .py(px(9.))
        .px(px(4.))
        .overflow_hidden()
        .text_size(px(14.))
        .when(index > 0, |r| {
            r.border_t_1().border_color(rgb(theme::DIVIDER))
        })
        .child(logo(&app.company, app.id, 30.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(div().truncate().child(row.title.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child(row.company.clone()),
                ),
        )
        .child(
            div()
                .w(px(46.))
                .flex_none()
                .text_right()
                .text_size(px(13.))
                .child(format!("{}%", row.match_pct)),
        )
        .child(
            div()
                .w(px(92.))
                .flex_none()
                .py(px(4.))
                .rounded_full()
                .text_center()
                .text_size(px(12.))
                .bg(rgb(tone_bg(row.chip.tone)))
                .text_color(rgb(tone_text(row.chip.tone)))
                .child(row.chip.label),
        )
        .child(
            div()
                .w(px(44.))
                .flex_none()
                .text_right()
                .text_size(px(12.))
                .text_color(rgb(theme::FAINT))
                .child(relative_time(now, app.updated_at)),
        )
}
