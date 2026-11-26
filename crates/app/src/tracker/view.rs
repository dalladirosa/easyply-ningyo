//! Paints the tracker: sidebar (search, sections, momentum), workspace (toolbar, KPIs,
//! table or board) and the inspector for the selected application.

use super::model::{Filter, Goal, Milestone, Nav, Row, Stage, PIPELINE};
use super::theme::{self as t, ink, tint};
use super::{Layout, TrackerWindow};
use crate::text_field::single_line_window;
use career_protocol::ApplicationStatus;
use gpui::{
    div, ease_out_quint, img, prelude::*, px, relative, rgb, svg, Animation, AnimationExt,
    AnyElement, Context, Div, FontWeight, Hsla, MouseButton, Rgba, SharedString, Svg, Window,
};
use std::time::Duration;

/// Window open: each column fades in with a small rise, a beat after the one to its left.
/// The curve matches the island's card morph.
const ENTER_MS: u64 = 220;
const ENTER_STAGGER_MS: u64 = 40;
const ENTER_RISE: f32 = 4.;
/// Table ↔ Board: the new layout fades in instead of popping.
const SWITCH_MS: u64 = 150;
/// The Move Stage menu's fade and rise.
const MENU_MS: u64 = 150;

/// Search text shown at most this many chars wide; the window follows the caret.
const SEARCH_COLS: usize = 22;

fn text(size: f32, weight: FontWeight, color: impl Into<Hsla>) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
}

fn mono(size: f32, weight: FontWeight, color: impl Into<Hsla>) -> Div {
    text(size, weight, color).font_family(t::MONO)
}

/// Small-caps section label ("MOMENTUM", "NEXT STEP").
fn key(label: &'static str) -> Div {
    text(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(label)
}

fn icon(path: &'static str, size: f32, color: u32) -> Svg {
    svg().path(path).size(px(size)).flex_none().text_color(rgb(color))
}

fn dot(size: f32, color: Rgba) -> Div {
    div().size(px(size)).flex_none().rounded_full().bg(color)
}

fn divider() -> Div {
    div().h(px(1.)).flex_none().bg(ink(0x12))
}

fn date(at: chrono::DateTime<chrono::Local>) -> String {
    at.format("%b %d").to_string()
}

/// Stage pill showing `label` in the stage's colour; `large` is the inspector's.
fn pill(stage: Stage, label: &str, large: bool) -> Div {
    let tone = stage.tone();
    let (pad, gap, dot_size, size, alpha) = if large {
        (9., 5., 5., 10., 0x20)
    } else {
        (8., 4., 4.5, 9.5, 0x1a)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(gap))
        .px(px(pad))
        .py(px(3.))
        .rounded_full()
        .bg(tint(t::tone(tone), alpha))
        .child(dot(dot_size, rgb(t::tone(tone))))
        .child(
            text(size, FontWeight::SEMIBOLD, rgb(t::tone_text(tone)))
                .child(SharedString::from(label.to_string())),
        )
}

/// Four pipeline dots, filled up to the stage.
fn progress(stage: Stage) -> Div {
    let filled = stage.progress();
    let color = t::tone(stage.tone());
    div().flex().items_center().gap(px(4.)).children(
        (0..PIPELINE.len())
            .map(|i| dot(5.5, if i < filled { rgb(color) } else { ink(0x1a) })),
    )
}

fn next_step_cell(row: &Row, size: f32) -> Div {
    if row.next.urgent {
        mono(size, FontWeight::SEMIBOLD, rgb(t::tone_text(row.stage.tone())))
    } else {
        mono(size, FontWeight::NORMAL, rgb(t::INK_2))
    }
    .truncate()
    .child(row.next.short.clone())
}

/// Hover-card colours: four orange strengths, where meeting the daily goal is the third.
fn heat_cell(sent: u32, daily_goal: u32) -> Div {
    div()
        .w(px(9.))
        .h(px(7.))
        .flex_none()
        .rounded(px(2.))
        .bg(gpui::rgba(crate::island::compact::heat(sent, daily_goal)))
}

fn goal_bar(label: &'static str, goal: Goal, color: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .justify_between()
                .child(text(9.5, FontWeight::MEDIUM, rgb(t::INK_2)).child(label))
                .child(
                    mono(9.5, FontWeight::SEMIBOLD, rgb(t::INK))
                        .child(format!("{}/{}", goal.done, goal.goal)),
                ),
        )
        .child(
            div()
                .h(px(3.))
                .rounded_full()
                .overflow_hidden()
                .bg(ink(0x10))
                .child(
                    div()
                        .h_full()
                        .w(relative(goal.fraction()))
                        .rounded_full()
                        .bg(rgb(color)),
                ),
        )
}

fn nav_icon(nav: Nav) -> &'static str {
    match nav {
        Nav::All => "icons/lucide/layers.svg",
        Nav::Upcoming => "icons/lucide/calendar.svg",
        Nav::Interviews => "icons/lucide/message-square.svg",
        Nav::Offers => "icons/lucide/sparkles.svg",
        Nav::Archived => "icons/lucide/archive.svg",
    }
}

/// Column `ix`'s entrance when the window opens. Plays once per window: the element state
/// behind the id outlives re-renders. Reduce Motion keeps the fade and drops the rise.
fn enter(column: Div, ix: usize, reduce_motion: bool) -> impl IntoElement {
    let fade = Animation::new(Duration::from_millis(ENTER_MS)).with_easing(ease_out_quint());
    let mut steps = Vec::with_capacity(2);
    if ix > 0 {
        // gpui has no delay; a leading step that holds the column hidden staggers it.
        steps.push(Animation::new(Duration::from_millis(ix as u64 * ENTER_STAGGER_MS)));
    }
    steps.push(fade);
    let last = steps.len() - 1;
    column
        .relative()
        .with_animations(("tracker-enter", ix), steps, move |el, step, delta| {
            if step < last {
                return el.opacity(0.);
            }
            let el = el.opacity(delta);
            if reduce_motion {
                el
            } else {
                el.top(px((1. - delta) * ENTER_RISE))
            }
        })
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduce = self.reduce_motion;
        div()
            .id("tracker")
            .size_full()
            .flex()
            .bg(rgb(t::SURFACE))
            .font_family(t::SANS)
            .text_color(rgb(t::INK))
            // gpui's default line height is ~1.6; the design's text boxes are ~1.25.
            .line_height(relative(1.25))
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(enter(self.sidebar(window, cx), 0, reduce))
            .child(enter(self.workspace(cx), 1, reduce))
            .child(enter(self.inspector(cx), 2, reduce))
    }
}

impl TrackerWindow {
    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .w(px(214.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(14.))
            .bg(rgb(t::SIDEBAR))
            .border_r_1()
            .border_color(ink(0x14))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    // The native traffic lights sit on the left of this row.
                    .child(
                        div()
                            .h(px(17.))
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap(px(5.))
                            .child(img("brand/workcat.svg").w(px(14.96)).h(px(17.)).flex_none())
                            .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child("WorkCat")),
                    )
                    .child(self.search_box(window, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .children(Nav::ALL.map(|nav| self.nav_item(nav, cx))),
                    )
                    .child(self.momentum_card()),
            )
            .child(
                div()
                    .id("log-application")
                    .flex()
                    .justify_center()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .bg(rgb(t::INK))
                    .cursor_pointer()
                    .hover(|s| s.bg(tint(t::INK, 0xe0)))
                    .child(icon("icons/plus.svg", 12., t::SURFACE))
                    .child(text(11., FontWeight::SEMIBOLD, rgb(t::SURFACE)).child("Log Application"))
                    .on_click(cx.listener(|this, _, _, _| this.log_application())),
            )
    }

    fn search_box(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.search_focus.is_focused(window);
        let target = self.search_focus.clone();
        let field = if self.search.text.is_empty() && !focused {
            text(11., FontWeight::NORMAL, rgb(t::INK_3)).child("Search…")
        } else {
            let (shown, col) = single_line_window(&self.search.text, self.search.cursor, SEARCH_COLS);
            let (before, after): (String, String) = {
                let chars: Vec<char> = shown.chars().collect();
                let at = col.min(chars.len());
                (chars[..at].iter().collect(), chars[at..].iter().collect())
            };
            text(11., FontWeight::NORMAL, rgb(t::INK))
                .flex()
                .items_center()
                .child(before)
                .when(focused, |d| {
                    d.child(div().w(px(1.5)).h(px(13.)).flex_none().bg(rgb(t::ACCENT)))
                })
                .child(after)
        };
        div()
            .id("search")
            .flex()
            .justify_between()
            .items_center()
            .px(px(9.))
            .py(px(7.))
            .rounded(px(8.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(if focused { tint(t::ACCENT, 0x66) } else { ink(0x16) })
            .cursor_text()
            .track_focus(&self.search_focus)
            .on_click(cx.listener(move |_, _, window, cx| {
                window.focus(&target);
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::type_search))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("icons/lucide/search.svg", 11., t::INK_3))
                    .child(field),
            )
            .child(mono(9., FontWeight::MEDIUM, rgb(t::INK_3)).child("⌘K"))
    }

    fn nav_item(&self, nav: Nav, cx: &mut Context<Self>) -> impl IntoElement {
        let on = nav == self.nav;
        let count = self.model.count(nav);
        let marker = match nav {
            Nav::Upcoming if count > 0 => Some(t::ACCENT),
            Nav::Offers if count > 0 => Some(t::TEAL),
            _ => None,
        };
        div()
            .id(nav.label())
            .flex()
            .justify_between()
            .items_center()
            .px(px(9.))
            .py(px(7.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(on, |d| d.bg(tint(t::ACCENT, 0x1a)))
            .when(!on, |d| d.hover(|s| s.bg(ink(0x08))))
            .on_click(cx.listener(move |this, _, _, cx| this.set_nav(nav, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(icon(nav_icon(nav), 12., if on { t::ACCENT } else { t::INK_2 }))
                    .child(if on {
                        text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(nav.label())
                    } else {
                        text(11., FontWeight::NORMAL, rgb(t::INK_2)).child(nav.label())
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .when_some(marker, |d, c| d.child(dot(5., rgb(c))))
                    .child(if on {
                        mono(10., FontWeight::SEMIBOLD, rgb(t::ACCENT)).child(count.to_string())
                    } else {
                        mono(10., FontWeight::NORMAL, rgb(t::INK_3)).child(count.to_string())
                    }),
            )
    }

    fn momentum_card(&self) -> Div {
        let m = &self.model.momentum;
        let half = m.days.len() / 2;
        let heat_row = |cells: &[u32]| {
            div()
                .flex()
                .justify_between()
                .children(cells.iter().map(|n| heat_cell(*n, m.daily.goal)))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .p(px(11.))
            .rounded(px(11.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(ink(0x14))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(key("MOMENTUM"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .child(icon("icons/flame.svg", 10., t::ACCENT))
                            .child(
                                mono(9.5, FontWeight::SEMIBOLD, rgb(t::ACCENT))
                                    .child(format!("{}d", m.streak)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(heat_row(&m.days[..half]))
                    .child(heat_row(&m.days[half..])),
            )
            .child(goal_bar("Daily", m.daily, t::INDIGO))
            .child(goal_bar("Weekly", m.weekly, t::TEAL))
    }

    fn workspace(&self, cx: &mut Context<Self>) -> Div {
        let body = match self.layout {
            Layout::Table => self.table(cx).into_any_element(),
            Layout::Board => self.board(cx).into_any_element(),
        };
        let body = div().flex_1().min_h_0().flex().flex_col().child(body);
        // The first layout arrives with the window's entrance; only switches crossfade.
        let body = if self.layout_switches == 0 {
            body.into_any_element()
        } else {
            body.with_animation(
                ("tracker-layout", self.layout_switches),
                Animation::new(Duration::from_millis(SWITCH_MS)).with_easing(ease_out_quint()),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t::SURFACE))
            .child(self.toolbar(cx))
            .child(self.kpi_bar(cx))
            .child(body)
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let segment = |layout: Layout, label: &'static str, cx: &mut Context<Self>| {
            let on = self.layout == layout;
            div()
                .id(label)
                .px(px(9.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(t::SURFACE)))
                .child(if on {
                    text(10., FontWeight::SEMIBOLD, rgb(t::INK)).child(label)
                } else {
                    text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(label)
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_layout(layout, cx)))
        };
        div()
            .flex()
            .justify_between()
            .items_center()
            .pt(px(14.))
            .px(px(20.))
            .pb(px(12.))
            .border_b_1()
            .border_color(ink(0x12))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).child(self.nav.label()))
                    .child(
                        text(10.5, FontWeight::NORMAL, rgb(t::INK_3))
                            .child(self.model.subtitle.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(px(8.))
                            .bg(rgb(t::CHIP))
                            .border_1()
                            .border_color(ink(0x12))
                            .child(segment(Layout::Table, "Table", cx))
                            .child(segment(Layout::Board, "Board", cx)),
                    )
                    .child(
                        div()
                            .id("log")
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(11.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .bg(rgb(t::ACCENT))
                            .cursor_pointer()
                            .hover(|s| s.bg(tint(t::ACCENT, 0xe0)))
                            .child(icon("icons/plus.svg", 11., t::SURFACE))
                            .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::SURFACE)).child("Log"))
                            .on_click(cx.listener(|this, _, _, _| this.log_application())),
                    ),
            )
    }

    fn kpi_bar(&self, cx: &mut Context<Self>) -> Div {
        let k = self.model.kpis;
        let stat = |color: u32, value: u32, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(dot(5., rgb(color)))
                .child(mono(12., FontWeight::BOLD, rgb(t::INK)).child(value.to_string()))
                .child(text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).child(label))
        };
        let chips = Filter::ALL.map(|filter| {
            let on = filter == self.filter;
            div()
                .id(filter.label())
                .px(px(8.))
                .py(px(3.))
                .rounded_full()
                .cursor_pointer()
                .bg(rgb(if on { t::INK } else { t::CHIP }))
                .child(if on {
                    text(9.5, FontWeight::SEMIBOLD, rgb(t::SURFACE)).child(filter.label())
                } else {
                    text(9.5, FontWeight::MEDIUM, rgb(t::INK_2)).child(filter.label())
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter, cx)))
        });
        div()
            .flex()
            .justify_between()
            .items_center()
            .px(px(20.))
            .py(px(10.))
            .border_b_1()
            .border_color(ink(0x10))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .child(stat(t::INDIGO, k.sent, "Sent"))
                    .child(stat(t::AMBER, k.active, "Active"))
                    .child(stat(t::ACCENT, k.interviews, "Interview"))
                    .child(stat(t::TEAL, k.offers, "Offers")),
            )
            .child(div().flex().gap(px(4.)).children(chips))
    }

    fn visible_rows(&self) -> Vec<&Row> {
        self.model
            .visible(self.nav, self.filter, &self.search.text)
            .collect()
    }

    fn empty_note(&self) -> Div {
        let query = self.search.text.trim();
        let note = if query.is_empty() {
            "Nothing here yet.".to_string()
        } else {
            format!("No applications match “{query}”.")
        };
        text(11., FontWeight::NORMAL, rgb(t::INK_3)).p(px(20.)).child(note)
    }

    fn table(&self, cx: &mut Context<Self>) -> Div {
        const STAGE_W: f32 = 104.;
        const PROGRESS_W: f32 = 74.;
        const NEXT_W: f32 = 104.;
        const COMP_W: f32 = 60.;
        let rows = self.visible_rows();
        let header = div()
            .flex()
            .items_center()
            .px(px(20.))
            .py(px(8.))
            .bg(rgb(t::PANEL))
            .border_b_1()
            .border_color(ink(0x10))
            .child(key("COMPANY & ROLE").flex_1().min_w_0())
            .child(key("STAGE").w(px(STAGE_W)).flex_none())
            .child(key("PROGRESS").w(px(PROGRESS_W)).flex_none())
            .child(key("NEXT STEP").w(px(NEXT_W)).flex_none())
            .child(key("COMP").w(px(COMP_W)).flex_none().text_right());
        let body: AnyElement = if rows.is_empty() {
            self.empty_note().into_any_element()
        } else {
            div()
                .id("rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows.into_iter().map(|r| {
                    let on = self.selected == Some(r.id);
                    let id = r.id;
                    div()
                        .id(r.id)
                        .flex()
                        .items_center()
                        .pr(px(20.))
                        .py(px(10.))
                        .border_b_1()
                        .border_color(ink(0x0e))
                        .cursor_pointer()
                        .when(on, |d| d.pl(px(17.)).border_l(px(3.)).bg(tint(t::ACCENT, 0x12)))
                        .when(!on, |d| d.pl(px(20.)).hover(|s| s.bg(ink(0x05))))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(Some(id), window, cx)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    text(12., FontWeight::SEMIBOLD, rgb(t::INK))
                                        .truncate()
                                        .child(r.company.clone()),
                                )
                                .child(
                                    text(10., FontWeight::NORMAL, rgb(t::INK_2))
                                        .truncate()
                                        .child(r.role.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(STAGE_W))
                                .flex_none()
                                .flex()
                                .child(pill(r.stage, &r.stage_label, false)),
                        )
                        .child(progress(r.stage).w(px(PROGRESS_W)).flex_none())
                        .child(next_step_cell(r, 10.).w(px(NEXT_W)).flex_none())
                        .child(match &r.comp {
                            Some(c) => mono(10.5, FontWeight::SEMIBOLD, rgb(t::INK))
                                .child(c.short.clone()),
                            None => mono(10.5, FontWeight::NORMAL, rgb(t::INK_3)).child("—"),
                        }
                        .w(px(COMP_W))
                        .flex_none()
                        .text_right())
                }))
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }

    /// One column per stage present, in pipeline order.
    fn board(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.visible_rows();
        if rows.is_empty() {
            return self.empty_note().into_any_element();
        }
        let mut stages: Vec<Stage> = rows.iter().map(|r| r.stage).collect();
        stages.sort();
        stages.dedup();
        let columns = stages.into_iter().map(|stage| {
            let cards: Vec<&Row> = rows.iter().copied().filter(|r| r.stage == stage).collect();
            div()
                .w(px(196.))
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(pill(stage, stage.label(), false))
                        .child(
                            mono(10., FontWeight::NORMAL, rgb(t::INK_3))
                                .child(cards.len().to_string()),
                        ),
                )
                .children(cards.into_iter().map(|r| {
                    let on = self.selected == Some(r.id);
                    let id = r.id;
                    div()
                        .id(r.id)
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(rgb(if on { t::SURFACE } else { t::PANEL }))
                        .border_1()
                        .border_color(if on { tint(t::ACCENT, 0x80) } else { ink(0x10) })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(Some(id), window, cx)
                        }))
                        .child(
                            text(12., FontWeight::SEMIBOLD, rgb(t::INK))
                                .truncate()
                                .child(r.company.clone()),
                        )
                        .child(
                            text(10., FontWeight::NORMAL, rgb(t::INK_2))
                                .truncate()
                                .child(r.role.clone()),
                        )
                        .child(next_step_cell(r, 10.).mt(px(4.)))
                }))
        });
        div()
            .id("board")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .flex()
            .items_start()
            .gap(px(12.))
            .p(px(20.))
            .children(columns)
            .into_any_element()
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let panel = div()
            .w(px(266.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(16.))
            .bg(rgb(t::PANEL))
            .border_l_1()
            .border_color(ink(0x14));
        let Some(r) = self.selected.and_then(|id| self.model.row(id)) else {
            return panel.justify_center().items_center().child(
                text(11., FontWeight::NORMAL, rgb(t::INK_3))
                    .child("Select an application to see its details."),
            );
        };
        let tone = r.stage.tone();
        let accent = t::tone(tone);
        let header = div()
            .flex()
            .justify_between()
            .items_center()
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .size(px(32.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .items_center()
                            .rounded(px(9.))
                            .bg(tint(accent, 0x1f))
                            .border_1()
                            .border_color(tint(accent, 0x38))
                            .child(
                                text(14., FontWeight::BOLD, rgb(t::tone_text(tone)))
                                    .child(r.initial()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(1.))
                            .child(
                                text(14., FontWeight::SEMIBOLD, rgb(t::INK))
                                    .truncate()
                                    .child(r.company.clone()),
                            )
                            .child(
                                text(10.5, FontWeight::NORMAL, rgb(t::INK_2))
                                    .truncate()
                                    .child(r.role.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .id("close")
                    .flex_none()
                    .cursor_pointer()
                    .child(icon("icons/lucide/x.svg", 13., t::INK_3))
                    .on_click(cx.listener(|this, _, window, cx| this.select(None, window, cx))),
            );
        let status = div()
            .flex()
            .justify_between()
            .items_center()
            .child(pill(r.stage, &r.stage_label, true))
            .when_some(r.location.clone(), |d, loc| {
                d.child(text(10., FontWeight::NORMAL, rgb(t::INK_3)).truncate().child(loc))
            });
        // An offer's pay is the package on the table; before that it's the posting's range.
        let money = match &r.comp {
            Some(c) => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(key(if r.stage == Stage::Offer { "OFFER PACKAGE" } else { "COMPENSATION" }))
                .child(mono(15., FontWeight::BOLD, rgb(t::INK)).child(c.long.clone()))
                .when_some(c.detail.clone(), |d, detail| {
                    d.child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(detail))
                }),
            None => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(key("MATCH SCORE"))
                .child(mono(15., FontWeight::BOLD, rgb(t::INK)).child(match r.score {
                    Some(s) => format!("{s}%"),
                    None => "Not scored yet".to_string(),
                }))
                .child(
                    text(10., FontWeight::NORMAL, rgb(t::INK_2))
                        .child(format!("Updated {}", date(r.updated))),
                ),
        };
        let next = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .p(px(10.))
            .rounded(px(9.))
            .bg(tint(accent, 0x14))
            .border_1()
            .border_color(tint(accent, 0x30))
            .child(text(8.5, FontWeight::BOLD, rgb(t::tone_text(tone))).child("NEXT ACTION"))
            .child(text(11., FontWeight::MEDIUM, rgb(t::INK)).child(r.next.long.clone()));
        let notes = r.notes.clone().map(|n| {
            div().flex().flex_col().gap(px(3.)).child(key("NOTES")).child(
                text(10.5, FontWeight::NORMAL, rgb(t::INK_2))
                    .line_height(relative(1.45))
                    .child(n),
            )
        });
        panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(header)
                    .child(status)
                    .child(divider())
                    .child(money)
                    .child(divider())
                    .child(timeline(&r.timeline))
                    .child(divider())
                    .child(next)
                    .children(notes),
            )
            .child(self.inspector_actions(r, cx))
    }

    /// "Move Stage" (with its menu above it) and "Open ↗".
    fn inspector_actions(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        let move_stage = div()
            .id("move-stage")
            .flex_1()
            .flex()
            .justify_center()
            .items_center()
            .p(px(8.))
            .rounded(px(8.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(ink(0x1e))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(t::CHIP)))
            .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::INK)).child("Move Stage"))
            .on_click(cx.listener(|this, _, _, cx| this.set_move_menu(!this.move_menu, cx)));
        let open = div()
            .id("open")
            .flex_1()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .p(px(8.))
            .rounded(px(8.))
            .bg(rgb(t::INK))
            .cursor_pointer()
            .hover(|s| s.bg(tint(t::INK, 0xe0)))
            .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::SURFACE)).child("Open"))
            .child(
                div()
                    .size(px(11.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .rounded(px(2.))
                    .bg(rgb(t::SURFACE))
                    .child(icon("icons/arrow-up-right.svg", 9., t::INK)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_selected(cx)));
        div()
            .relative()
            .flex()
            .gap(px(7.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.move_menu {
                    this.set_move_menu(false, cx)
                }
            }))
            .child(move_stage)
            .child(open)
            .when(self.move_menu, |d| d.child(self.move_menu(r.status, cx)))
    }

    /// Pipeline and closing stages a user moves to by hand (all accepted by the server's
    /// `PATCH /v1/applications/{id}`), opening upward from the button.
    fn move_menu(&self, current: ApplicationStatus, cx: &mut Context<Self>) -> impl IntoElement {
        use ApplicationStatus as S;
        const OPTIONS: [ApplicationStatus; 6] =
            [S::Submitted, S::Assessment, S::Interview, S::Offer, S::Rejected, S::Withdrawn];
        let reduce = self.reduce_motion;
        div()
            .absolute()
            .left_0()
            .bottom(px(36.))
            .w(px(160.))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(10.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(ink(0x14))
            .shadow_md()
            .children(OPTIONS.map(|status| {
                let stage = Stage::of(status);
                let on = status == current;
                div()
                    .id(stage.label())
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(ink(0x08)))
                    .child(dot(6., rgb(t::tone(stage.tone()))))
                    .child(if on {
                        text(10.5, FontWeight::SEMIBOLD, rgb(t::INK)).child(stage.label())
                    } else {
                        text(10.5, FontWeight::NORMAL, rgb(t::INK_2)).child(stage.label())
                    })
                    // Mouse-down, not click: the actions row's `on_mouse_down_out` closes the
                    // menu on this same press (the menu hangs outside the row's bounds), and a
                    // click would need the item to survive until mouse-up.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.move_selected(status, cx)),
                    )
            }))
            // Opens from the button: a short fade and rise, like the window's columns.
            .with_animation(
                "move-menu",
                Animation::new(Duration::from_millis(MENU_MS)).with_easing(ease_out_quint()),
                move |el, delta| {
                    let el = el.opacity(delta);
                    if reduce {
                        el
                    } else {
                        el.bottom(px(36. - (1. - delta) * ENTER_RISE))
                    }
                },
            )
    }
}

/// The milestones, reached ones lit; the current one in the stage colour.
fn timeline(items: &[Milestone]) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(key("PROGRESS TIMELINE"))
        .children(items.iter().map(|m| {
            let color = t::tone(m.stage.tone());
            let (label, when) = if m.current {
                let ink_ = rgb(t::tone_text(m.stage.tone()));
                (text(11., FontWeight::SEMIBOLD, ink_), mono(10., FontWeight::SEMIBOLD, ink_))
            } else if m.reached {
                (text(11., FontWeight::NORMAL, rgb(t::INK)), mono(10., FontWeight::NORMAL, rgb(t::INK_3)))
            } else {
                (text(11., FontWeight::NORMAL, rgb(t::INK_3)), mono(10., FontWeight::NORMAL, rgb(t::INK_3)))
            };
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(dot(6., if m.reached { rgb(color) } else { ink(0x1a) }))
                        .child(label.child(m.label.clone())),
                )
                .when_some(m.at, |d, at| d.child(when.child(date(at))))
        }))
}
