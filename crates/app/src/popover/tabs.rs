//! The tab row: icon tabs where only the open one shows its name, and a highlight that slides
//! (with the tabs' widths) to the tab you switch to.

use super::pipeline::Section;
use super::{theme, PopoverView};
use gpui::{
    div, ease_out_quint, font, prelude::*, px, rgb, svg, Animation, AnimationExt, AnyElement,
    Context, FontWeight, IntoElement, Render, SharedString, TextRun, Window,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Overview,
    Jobs,
    NeedsYou,
    Rules,
    Cvs,
    Profile,
}

impl Tab {
    pub(super) const ALL: [Tab; 6] = [
        Tab::Overview,
        Tab::Jobs,
        Tab::NeedsYou,
        Tab::Rules,
        Tab::Cvs,
        Tab::Profile,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Jobs => "Jobs",
            Tab::NeedsYou => "Needs you",
            Tab::Rules => "Rules",
            Tab::Cvs => "CVs",
            Tab::Profile => "Profile",
        }
    }

    /// Bundled icon (see `assets.rs`).
    pub(super) fn icon(self) -> &'static str {
        match self {
            Tab::Overview => "icons/overview.svg",
            Tab::Jobs => "icons/jobs.svg",
            Tab::NeedsYou => "icons/needs-you.svg",
            Tab::Rules => "icons/rules.svg",
            Tab::Cvs => "icons/cvs.svg",
            Tab::Profile => "icons/profile.svg",
        }
    }

    /// The pipeline section this tab shows, if it is one of the two.
    pub(super) fn section(self) -> Option<Section> {
        match self {
            Tab::Overview => Some(Section::Overview),
            Tab::Jobs => Some(Section::Jobs),
            _ => None,
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// A switch: a short ease-out, so the new content and the highlight settle in rather than snap.
pub(super) fn switch_animation() -> Animation {
    Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint())
}

const TAB_HEIGHT: f32 = 32.0;
const TAB_GAP: f32 = 2.0;
const ICON: f32 = 16.0;
const ICON_PAD: f32 = 10.0; // left and, for icon-only tabs, right padding
const LABEL_GAP: f32 = 6.0;
const END_PAD: f32 = 12.0; // right padding of the open tab
const DOT: f32 = 7.0;
const ICON_ONLY: f32 = ICON_PAD * 2.0 + ICON;

/// Width of every tab while `open` is the open one: it shows icon, name and (for Needs you with a
/// question waiting) the attention dot; the others show only their icon.
fn widths(open: Tab, label_w: &[f32; 6], attention: bool) -> [f32; 6] {
    let mut out = [ICON_ONLY; 6];
    let dot = if attention && open == Tab::NeedsYou {
        LABEL_GAP + DOT
    } else {
        0.0
    };
    out[open.index()] = ICON_PAD + ICON + LABEL_GAP + label_w[open.index()] + dot + END_PAD;
    out
}

/// Left edge of the tab at `index`, counting the gaps between tabs.
fn left_of(widths: &[f32; 6], index: usize) -> f32 {
    widths[..index].iter().sum::<f32>() + TAB_GAP * index as f32
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// Small label shown when hovering an icon-only tab.
struct TabTip(&'static str);

impl Render for TabTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .bg(rgb(theme::CHIP))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .child(self.0)
    }
}

impl PopoverView {
    /// Width of each tab's name in the open tab's font, so the highlight can be laid out exactly.
    fn label_widths(&self, window: &Window) -> [f32; 6] {
        let mut f = font(self.font.clone());
        f.weight = FontWeight::MEDIUM;
        let mut out = [0.0; 6];
        for tab in Tab::ALL {
            let text: SharedString = tab.label().into();
            let run = TextRun {
                len: text.len(),
                font: f.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, px(13.), &[run], None);
            out[tab.index()] = f32::from(line.width);
        }
        out
    }

    pub(super) fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_question = self.snap.needs.first.is_some();
        let switches = self.switches;
        let label_w = self.label_widths(window);
        let from = widths(self.prev_tab, &label_w, has_question);
        let to = widths(self.tab, &label_w, has_question);
        let (prev, open) = (self.prev_tab.index(), self.tab.index());
        let (from_left, to_left) = (left_of(&from, prev), left_of(&to, open));
        let (from_w, to_w) = (from[prev], to[open]);

        // Added first, so the tabs paint above it.
        let pill = div()
            .absolute()
            .top(px(0.))
            .h(px(TAB_HEIGHT))
            .left(px(to_left))
            .w(px(to_w))
            .rounded_full()
            .bg(rgb(theme::CHIP))
            .with_animation(("tab-pill", switches), switch_animation(), move |el, t| {
                el.left(px(lerp(from_left, to_left, t)))
                    .w(px(lerp(from_w, to_w, t)))
            });

        let tabs = Tab::ALL.into_iter().map(|tab| {
            let on = tab == self.tab;
            let leaving = tab == self.prev_tab && !on;
            let colour = rgb(if on { 0xffffff } else { theme::MUTED });
            let label = tab.label();
            let attention = tab == Tab::NeedsYou && has_question;
            let (w0, w1) = (from[tab.index()], to[tab.index()]);
            let name: Option<AnyElement> = if on {
                Some(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(label)
                        .with_animation(("tab-name-in", switches), switch_animation(), |el, t| {
                            el.opacity(t)
                        })
                        .into_any_element(),
                )
            } else if leaving {
                Some(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(label)
                        .with_animation(("tab-name-out", switches), switch_animation(), |el, t| {
                            el.opacity(1.0 - t)
                        })
                        .into_any_element(),
                )
            } else {
                None
            };
            div()
                .id(label)
                .relative()
                .flex()
                .items_center()
                .gap(px(LABEL_GAP))
                .h(px(TAB_HEIGHT))
                .w(px(w1))
                .pl(px(ICON_PAD))
                .overflow_hidden()
                .text_size(px(13.))
                .text_color(colour)
                .when(on, |t| t.font_weight(FontWeight::MEDIUM))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.tab != tab {
                        this.stop_editing(window);
                        if tab == Tab::Rules {
                            this.rules.load(&this.store);
                        }
                        if tab == Tab::Cvs {
                            this.cvs.refresh(&this.store);
                        }
                        if tab == Tab::Profile {
                            this.profile.reload_cv(&this.store);
                        }
                        this.prev_tab = this.tab;
                        this.tab = tab;
                        this.switches += 1;
                        cx.notify();
                    }
                }))
                .child(
                    svg()
                        .path(tab.icon())
                        .size(px(ICON))
                        .flex_none()
                        .text_color(colour),
                )
                .children(name)
                .when(attention && on, |t| {
                    t.child(
                        div()
                            .size(px(DOT))
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(theme::ACCENT)),
                    )
                })
                .when(attention && !on, |t| {
                    t.child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .right(px(6.))
                            .size(px(DOT))
                            .rounded_full()
                            .bg(rgb(theme::ACCENT)),
                    )
                })
                // Only the open tab shows its name; the others get it as a tooltip.
                .when(!on, |t| {
                    t.tooltip(move |_, cx| cx.new(|_| TabTip(label)).into())
                })
                .with_animation(
                    ("tab-width", switches * Tab::ALL.len() + tab.index()),
                    switch_animation(),
                    move |el, t| el.w(px(lerp(w0, w1, t))),
                )
        });
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(TAB_GAP))
                    .h(px(TAB_HEIGHT))
                    .child(pill)
                    .children(tabs),
            )
            .child(div().flex_1())
            .child(self.run_switch(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [f32; 6] = [60.0, 30.0, 62.0, 34.0, 28.0, 40.0];

    #[test]
    fn only_the_open_tab_is_wide() {
        let w = widths(Tab::Jobs, &NAMES, false);
        assert_eq!(
            w[Tab::Jobs.index()],
            ICON_PAD + ICON + LABEL_GAP + 30.0 + END_PAD
        );
        for tab in Tab::ALL.into_iter().filter(|t| *t != Tab::Jobs) {
            assert_eq!(w[tab.index()], ICON_ONLY);
        }
    }

    #[test]
    fn the_attention_dot_widens_only_the_open_needs_you_tab() {
        let with = widths(Tab::NeedsYou, &NAMES, true)[Tab::NeedsYou.index()];
        let without = widths(Tab::NeedsYou, &NAMES, false)[Tab::NeedsYou.index()];
        assert_eq!(with - without, LABEL_GAP + DOT);
        assert_eq!(
            widths(Tab::Jobs, &NAMES, true)[Tab::Jobs.index()],
            widths(Tab::Jobs, &NAMES, false)[Tab::Jobs.index()]
        );
    }

    #[test]
    fn left_edge_counts_widths_and_gaps() {
        let w = widths(Tab::Jobs, &NAMES, false);
        assert_eq!(left_of(&w, 0), 0.0);
        assert_eq!(left_of(&w, Tab::Jobs.index()), ICON_ONLY + TAB_GAP);
        assert_eq!(
            left_of(&w, Tab::NeedsYou.index()),
            ICON_ONLY + w[Tab::Jobs.index()] + 2.0 * TAB_GAP
        );
    }

    #[test]
    fn highlight_lerps_between_the_two_layouts() {
        assert_eq!(lerp(10.0, 30.0, 0.0), 10.0);
        assert_eq!(lerp(10.0, 30.0, 0.5), 20.0);
        assert_eq!(lerp(10.0, 30.0, 1.0), 30.0);
    }
}
