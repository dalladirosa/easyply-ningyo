//! The expanded card (640×420): header, tab bar, per-tab body, footer.

use crate::island::tabs::tab_bar;
use crate::island::{Bus, Input, Tab};
use crate::l10n::{tr, Key};
use crate::island::theme;
use crate::island::view::IslandView;
use crate::ui::agent_indicator::{agent_indicator, word};
use crate::ui::approval_card::approval_card;
use crate::ui::empty_state::empty_state;
use crate::ui::status_badge::status_badge;
use career_protocol::{ApplicationStatus, IslandSnapshot};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, IntoElement, SharedString};
use std::rc::Rc;

pub fn expanded_body(
    snap: Option<&IslandSnapshot>,
    tab: Tab,
    pinned: bool,
    bus: &Rc<Bus>,
    cx: &mut Context<IslandView>,
) -> AnyElement {
    let body: AnyElement = match snap {
        None => empty_state(tr(Key::Setup)).into_any_element(),
        Some(snap) => match tab {
            Tab::Overview => overview(snap, &bus, cx),
            Tab::Applications => applications(snap, &bus, cx),
            Tab::Approvals => approvals(snap, cx),
            Tab::Activity => activity(snap),
            Tab::Agent => agent(snap, cx),
        },
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(header(snap, pinned, cx))
        .child(tab_bar(tab, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("scroll-body")
                        .size_full()
                        .overflow_y_scroll()
                        .p(px(12.))
                        .child(body),
                ),
        )
        .child(footer(snap, cx))
        .into_any_element()
}

fn header(
    snap: Option<&IslandSnapshot>,
    pinned: bool,
    cx: &mut Context<IslandView>,
) -> impl IntoElement {
    let mut h = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(rgb(theme::DIVIDER))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(tr(Key::AppName)),
        );
    if let Some(snap) = snap {
        h = h.child(agent_indicator(snap.agent.state));
        if snap.demo {
            h = h.child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded_full()
                    .text_size(px(10.))
                    .text_color(rgb(theme::WARNING))
                    .border_1()
                    .border_color(rgb(theme::WARNING))
                    .child(tr(Key::DemoChip)),
            );
        }
    }
    h = h.child(
        div()
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("pin")
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .cursor_pointer()
                    .when(pinned, |d| {
                        d.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT))
                    })
                    .when(!pinned, |d| d.text_color(rgb(theme::MUTED)))
                    .child(if pinned { tr(Key::Unpin) } else { tr(Key::Pin) })
                    .on_click(cx.listener(|this, _e, _w, _cx| {
                        this.bus().send(Input::PinToggled);
                    })),
            ),
    );
    h
}

fn footer(snap: Option<&IslandSnapshot>, cx: &mut Context<IslandView>) -> impl IntoElement {
    let paused = snap
        .map(|s| s.agent.paused || s.agent.state == career_protocol::AgentState::Paused)
        .unwrap_or(false);
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(8.))
        .border_t_1()
        .border_color(rgb(theme::DIVIDER))
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::SubmitOnlyByYou)),
        )
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .id("pause-toggle")
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .cursor_pointer()
                        .bg(rgb(theme::RAISED))
                        .text_color(rgb(theme::TEXT))
                        .child(if paused {
                            tr(Key::ResumeAgent)
                        } else {
                            tr(Key::PauseAgent)
                        })
                        .on_click(cx.listener(|this, _e, _w, _cx| {
                            this.bus().send(Input::ToggleAgent);
                        })),
                )
                .child(
                    div()
                        .id("run-discovery")
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .cursor_pointer()
                        .bg(rgb(theme::RAISED))
                        .text_color(rgb(theme::TEXT))
                        .child(tr(Key::RunDiscoveryNow))
                        .on_click(cx.listener(|this, _e, _w, _cx| {
                            this.bus().send(Input::MenuItem("run_discovery".into()));
                        })),
                ),
        )
}

fn stat_tile(value: impl std::fmt::Display, label: &'static str, accent: bool) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .flex_1()
        .p(px(10.))
        .rounded(px(10.))
        .bg(rgb(theme::SURFACE))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(if accent { theme::ACCENT } else { theme::TEXT }))
                .child(SharedString::from(value.to_string())),
        )
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(theme::MUTED))
                .child(label),
        )
}

fn overview(
    snap: &IslandSnapshot,
    _bus: &Rc<Bus>,
    cx: &mut Context<IslandView>,
) -> AnyElement {
    let t = &snap.today;
    let stats = div()
        .flex()
        .gap(px(8.))
        .child(stat_tile(t.discovered, tr(Key::JobsDiscovered), false))
        .child(stat_tile(t.matched, tr(Key::JobsMatched), false))
        .child(stat_tile(t.submitted_confirmed, tr(Key::AppsSubmitted), false))
        .child(stat_tile(t.replies, tr(Key::RecruiterReplies), false))
        .child(stat_tile(
            t.approvals_pending,
            tr(Key::ApprovalsRequired),
            t.approvals_pending > 0,
        ));

    let mut col = div().flex().flex_col().gap(px(12.)).child(stats);

    if !snap.approvals.is_empty() {
        let mut list = div().flex().flex_col().gap(px(8.));
        for a in snap.approvals.iter().take(3) {
            let id = a.id.to_string();
            let app_id = a.application_id.map(|u| u.to_string());
            list = list.child(approval_card(
                a,
                cx,
                move |this, _e, _w, _cx| {
                    this.bus()
                        .send(Input::MenuItem(format!("approve:{id}")));
                },
                {
                    let id = a.id.to_string();
                    move |this, _e, _w, _cx| {
                        this.bus().send(Input::MenuItem(format!("skip:{id}")));
                    }
                },
                move |_this, _e, _w, _cx| { /* M4: open inline edit */ },
                move |this, _e, _w, _cx| {
                    if let Some(app) = app_id.clone() {
                        this.bus().send(Input::MenuItem(format!("app:{app}")));
                    }
                },
            ));
        }
        col = col.child(list);
    } else {
        col = col.child(empty_state(tr(Key::NothingNeedsYou)));
    }
    col.into_any_element()
}

fn status_word(s: ApplicationStatus) -> &'static str {
    use ApplicationStatus as S;
    match s {
        S::Discovered => "Discovered",
        S::Evaluated => "Evaluated",
        S::Shortlisted => "Shortlisted",
        S::Preparing => "Preparing",
        S::AwaitingApproval => "Awaiting approval",
        S::Prepared => "Prepared",
        S::ReadyToSubmit => "Ready to submit",
        S::Submitting => "Submitting",
        S::Submitted => "Submitted",
        S::Unconfirmed => "Sent · unconfirmed",
        S::ManualHandoff => "Manual handoff",
        S::Assessment => "Assessment",
        S::Interview => "Interview",
        S::Offer => "Offer",
        S::Rejected => "Rejected",
        S::Skipped => "Skipped",
        S::Failed => "Failed",
        S::NeedsReview => "Needs review",
        S::Withdrawn => "Withdrawn",
        S::Closed => "Closed",
    }
}

fn status_kind(s: ApplicationStatus) -> &'static str {
    use ApplicationStatus as S;
    match s {
        S::Discovered => "discovered",
        S::Evaluated => "evaluated",
        S::Shortlisted => "shortlisted",
        S::Preparing => "preparing",
        S::AwaitingApproval => "awaiting_approval",
        S::Prepared => "prepared",
        S::ReadyToSubmit => "ready_to_submit",
        S::Submitting => "submitting",
        S::Submitted => "submitted",
        S::Unconfirmed => "unconfirmed",
        S::ManualHandoff => "manual_handoff",
        S::Assessment => "assessment",
        S::Interview => "interview",
        S::Offer => "offer",
        S::Rejected => "rejected",
        S::Skipped => "skipped",
        S::Failed => "failed",
        S::NeedsReview => "needs_review",
        S::Withdrawn => "withdrawn",
        S::Closed => "closed",
    }
}

fn applications(
    snap: &IslandSnapshot,
    bus: &Rc<Bus>,
    _cx: &mut Context<IslandView>,
) -> AnyElement {
    if snap.applications.is_empty() {
        return empty_state(tr(Key::NoApplications)).into_any_element();
    }
    let mut col = div().flex().flex_col().gap(px(6.));
    for a in &snap.applications {
        let bus = bus.clone();
        let id = a.id.to_string();
        col = col.child(
            div()
                .id(gpui::ElementId::Name(format!("app-row-{id}").into()))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(10.))
                .bg(rgb(theme::SURFACE))
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(theme::TEXT))
                                .child(SharedString::from(format!("{} — {}", a.company, a.role))),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(SharedString::from(
                                    a.location.clone().unwrap_or_default(),
                                )),
                        ),
                )
                .when_some(a.score, |d, s| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::ACCENT))
                            .child(SharedString::from(format!("{s}"))),
                    )
                })
                .child(status_badge(status_kind(a.status), status_word(a.status)))
                .on_click(move |_e, _w, _cx| {
                    bus.send(Input::MenuItem(format!("app:{id}")));
                }),
        );
    }
    col.into_any_element()
}

fn approvals(snap: &IslandSnapshot, cx: &mut Context<IslandView>) -> AnyElement {
    if snap.approvals.is_empty() {
        return empty_state(tr(Key::NoApprovals)).into_any_element();
    }
    let mut col = div().flex().flex_col().gap(px(8.));
    for a in &snap.approvals {
        let id = a.id.to_string();
        let app_id = a.application_id.map(|u| u.to_string());
        col = col.child(approval_card(
            a,
            cx,
            {
                let id = id.clone();
                move |this, _e, _w, _cx| {
                    this.bus().send(Input::MenuItem(format!("approve:{id}")));
                }
            },
            {
                let id = id.clone();
                move |this, _e, _w, _cx| {
                    this.bus().send(Input::MenuItem(format!("skip:{id}")));
                }
            },
            move |_this, _e, _w, _cx| { /* M4: inline edit */ },
            move |this, _e, _w, _cx| {
                if let Some(app) = app_id.clone() {
                    this.bus().send(Input::MenuItem(format!("app:{app}")));
                }
            },
        ));
    }
    col.into_any_element()
}

fn activity(snap: &IslandSnapshot) -> AnyElement {
    if snap.activity.is_empty() {
        return empty_state(tr(Key::NoActivity)).into_any_element();
    }
    let mut col = div().flex().flex_col().gap(px(2.));
    for e in &snap.activity {
        col = col.child(crate::ui::notification_row::notification_row(
            false,
            e.message.clone(),
            e.kind.clone(),
            e.at.format("%H:%M").to_string(),
        ));
    }
    col.into_any_element()
}

fn agent(snap: &IslandSnapshot, cx: &mut Context<IslandView>) -> AnyElement {
    let mut col = div().flex().flex_col().gap(px(12.));
    col = col.child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(rgb(theme::SURFACE))
            .child(agent_indicator(snap.agent.state))
            .child(
                div()
                    .ml_auto()
                    .text_size(px(11.))
                    .text_color(rgb(theme::MUTED))
                    .child(SharedString::from(format!(
                        "autonomy: {}",
                        snap.agent.autonomy
                    ))),
            ),
    );
    if let Some(current) = &snap.agent.current {
        col = col.child(
            div()
                .p(px(10.))
                .rounded(px(10.))
                .bg(rgb(theme::SURFACE))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(SharedString::from(word(snap.agent.state).to_uppercase())),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(current.clone())),
                ),
        );
    }
    let _ = cx;
    col.into_any_element()
}
