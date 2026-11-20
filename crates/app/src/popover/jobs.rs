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
        .py(px(4.))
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
        .gap(px(9.))
        .py(px(6.))
        .px(px(4.))
        .overflow_hidden()
        .text_size(px(13.))
        .when(index > 0, |r| {
            r.border_t_1().border_color(rgb(theme::DIVIDER))
        })
        .child(logo(&app.company, app.id, 24.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(div().truncate().child(row.title.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(row.company.clone()),
                ),
        )
        .children(
            [(1, "Remote"), (2, "Relocation")]
                .into_iter()
                .filter(|(bit, _)| row.priority & bit != 0)
                .map(|(_, label)| {
                    div()
                        .flex_none()
                        .px(px(5.))
                        .py(px(2.))
                        .rounded_full()
                        .text_size(px(9.))
                        .bg(rgb(theme::CHIP))
                        .text_color(rgb(theme::MUTED))
                        .child(label)
                }),
        )
        .child(
            div()
                .w(px(38.))
                .flex_none()
                .text_right()
                .text_size(px(12.))
                .child(format!("{}%", row.match_pct)),
        )
        .child(
            div()
                .w(px(80.))
                .flex_none()
                .py(px(3.))
                .rounded_full()
                .text_center()
                .text_size(px(11.))
                .bg(rgb(tone_bg(row.chip.tone)))
                .text_color(rgb(tone_text(row.chip.tone)))
                .child(row.chip.label),
        )
        .child(
            div()
                .w(px(36.))
                .flex_none()
                .text_right()
                .text_size(px(11.))
                .text_color(rgb(theme::FAINT))
                .child(relative_time(now, app.updated_at)),
        )
}
