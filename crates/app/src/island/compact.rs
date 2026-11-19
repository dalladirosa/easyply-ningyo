//! The compact card (360×212): what fits without asking — status, today's counters, the
//! latest event, and the first pending approvals with their Approve/Skip.

use crate::island::{Bus, Input, Tab};
use crate::l10n::{plural, tr, Key};
use crate::island::theme;
use crate::island::view::IslandView;
use crate::ui::agent_indicator::agent_indicator;
use career_protocol::IslandSnapshot;
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, IntoElement, SharedString};
use std::rc::Rc;

/// Up to three pending approvals show on the compact card; the rest hide behind "+N more".
const COMPACT_APPROVALS: usize = 3;

fn stat(n: u32, one: &'static str, other: &'static str) -> SharedString {
    format!("{n} {}", plural(n, one, other)).into()
}

pub fn compact_body(
    snap: Option<&IslandSnapshot>,
    bus: &Rc<Bus>,
    cx: &mut Context<IslandView>,
) -> AnyElement {
    let Some(snap) = snap else {
        return empty_card();
    };

    // -- header: agent state + demo chip + pin -------------------------------------
    let mut header = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(agent_indicator(snap.agent.state));
    if snap.demo {
        header = header.child(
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
    header = header.child(
        div()
            .ml_auto()
            .id("pin")
            .px(px(4.))
            .text_size(px(12.))
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .child("◐")
            .on_click(cx.listener(|this, _e, _w, _cx| {
                this.bus().send(Input::PinToggled);
            })),
    );

    // -- stats line ----------------------------------------------------------------
    let t = &snap.today;
    let stats = div()
        .flex()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .child(stat(t.discovered, "discovered", "discovered"))
        .child("·")
        .child(stat(t.matched, "matched", "matched"))
        .child("·")
        .child(stat(t.submitted_confirmed, "sent", "sent"));
    let stats = if t.approvals_pending > 0 {
        stats
            .child("·")
            .child(
                div().text_color(rgb(theme::ACCENT)).child(stat(
                    t.approvals_pending,
                    "approval",
                    "approvals",
                )),
            )
    } else {
        stats
    };

    // -- latest event --------------------------------------------------------------
    let latest = snap.latest.as_ref().map(|l| {
        div()
            .flex()
            .gap(px(6.))
            .text_size(px(12.))
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .child(tr(Key::LatestEvent)),
            )
            .child(
                div()
                    .text_color(rgb(theme::TEXT))
                    .child(SharedString::from(l.message.clone())),
            )
    });

    // -- approvals -----------------------------------------------------------------
    let mut list = div().flex().flex_col().gap(px(4.));
    let shown = snap.approvals.iter().take(COMPACT_APPROVALS);
    let mut count = 0usize;
    for a in shown {
        count += 1;
        let id = a.id.to_string();
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(3.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(format!(
                            "{} — {}",
                            a.company, a.question
                        ))),
                )
                .child(
                    mini_btn("approve", tr(Key::Approve), true).on_click({
                        let bus = bus.clone();
                        let id = id.clone();
                        move |_e, _w, _cx| {
                            bus.send(Input::MenuItem(format!("approve:{id}")));
                        }
                    }),
                )
                .child(mini_btn("skip", tr(Key::Skip), false).on_click({
                    let bus = bus.clone();
                    move |_e, _w, _cx| {
                        bus.send(Input::MenuItem(format!("skip:{id}")));
                    }
                })),
        );
    }
    let extra = snap.approvals.len().saturating_sub(count);
    if extra > 0 {
        list = list.child(
            div()
                .id("approvals-more")
                .pt(px(1.))
                .text_size(px(11.))
                .cursor_pointer()
                .text_color(rgb(theme::ACCENT))
                .child(SharedString::from(format!("+{extra} more")))
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.set_tab(Tab::Approvals, cx);
                    this.bus().send(Input::CardClicked);
                })),
        );
    }
    if snap.approvals.is_empty() && snap.latest.is_none() {
        list = list.child(
            div()
                .pt(px(4.))
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::NothingNeedsYou)),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .size_full()
        .child(header)
        .child(stats)
        .children(latest)
        .child(list)
        .child(
            div()
                .mt_auto()
                .pt(px(4.))
                .border_t_1()
                .border_color(rgb(theme::DIVIDER))
                .text_size(px(10.))
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::SubmitOnlyByYou)),
        )
        .into_any_element()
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

fn mini_btn(id: &'static str, label: &'static str, primary: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(gpui::ElementId::Name(format!("mini-{id}").into()))
        .px(px(7.))
        .py(px(1.))
        .rounded(px(6.))
        .text_size(px(11.))
        .cursor_pointer()
        .when(primary, |d| {
            d.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT))
        })
        .when(!primary, |d| {
            d.bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT))
        })
        .child(label)
}
