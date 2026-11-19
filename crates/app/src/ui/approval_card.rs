//! One approval as a card: question, proposed answer with its source badge, explanation,
//! the allowed-action sentence, and Edit / Approve / Skip / View application buttons.

use career_protocol::{AnswerSource, ApprovalSummary};
use gpui::{div, prelude::*, px, rgb, Context, Div, IntoElement, ParentElement, SharedString, Window};
use crate::island::theme;
use crate::l10n::{tr, Key};

/// The source badge's (label, colour).
fn badge(source: AnswerSource) -> (&'static str, u32) {
    match source {
        AnswerSource::AiSuggestion => (tr(Key::ApprovalBadgeAi), theme::ACCENT),
        AnswerSource::VerifiedFact => (tr(Key::ApprovalBadgeVerified), theme::SUCCESS),
        AnswerSource::UserPreference => (tr(Key::ApprovalBadgePreference), theme::SUCCESS),
        AnswerSource::SavedAnswer => (tr(Key::ApprovalBadgeSaved), theme::MUTED),
        AnswerSource::None => (tr(Key::ApprovalBadgeNone), theme::MUTED),
    }
}

fn btn(id: &'static str, label: &'static str, primary: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(10.))
        .py(px(4.))
        .rounded(px(7.))
        .text_size(px(12.))
        .cursor_pointer()
        .when(primary, |d| d.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT)))
        .when(!primary, |d| {
            d.bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT))
        })
        .child(label)
}

/// Renders the card; `on_*` are entity listeners of the caller (`this` = the island view).
/// `approval_id` keys the click handlers to this card.
pub fn approval_card<V: 'static>(
    a: &ApprovalSummary,
    cx: &mut Context<V>,
    on_approve: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
    on_skip: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
    on_edit: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
    on_view: impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    let (badge_label, badge_color) = badge(a.answer_source);
    let answer = a
        .proposed_answer
        .clone()
        .unwrap_or_else(|| "—".to_string());
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .rounded(px(12.))
        .bg(rgb(theme::SURFACE))
        .border_1()
        .border_color(rgb(theme::DIVIDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(format!("{} — {}", a.company, a.role))),
                )
                .child(
                    div()
                        .ml_auto()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(SharedString::from(a.question.clone())),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(theme::TEXT))
                        .child(SharedString::from(answer)),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded_full()
                        .text_size(px(10.))
                        .text_color(rgb(badge_color))
                        .border_1()
                        .border_color(rgb(badge_color))
                        .child(badge_label),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(SharedString::from(a.explanation.clone())),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(tr(Key::ApprovalFillSentence)),
        );
    card = card.child(
        div()
            .flex()
            .gap(px(8.))
            .pt(px(2.))
            .child(btn("appr-approve", tr(Key::Approve), true).on_click(cx.listener(on_approve)))
            .child(btn("appr-skip", tr(Key::Skip), false).on_click(cx.listener(on_skip)))
            .child(btn("appr-edit", tr(Key::Edit), false).on_click(cx.listener(on_edit)))
            .child(
                btn("appr-view", tr(Key::ViewApplication), false)
                    .ml_auto()
                    .on_click(cx.listener(on_view)),
            ),
    );
    card
}
