//! The agent dot + words ("working", "paused", "idle"), used on cards and pages.

use career_protocol::AgentState;
use gpui::{div, prelude::*, px, rgb, Div, SharedString};
use crate::island::theme;

fn color(state: AgentState) -> u32 {
    use AgentState as S;
    match state {
        S::Error => theme::ERROR,
        S::Paused => theme::WARNING,
        S::Searching | S::Evaluating | S::Preparing | S::Submitting | S::Monitoring => {
            theme::ACCENT
        }
        S::AwaitingApproval => theme::WARNING,
        S::Idle => theme::MUTED,
    }
}

pub fn word(state: AgentState) -> &'static str {
    use AgentState as S;
    match state {
        S::Idle => "idle",
        S::Searching => "searching",
        S::Evaluating => "evaluating",
        S::Preparing => "preparing",
        S::AwaitingApproval => "waiting for approval",
        S::Submitting => "submitting",
        S::Monitoring => "watching mail",
        S::Paused => "paused",
        S::Error => "error",
    }
}

/// `agent_indicator(state)` → ● followed by the word. Animation is the caller's (Working pulses
/// while reduced motion is off).
pub fn agent_indicator(state: AgentState) -> Div {
    let c = color(state);
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(7.))
                .rounded_full()
                .bg(rgb(c))
                .flex_none(),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child(SharedString::from(word(state))),
        )
}
