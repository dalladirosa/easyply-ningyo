//! The Settings tab: hotkey switch, daily goal stepper, model connection and links to the
//! dashboard window.

use super::tabs::Tab;
use super::{theme, PopoverView};
use crate::dashboard::DashboardPage;
use gpui::{div, prelude::*, px, rgb, Context, Div, Stateful};
use career_agent::secret::{key_from_env, keychain};
use career_core::{Settings, GOAL_RANGE};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Connection {
    Connected { model: String },
    NotConnected,
}

pub(super) fn connection(settings: &Settings, key_present: bool) -> Connection {
    if key_present {
        Connection::Connected {
            model: settings.provider_model.clone(),
        }
    } else {
        Connection::NotConnected
    }
}

/// Where the model key comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeySource {
    Keychain,
    Env,
    None,
}

/// Which source holds a key (Keychain first, then the environment). Only the source leaves; the
/// key itself is dropped here. A Keychain error counts as no key and logs only its status code.
pub(crate) fn key_source() -> KeySource {
    match keychain::load() {
        Ok(Some(_)) => return KeySource::Keychain,
        Ok(None) => {}
        Err(e) => eprintln!("popover: {e}"),
    }
    if key_from_env().is_some() {
        KeySource::Env
    } else {
        KeySource::None
    }
}

pub(crate) fn key_present() -> bool {
    key_source() != KeySource::None
}

pub(super) fn step_goal(goal: u32, delta: i32) -> u32 {
    let (lo, hi) = (*GOAL_RANGE.start(), *GOAL_RANGE.end());
    goal.saturating_add_signed(delta).clamp(lo, hi)
}

/// Whether a tab shows the orange attention dot.
pub(super) fn tab_attention(tab: Tab, has_question: bool, connection: &Connection) -> bool {
    match tab {
        Tab::NeedsYou => has_question,
        Tab::Settings => *connection == Connection::NotConnected,
        _ => false,
    }
}

const ROW_H: f32 = 34.0;

/// A settings row. With a label, the label takes the free space; without one, the caller adds
/// its own single `flex_1` child.
fn row(label: Option<&str>) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(ROW_H))
        .gap(px(8.))
        .children(label.map(|l| div().flex_1().child(l.to_string())))
}

fn small_button(id: &'static str, label: &str, primary: bool) -> Stateful<Div> {
    let (bg, fg) = if primary {
        (theme::ACCENT, theme::ON_ACCENT)
    } else {
        (theme::CHIP, 0xd4d4d8)
    };
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(px(12.))
        .child(label.to_string())
}

impl PopoverView {
    /// Saves a changed copy of the stored settings (fresh from the store, so other fields are kept).
    fn save_settings(&mut self, change: impl FnOnce(&Settings) -> Settings) {
        let saved = Settings::load(&self.store).and_then(|s| {
            let next = change(&s);
            next.save(&self.store).map(|()| next)
        });
        match saved {
            Ok(next) => self.settings = next,
            Err(e) => eprintln!("popover: cannot save settings: {e}"),
        }
    }

    fn toggle_hotkey(&mut self, cx: &mut Context<Self>) {
        self.save_settings(|s| Settings {
            hotkey_enabled: !s.hotkey_enabled,
            ..s.clone()
        });
        self.signals.hotkey_changed.set(true);
        cx.notify();
    }

    fn step_daily_goal(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.save_settings(|s| s.with_goal(step_goal(s.daily_goal, delta)));
        self.signals.refresh.set(true); // the Overview ring picks the goal up
        cx.notify();
    }

    fn request_dashboard(&self, page: DashboardPage) {
        self.signals.open_dashboard.set(Some(page));
    }

    pub(super) fn settings_section(&self, cx: &mut Context<Self>) -> Div {
        let on = self.settings.hotkey_enabled;
        let knob =
            div()
                .size(px(12.))
                .rounded_full()
                .bg(rgb(if on { 0x04210f } else { theme::MUTED }));
        let switch = div()
            .id("hotkey-switch")
            .w(px(30.))
            .h(px(18.))
            .px(px(3.))
            .flex()
            .items_center()
            .when(on, |t| t.justify_end())
            .rounded(px(10.))
            .bg(rgb(if on { theme::GOOD } else { theme::CHIP }))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_hotkey(cx)))
            .child(knob);
        let goal = self.settings.daily_goal;
        let stepper = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                small_button("goal-down", "\u{2212}", false)
                    .on_click(cx.listener(|this, _, _, cx| this.step_daily_goal(-1, cx))),
            )
            .child(
                div()
                    .w(px(28.))
                    .flex()
                    .justify_center()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(goal.to_string()),
            )
            .child(
                small_button("goal-up", "+", false)
                    .on_click(cx.listener(|this, _, _, cx| this.step_daily_goal(1, cx))),
            );
        let (line, action) = match &self.connection {
            Connection::Connected { model } => (format!("Connected: {model}"), "Change\u{2026}"),
            Connection::NotConnected => ("No model connected".to_string(), "Connect\u{2026}"),
        };
        let connect = small_button(
            "connect",
            action,
            self.connection == Connection::NotConnected,
        )
        .on_click(cx.listener(|this, _, _, _| this.request_dashboard(DashboardPage::Connection)));
        let card = super::pipeline::card()
            .py(px(4.))
            .text_size(px(13.))
            .child(row(Some("Hotkey \u{2303}\u{2325}P")).child(switch))
            .child(
                row(Some("Daily goal"))
                    .border_t_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(stepper),
            )
            .child(
                row(None)
                    .border_t_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(div().flex_1().text_color(rgb(theme::MUTED)).child(line))
                    .child(connect),
            );
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(card)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        small_button("open-dashboard", "Open Dashboard", true).on_click(
                            cx.listener(|this, _, _, _| this.request_dashboard(DashboardPage::Profile)),
                        ),
                    )
                    .child(
                        small_button("advanced", "Advanced settings\u{2026}", false).on_click(
                            cx.listener(|this, _, _, _| this.request_dashboard(DashboardPage::Connection)),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popover::tabs::Tab;
    use career_core::{Settings, GOAL_RANGE};

    #[test]
    fn not_connected_without_key() {
        assert_eq!(
            connection(&Settings::default(), false),
            Connection::NotConnected
        );
    }

    #[test]
    fn connected_shows_model() {
        let s = Settings::default();
        assert_eq!(
            connection(&s, true),
            Connection::Connected {
                model: s.provider_model.clone()
            }
        );
    }

    #[test]
    fn goal_stepper_clamps() {
        assert_eq!(step_goal(17, 1), 18);
        assert_eq!(step_goal(17, -1), 16);
        assert_eq!(step_goal(*GOAL_RANGE.start(), -1), *GOAL_RANGE.start());
        assert_eq!(step_goal(*GOAL_RANGE.end(), 1), *GOAL_RANGE.end());
    }

    #[test]
    fn settings_tab_has_attention_dot_when_not_connected() {
        let on = Connection::Connected { model: "m".into() };
        assert!(tab_attention(
            Tab::Settings,
            false,
            &Connection::NotConnected
        ));
        assert!(!tab_attention(Tab::Settings, false, &on));
        assert!(tab_attention(Tab::NeedsYou, true, &on));
        assert!(!tab_attention(
            Tab::NeedsYou,
            false,
            &Connection::NotConnected
        ));
        assert!(!tab_attention(Tab::Jobs, true, &Connection::NotConnected));
    }
}
