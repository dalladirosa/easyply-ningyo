//! Paints the Quick Log form (pen.dev "Quick Log Popover"): a header back to the overview,
//! the title with the daily-goal nudge, the fields, and Cancel / Save. State lives in
//! `quick_log::Form`; clicks go through `IslandView`.

use crate::island::quick_log::{
    goal_nudge, parse_date, Field, Form, SaveState, Stage, WorkArrangement, CURRENCY_PRESETS,
    DEFAULT_CURRENCY,
};
use crate::island::theme;
use crate::island::view::{IslandView, CARD_RADIUS};
use crate::island::{Goals, Input, MONO_FONT};
use crate::l10n::{tr, Key};
use crate::text_field::single_line_window;
use career_protocol::IslandSnapshot;
use gpui::{
    div, prelude::*, px, relative, rgb, rgba, svg, AbsoluteLength, AnyElement, Context, Div,
    ElementId, FontWeight, SharedString, Stateful,
};

const PAD_X: f32 = 16.;
/// Characters that fit a full-width input / a half-width one at 12 pt Sora.
const FULL_COLS: usize = 38;
const HALF_COLS: usize = 17;
const INPUT_HEIGHT: f32 = 31.;

pub fn quick_log_body(
    form: &Form,
    snap: Option<&IslandSnapshot>,
    goals: Goals,
    cx: &mut Context<IslandView>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        // gpui's default line height is ~1.6; the design assumes the font's natural ~1.25.
        .line_height(relative(1.25))
        .child(header(cx))
        .child(title(form, snap, goals))
        .child(fields(form, cx))
        .child(footer(form, cx).mt_auto())
        .into_any_element()
}

fn header(cx: &mut Context<IslandView>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .px(px(PAD_X))
        .pt(px(12.))
        .pb(px(10.))
        .border_b_1()
        .border_color(rgba(theme::HAIRLINE))
        .child(
            div()
                .id("log-back")
                .flex()
                .items_center()
                .gap(px(5.))
                .cursor_pointer()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.bus().send(Input::Escape);
                    cx.stop_propagation();
                }))
                .child(
                    svg()
                        .path("icons/lucide/arrow-left.svg")
                        .size(px(12.))
                        .text_color(rgb(theme::SECONDARY)),
                )
                .child(label(11., FontWeight::MEDIUM, theme::SECONDARY, tr(Key::Overview))),
        )
        .child(keycap("⌘N"))
}

fn title(form: &Form, snap: Option<&IslandSnapshot>, goals: Goals) -> Div {
    let today = chrono::Local::now().date_naive();
    let field_error = form.invalid.iter().find_map(|field| match field {
        Field::Location => Some(Key::InvalidLocation),
        Field::AnnualPay => Some(Key::InvalidAnnualPay),
        Field::Currency => Some(Key::InvalidCurrency),
        _ => None,
    });
    let notice = if form.save == SaveState::Failed { Some(Key::SaveFailed) } else { field_error };
    let (colour, line) = if let Some(notice) = notice {
        (theme::ERROR, tr(notice).to_string())
    } else {
        let sent_today = snap.and_then(|s| s.pipeline.momentum.last().copied()).unwrap_or(0);
        // An unreadable date is flagged on Save; until then the nudge assumes today.
        let applied_today = parse_date(&form.date.text, today).is_none_or(|d| d == today);
        (theme::INDIGO, goal_nudge(sent_today, goals.daily, applied_today))
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(4.))
        .px(px(PAD_X))
        .pt(px(12.))
        .pb(px(8.))
        .child(label(16., FontWeight::SEMIBOLD, theme::TEXT, tr(Key::LogApplication)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(dot(colour))
                .child(label(10., FontWeight::MEDIUM, colour, line)),
        )
}

fn fields(form: &Form, cx: &mut Context<IslandView>) -> Div {
    let half = |field, key, icon, placeholder, cx: &mut Context<IslandView>| {
        div()
            .flex_1()
            .min_w_0()
            .child(text_field(form, field, key, icon, placeholder, HALF_COLS, cx))
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(9.))
        .px(px(PAD_X))
        .pt(px(6.))
        .pb(px(14.))
        .child(text_field(
            form,
            Field::Company,
            Key::FieldCompany,
            Some("building-2"),
            Some(tr(Key::PlaceholderCompany)),
            FULL_COLS,
            cx,
        ))
        .child(text_field(
            form,
            Field::Role,
            Key::FieldRole,
            Some("briefcase"),
            Some(tr(Key::PlaceholderRole)),
            FULL_COLS,
            cx,
        ))
        .child(stages(form, cx))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(half(Field::Date, Key::FieldDate, Some("calendar"), None, cx))
                .child(half(
                    Field::Location,
                    Key::FieldLocation,
                    None,
                    Some(tr(Key::PlaceholderLocation)),
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(half(
                            Field::AnnualPay,
                            Key::FieldAnnualPay,
                            None,
                            Some(tr(Key::PlaceholderAnnualPay)),
                            cx,
                        ))
                        .child(half(Field::Currency, Key::FieldCurrency, None, Some(DEFAULT_CURRENCY), cx)),
                )
                .child(currency_presets(form, cx)),
        )
        .child(work_arrangements(form, cx))
        .child(text_field(
            form,
            Field::Url,
            Key::FieldJobUrl,
            Some("link"),
            Some(tr(Key::PlaceholderJobUrl)),
            FULL_COLS,
            cx,
        ))
        .child(text_field(
            form,
            Field::Note,
            Key::FieldQuickNote,
            Some("sticky-note"),
            Some(tr(Key::PlaceholderQuickNote)),
            FULL_COLS,
            cx,
        ))
}

/// A labelled input. The focused one turns white with an orange ring and caret; one the
/// last Save rejected keeps a red ring until edited.
fn text_field(
    form: &Form,
    field: Field,
    name: Key,
    icon: Option<&'static str>,
    placeholder: Option<&'static str>,
    cols: usize,
    cx: &mut Context<IslandView>,
) -> Div {
    let focused = form.focus == field;
    let invalid = form.invalid.contains(&field);
    let edit = form.edit(field).expect("text field has an editor");
    let ring = match (invalid, focused) {
        (true, _) => rgb(theme::ERROR).into(),
        (false, true) => rgb(theme::ACCENT).into(),
        (false, false) => rgba(theme::FIELD_LINE),
    };
    let caret = || div().w(px(1.5)).h(px(14.)).flex_none().bg(rgb(theme::ACCENT));
    let hint = placeholder.map(|text| label(12., FontWeight::NORMAL, theme::SECONDARY, text));
    let value = if edit.text.is_empty() {
        div().flex().items_center().when(focused, |d| d.child(caret())).children(hint)
    } else {
        let (shown, col) = single_line_window(&edit.text, edit.cursor, cols);
        let before: String = shown.chars().take(col).collect();
        let after: String = shown.chars().skip(col).collect();
        let weight = if focused { FontWeight::MEDIUM } else { FontWeight::NORMAL };
        div()
            .flex()
            .items_center()
            .font_weight(weight)
            .text_color(rgb(theme::TEXT))
            .child(before)
            .when(focused, |d| d.child(caret()))
            .child(after)
    };
    let input = div()
        .id(field_id(field))
        .flex()
        .items_center()
        .gap(px(7.))
        .h(px(INPUT_HEIGHT))
        .px(px(10.))
        .rounded(px(9.))
        .bg(rgb(if focused { theme::ON_ACCENT } else { theme::FIELD }))
        .border_color(ring)
        .cursor_text()
        .on_click(cx.listener(move |this, _e, _w, cx| {
            this.focus_log_field(field, cx);
            cx.stop_propagation();
        }))
        .children(icon.map(|icon| {
            svg()
                .path(SharedString::from(format!("icons/lucide/{icon}.svg")))
                .size(px(12.))
                .flex_none()
                .text_color(rgb(if focused { theme::ACCENT } else { theme::MUTED }))
        }))
        .child(
            value
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(12.)),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(label(10., FontWeight::SEMIBOLD, theme::SECONDARY, tr(name)))
        .child(with_border(input, if focused || invalid { 1.5 } else { 1. }))
}

fn currency_presets(form: &Form, cx: &mut Context<IslandView>) -> Div {
    let code = form.currency_code();
    div().flex().gap(px(4.)).children(CURRENCY_PRESETS.into_iter().map(|preset| {
        let selected = code.is_some_and(|code| preset.eq_ignore_ascii_case(code));
        choice_pill(preset, preset, selected, false)
            .on_click(cx.listener(move |this, _e, _w, cx| {
                this.select_log_currency(preset, cx);
                cx.stop_propagation();
            }))
    }))
}

fn work_arrangements(form: &Form, cx: &mut Context<IslandView>) -> Div {
    let focused = form.focus == Field::WorkArrangement;
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(label(10., FontWeight::SEMIBOLD, theme::SECONDARY, tr(Key::FieldWorkArrangement)))
        .child(div().flex().gap(px(6.)).children(
            WorkArrangement::ALL.into_iter().enumerate().map(|(index, arrangement)| {
                let selected = form.work_arrangement == arrangement;
                choice_pill(
                    ("log-arrangement", index),
                    arrangement.label(),
                    selected,
                    selected && focused,
                )
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.select_log_work_arrangement(arrangement, cx);
                    cx.stop_propagation();
                }))
            }),
        ))
}

fn choice_pill(
    id: impl Into<ElementId>,
    text: &'static str,
    selected: bool,
    focused: bool,
) -> Stateful<Div> {
    let pill = div()
        .id(id)
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_center()
        .h(px(27.))
        .rounded(px(8.))
        .cursor_pointer()
        .bg(rgb(if selected { theme::ON_ACCENT } else { theme::FIELD }))
        .border_color(if selected { rgb(theme::ACCENT).into() } else { rgba(theme::FIELD_LINE) })
        .hover(|s| s.border_color(rgb(theme::ACCENT)))
        .child(label(
            10.,
            if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM },
            if selected { theme::TEXT } else { theme::SECONDARY },
            text,
        ));
    with_border(pill, if focused { 1.5 } else { 1. })
}

fn stages(form: &Form, cx: &mut Context<IslandView>) -> Div {
    let focused = form.focus == Field::Stage;
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(label(10., FontWeight::SEMIBOLD, theme::SECONDARY, tr(Key::FieldStage)))
        .child(div().flex().gap(px(6.)).children(Stage::ALL.into_iter().map(|stage| {
            let selected = form.stage == stage;
            let colour = stage_colour(stage);
            let pill = div()
                .id(stage_id(stage))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .p(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .bg(if selected { rgba(colour << 8 | 0x1a) } else { rgb(theme::FIELD).into() })
                .border_color(if selected { rgb(colour).into() } else { rgba(theme::FIELD_LINE) })
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.select_log_stage(stage, cx);
                    cx.stop_propagation();
                }))
                .child(dot(colour))
                .child(label(
                    10.,
                    if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM },
                    if selected { colour } else { theme::SECONDARY },
                    stage.label(),
                ));
            with_border(pill, if selected && focused { 1.5 } else { 1. })
        })))
}

fn footer(form: &Form, cx: &mut Context<IslandView>) -> Div {
    let saving = form.save == SaveState::Saving;
    let save_label = tr(if saving { Key::Saving } else { Key::SaveApplication });
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .px(px(PAD_X))
        .pt(px(10.))
        .pb(px(12.))
        .bg(rgba(theme::FOOTER_WASH))
        .border_t_1()
        .border_color(rgba(theme::HAIRLINE))
        // Inside the card's 1 px border, so one point less than its radius.
        .rounded_b(px(CARD_RADIUS - 1.))
        .child(
            div()
                .id("log-cancel")
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.bus().send(Input::Escape);
                    cx.stop_propagation();
                }))
                .child(label(11., FontWeight::MEDIUM, theme::SECONDARY, tr(Key::Cancel)))
                .child(
                    label(9., FontWeight::NORMAL, theme::MUTED, "Esc").font_family(MONO_FONT),
                ),
        )
        .child(
            div()
                .id("log-save")
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(14.))
                .py(px(7.))
                .rounded(px(9.))
                .bg(rgb(theme::TEXT))
                .when(saving, |d| d.opacity(0.6))
                .when(!saving, |d| d.cursor_pointer())
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.submit_log(cx);
                    cx.stop_propagation();
                }))
                .child(label(11., FontWeight::SEMIBOLD, theme::BG, save_label))
                .child(
                    label(10., FontWeight::SEMIBOLD, theme::CTA_HINT, "↵").font_family(MONO_FONT),
                ),
        )
}

fn label(size: f32, weight: FontWeight, colour: u32, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(rgb(colour))
        .whitespace_nowrap()
        .child(text.into())
}

fn keycap(text: &'static str) -> Div {
    div()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(5.))
        .bg(rgba(theme::KEYCAP))
        .child(label(10., FontWeight::MEDIUM, theme::SECONDARY, text).font_family(MONO_FONT))
}

fn dot(colour: u32) -> Div {
    div().size(px(5.)).flex_none().rounded_full().bg(rgb(colour))
}

/// gpui's border helpers stop at whole points; the focus ring is 1.5.
fn with_border<E: Styled>(mut el: E, width: f32) -> E {
    let w = Some(AbsoluteLength::Pixels(px(width)));
    let edges = &mut el.style().border_widths;
    (edges.top, edges.right, edges.bottom, edges.left) = (w, w, w, w);
    el
}

/// The hover card's funnel colours, so a stage reads the same in both.
fn stage_colour(stage: Stage) -> u32 {
    match stage {
        Stage::Applied => theme::INDIGO,
        Stage::Screen => theme::WARNING,
        Stage::Interview => theme::ACCENT,
        Stage::Offer => theme::SUCCESS,
    }
}

fn field_id(field: Field) -> &'static str {
    match field {
        Field::Company => "log-company",
        Field::Role => "log-role",
        Field::Stage => unreachable!("stage has no text input"),
        Field::Date => "log-date",
        Field::Location => "log-location",
        Field::AnnualPay => "log-annual-pay",
        Field::Currency => "log-currency",
        Field::Url => "log-url",
        Field::Note => "log-note",
        Field::WorkArrangement => unreachable!("work arrangement has no text input"),
    }
}

fn stage_id(stage: Stage) -> &'static str {
    match stage {
        Stage::Applied => "log-stage-applied",
        Stage::Screen => "log-stage-screen",
        Stage::Interview => "log-stage-interview",
        Stage::Offer => "log-stage-offer",
    }
}
