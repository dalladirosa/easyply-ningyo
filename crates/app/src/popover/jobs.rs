//! Job list card on the Pipeline tab: one row per application.

use super::pipeline::{card, logo};
use super::snapshot::{relative_time, Snapshot};
use super::theme::{self, tone_bg, tone_text};
use gpui::{div, prelude::*, px, rgb, Div};
use ningyo_core::{Application, JobRow};

pub(super) fn job_list(snap: &Snapshot) -> Div {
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
