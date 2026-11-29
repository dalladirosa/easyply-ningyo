//! Paints the Agent Settings page at the pen.dev frames' sizes: header with the active
//! model, four tabs, model routing, connected providers, safety guardrails (always on),
//! browser mode, writing voice and privacy.

use super::agent::{default_model, effective, model_refs, pretty, provider, CfgField, CfgTab, ModalKind, Route};
use super::hunter_view::{link, primary};
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, page_header, text};
use super::{Page, TrackerWindow};
use gpui::{deferred, div, prelude::*, px, relative, rgb, Context, Div, FontWeight, KeyDownEvent, SharedString, Stateful, Window};
use serde_json::Value;

fn eyebrow(label: impl Into<SharedString>, color: u32) -> Div {
    mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label.into())
}

/// A switch drawn on; the safety rules it shows can't be turned off.
fn locked_switch() -> Div {
    div()
        .w(px(34.))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .p(px(2.5))
        .rounded_full()
        .bg(rgb(t::TEAL))
        .child(div().size(px(15.)).rounded_full().bg(rgb(t::SURFACE)))
}

/// Small round outline button ("Configure →", "Switch model").
pub(super) fn ghost(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(11.))
        .py(px(5.))
        .rounded_full()
        .border_1()
        .border_color(ink(0x18))
        .cursor_pointer()
        .hover(|s| s.bg(ink(0x06)))
        .child(text(9.5, FontWeight::SEMIBOLD, rgb(t::INK)).child(label.into()))
}

fn rule_row(title: &'static str, body: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .py(px(9.))
        .border_b_1()
        .border_color(ink(0x12))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(body)),
        )
        .child(locked_switch())
}

fn option_card(on: bool, enabled: bool, title: &'static str, body: &'static str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .gap(px(9.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(if on { tint(t::ACCENT, 0x55) } else { ink(0x16) })
        .when(on, |d| d.bg(rgb(t::PANEL)))
        .when(!enabled, |d| d.opacity(0.6))
        .child(
            div()
                .mt(px(1.))
                .size(px(13.))
                .flex_none()
                .rounded_full()
                .bg(rgb(t::SURFACE))
                .border_color(rgb(if on { t::ACCENT } else { t::INK_3 }))
                .map(|d| if on { d.border_4() } else { d.border_1() }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(body)),
        )
}

impl TrackerWindow {
    /// One of the page's text fields (modal key/base URL, voice name/guidance).
    pub(super) fn cfg_input(&self, f: CfgField, placeholder: &str, cols: usize, mask: bool, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let handle = self.agent.focus_of(f);
        let focused = handle.is_focused(window);
        let target = handle.clone();
        let edit = match f {
            CfgField::Key => self.agent.modal.as_ref().map(|m| m.key.clone()),
            CfgField::BaseUrl => self.agent.modal.as_ref().map(|m| m.base_url.clone()),
            CfgField::VoiceName => self.agent.voice.as_ref().map(|(n, _)| n.clone()),
            CfgField::VoiceGuide => self.agent.voice.as_ref().map(|(_, g)| g.clone()),
        }
        .unwrap_or_else(|| crate::text_field::TextEdit::new(false, 0));
        // Keys are never shown while typing: one dot per character.
        let shown = if mask { edit.with_text(&"•".repeat(edit.text.chars().count())) } else { edit };
        let id: &'static str = match f {
            CfgField::Key => "cfg-key",
            CfgField::BaseUrl => "cfg-base",
            CfgField::VoiceName => "cfg-voice-name",
            CfgField::VoiceGuide => "cfg-voice-guide",
        };
        let body = if shown.text.is_empty() && !focused {
            text(10., FontWeight::NORMAL, rgb(t::INK_3)).child(placeholder.to_string())
        } else {
            let (s, col) = crate::text_field::single_line_window(&shown.text, shown.cursor, cols);
            let chars: Vec<char> = s.chars().collect();
            let at = col.min(chars.len());
            let (before, after): (String, String) = (chars[..at].iter().collect(), chars[at..].iter().collect());
            mono(10., FontWeight::MEDIUM, rgb(t::INK))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .child(before)
                .when(focused, |d| d.child(div().w(px(1.5)).h(px(13.)).flex_none().bg(rgb(t::ACCENT))))
                .child(after)
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .px(px(12.))
            .py(px(9.))
            .rounded(px(8.))
            .bg(rgb(t::PANEL))
            .border_1()
            .border_color(if focused { tint(t::ACCENT, 0x66) } else { ink(0x16) })
            .overflow_hidden()
            .cursor_text()
            .track_focus(handle)
            .on_click(cx.listener(move |_, _, window, cx| {
                window.focus(&target);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| this.cfg_type(f, e, window, cx)))
            .child(div().flex_1().min_w_0().overflow_hidden().child(body))
    }

    /// "● Active · commandcode / kimi-k2" (teal), or the server default (amber).
    fn cfg_status(&self) -> Div {
        let d = &self.agent.data;
        let own = d["primary"].as_str();
        let (color, label) = match own {
            Some(r) => (t::TEAL, format!("Active · {}", pretty(r))),
            None => (t::AMBER, format!("Server default · {}", default_model(d))),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(11.))
            .py(px(5.))
            .rounded_full()
            .bg(tint(color, 0x14))
            .border_1()
            .border_color(tint(color, 0x2e))
            .child(dot(6.5, rgb(color)))
            .child(mono(9., FontWeight::SEMIBOLD, rgb(if color == t::TEAL { t::TEAL_INK } else { t::AMBER })).child(label))
    }

    fn cfg_header(&self, cx: &mut Context<Self>) -> Div {
        let sub = if self.agent.tab == CfgTab::Providers {
            "Connect the model providers WorkCat's agent drafts and scans with."
        } else {
            "Configure how WorkCat's agent thinks, pauses for approval, fills ATS forms, and writes."
        };
        let tabs = CfgTab::ALL.into_iter().map(|tab| {
            let on = self.agent.tab == tab;
            div()
                .id(SharedString::from(format!("cfg-tab-{}", tab.label())))
                .pb(px(8.))
                .border_b_2()
                .border_color(if on { rgb(t::ACCENT).into() } else { tint(t::ACCENT, 0) })
                .cursor_pointer()
                .child(text(11., if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, rgb(if on { t::INK } else { t::INK_3 })).child(tab.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.cfg_tab(tab, cx)))
        });
        let note = self.agent.note.as_ref().map(|(ok, msg)| {
            text(9.5, FontWeight::MEDIUM, rgb(if *ok { t::TEAL_INK } else { t::RED })).truncate().child(msg.clone())
        });
        // Same header as Tracker and Career Memory, with the tabs on a row under it.
        let actions = div().flex().items_center().gap(px(10.)).children(note).child(self.cfg_status());
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(page_header("Agent Settings", sub, actions))
            .child(div().flex().items_center().gap(px(22.)).pt(px(12.)).px(px(20.)).border_b_1().border_color(ink(0x12)).children(tabs))
    }

    fn cfg_route(&self, route: Route, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, label, hint, hint_color) = match route {
            Route::Primary => ("cfg-route-primary", "PRIMARY · TAILOR CV & ATS DRAFTING", "Drafts answers", t::ACCENT),
            Route::Scout => ("cfg-route-scout", "FAST SCOUT · BACKGROUND JOB SCAN", "Low latency", t::TEAL_INK),
        };
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.cfg_toggle_picker(route, cx)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(mono(8., FontWeight::SEMIBOLD, rgb(t::INK_3)).child(label))
                    .child(mono(8.5, FontWeight::SEMIBOLD, rgb(hint_color)).child(hint)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(mono(11., FontWeight::BOLD, rgb(t::INK)).truncate().child(effective(&self.agent.data, route)))
                    .child(icon("icons/lucide/chevron-down.svg", 12., t::INK_2)),
            )
    }

    /// The open routing dropdown: pinned models, plus the fallback.
    fn cfg_picker(&self, route: Route, cx: &mut Context<Self>) -> Div {
        let current = match route {
            Route::Primary => self.agent.data["primary"].as_str(),
            Route::Scout => self.agent.data["scout"].as_str(),
        }
        .map(str::to_string);
        let fallback = match route {
            Route::Primary => format!("Server default · {}", default_model(&self.agent.data)),
            Route::Scout => "Same as primary".to_string(),
        };
        let option = |id: SharedString, label: String, value: Option<String>| {
            let on = value == current;
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(ink(0x08)))
                .child(mono(10., FontWeight::MEDIUM, rgb(t::INK)).child(label))
                .when(on, |d| d.child(icon("icons/lucide/check.svg", 11., t::TEAL_INK)))
                .on_click(cx.listener(move |this, _, _, cx| this.cfg_pick(route, value.clone(), cx)))
        };
        let refs = model_refs(&self.agent.data);
        let empty = refs.is_empty().then(|| text(9.5, FontWeight::NORMAL, rgb(t::INK_3)).px(px(10.)).py(px(6.)).child("Connect a provider below to choose its models."));
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(ink(0x18))
            .shadow_md()
            .child(option("cfg-pick-fallback".into(), fallback, None))
            .children(refs.into_iter().map(|r| option(SharedString::from(format!("cfg-pick-{r}")), pretty(&r), Some(r))))
            .children(empty)
    }

    fn cfg_provider_row(&self, kind: ModalKind, cx: &mut Context<Self>) -> Div {
        let d = &self.agent.data;
        let saved = provider(d, kind.provider());
        let on = saved.is_some();
        let count = saved.and_then(|p| p["models"].as_array()).map_or(0, Vec::len);
        let (title, badge, sub, badge_tint): (&str, String, String, u32) = match kind {
            ModalKind::ClaudeBridge => (
                "Claude Bridge",
                "Claude Code login".into(),
                match saved {
                    Some(p) => format!("Your Claude plan, via claude on this Mac  ·  {}", pinned_names(p)),
                    None => "Use your Claude Pro / Max plan through your local Claude Code login (claude /login)".into(),
                },
                t::INK,
            ),
            ModalKind::ChatGpt => (
                "OpenAI (ChatGPT Subscription)",
                "Codex login".into(),
                match saved {
                    Some(p) => format!("Your ChatGPT plan, via codex on this Mac  ·  {}", pinned_names(p)),
                    None => "Use your ChatGPT Plus / Pro plan through your local Codex login (codex login)".into(),
                },
                t::INK,
            ),
            ModalKind::CommandCode => (
                "Command Code",
                "Multi-Model".into(),
                match saved {
                    Some(p) => format!("Key ····{}  ·  {}", p["key_hint"].as_str().unwrap_or(""), pinned_names(p)),
                    None => "DeepSeek, Gemini, Kimi, Qwen, GLM and more through one OpenAI-compatible gateway".into(),
                },
                t::ACCENT,
            ),
            ModalKind::Custom => (
                "Custom / Local Endpoint",
                "OpenAI-compatible · BYOK".into(),
                match saved {
                    Some(p) => format!("{}  ·  Key ····{}", super::hunter::url_label(p["base_url"].as_str().unwrap_or("")), p["key_hint"].as_str().unwrap_or("")),
                    None => "Connect OpenRouter, Ollama, or any OpenAI-compatible base URL".into(),
                },
                t::INK,
            ),
        };
        let action_id: &'static str = match kind {
            ModalKind::ClaudeBridge => "cfg-act-bridge",
            ModalKind::ChatGpt => "cfg-act-chatgpt",
            ModalKind::CommandCode => "cfg-act-cc",
            ModalKind::Custom => "cfg-act-custom",
        };
        let status = match (on, kind) {
            (true, ModalKind::CommandCode) => Some(mono(9., FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child(format!("{count} models"))),
            (true, _) => Some(mono(9., FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child("Connected")),
            _ => None,
        };
        let action = ghost(action_id, if on { "Manage →" } else { "Connect →" })
            .when(!on, |d| d.bg(rgb(t::PANEL)))
            .on_click(cx.listener(move |this, _, window, cx| this.cfg_open_modal(kind, !on, window, cx)));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .py(px(11.))
            .border_b_1()
            .border_color(ink(0x12))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(dot(7., if on { rgb(t::TEAL) } else { ink(0x26) }))
                            .child(text(12., if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }, rgb(if on { t::INK } else { t::INK_2 })).child(title))
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(tint(if on { t::TEAL } else { badge_tint }, if on || badge_tint == t::ACCENT { 0x18 } else { 0x0e }))
                                    .child(mono(8.5, FontWeight::SEMIBOLD, rgb(if on { t::TEAL_INK } else if badge_tint == t::ACCENT { t::ACCENT } else { t::INK_2 })).child(badge)),
                            ),
                    )
                    .child(text(10., FontWeight::NORMAL, rgb(if on { t::INK_2 } else { t::INK_3 })).truncate().child(sub)),
            )
            .child(div().flex_none().flex().items_center().gap(px(10.)).children(status).child(action))
    }

    fn cfg_providers(&self, cx: &mut Context<Self>) -> Div {
        let active = self.agent.data["providers"].as_array().map_or(0, Vec::len);
        // The dropdown floats over the provider list under its half of the routing panel
        // instead of pushing the page down: drawn last, and it takes the clicks under it.
        let picker = self.agent.picker.map(|route| {
            let menu = div().absolute().top(relative(1.)).mt(px(6.)).w(relative(0.5)).occlude();
            let menu = match route {
                Route::Primary => menu.left_0().pr(px(9.)),
                Route::Scout => menu.right_0().pl(px(9.)),
            };
            deferred(menu.child(self.cfg_picker(route, cx))).with_priority(1)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(eyebrow("ACTIVE MODEL ROUTING", t::TEAL_INK))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(18.))
                            .px(px(16.))
                            .py(px(11.))
                            .rounded(px(10.))
                            .bg(rgb(t::PANEL))
                            .border_1()
                            .border_color(ink(0x14))
                            .child(self.cfg_route(Route::Primary, cx))
                            .child(div().w(px(1.)).h(px(34.)).flex_none().bg(ink(0x18)))
                            .child(self.cfg_route(Route::Scout, cx))
                            .children(picker),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb(px(4.))
                            .child(eyebrow(format!("CONNECTED PROVIDERS · {active} ACTIVE"), t::INK_3))
                            .child(
                                div()
                                    .id("cfg-add-custom")
                                    .cursor_pointer()
                                    .child(text(10., FontWeight::SEMIBOLD, rgb(t::ACCENT)).child("+ Add Custom Provider"))
                                    .on_click(cx.listener(|this, _, window, cx| this.cfg_open_modal(ModalKind::Custom, false, window, cx))),
                            ),
                    )
                    .child(self.cfg_provider_row(ModalKind::ClaudeBridge, cx))
                    .child(self.cfg_provider_row(ModalKind::ChatGpt, cx))
                    .child(self.cfg_provider_row(ModalKind::CommandCode, cx))
                    .child(self.cfg_provider_row(ModalKind::Custom, cx)),
            )
    }

    fn cfg_safety(&self) -> Div {
        let chip = |s: &'static str| {
            div()
                .flex_none()
                .px(px(9.))
                .py(px(3.5))
                .rounded_full()
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x18))
                .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_BODY)).child(s))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(eyebrow("SAFETY & EVIDENCE GUARDRAILS", t::TEAL_INK))
            .child(rule_row("Always pause before submitting", "Agent pre-fills ATS answers, then waits for your explicit confirmation click. Always on."))
            .child(rule_row("Strict Career Memory only (Never invent facts)", "Pauses and asks whenever an ATS question isn't grounded in your CV or story. Always on."))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(ink(0x12))
                    .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child("Mandatory pause triggers"))
                    .child(div().flex().gap(px(6.)).child(chip("✓ Open-ended essays")).child(chip("✓ Salary / equity fields")).child(chip("✓ Login & CAPTCHA"))),
            )
    }

    fn cfg_model_strip(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.agent.data;
        let names: Vec<&str> = d["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| match p["provider"].as_str() {
                Some("commandcode") => Some("Command Code"),
                Some("custom") => Some("Custom endpoint"),
                Some("claude") => Some("Claude Bridge"),
                Some("codex") => Some("ChatGPT"),
                _ => None,
            })
            .collect();
        let sub = match names.len() {
            0 => "No provider connected — the agent uses the server default".to_string(),
            1 => format!("1 provider connected ({})  ·  scout: {}", names[0], effective(d, Route::Scout)),
            n => format!("{n} providers connected ({})  ·  scout: {}", names.join(", "), effective(d, Route::Scout)),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(eyebrow("MODEL & PROVIDER", t::INK_3))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .bg(rgb(t::PANEL))
                    .border_1()
                    .border_color(ink(0x14))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(icon("icons/lucide/sparkles.svg", 15., t::ACCENT))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(text(11.5, FontWeight::SEMIBOLD, rgb(t::INK)).truncate().child(effective(d, Route::Primary)))
                                    .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).truncate().child(sub)),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(link("cfg-manage", "Manage providers →", t::INK_2).on_click(cx.listener(|this, _, _, cx| this.cfg_tab(CfgTab::Providers, cx))))
                            .child(
                                ghost("cfg-switch", "Switch model").bg(rgb(t::SURFACE)).on_click(cx.listener(|this, _, _, cx| {
                                    this.cfg_tab(CfgTab::Providers, cx);
                                    this.cfg_toggle_picker(Route::Primary, cx);
                                })),
                            ),
                    ),
            )
    }

    fn cfg_browser(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(eyebrow("ATS BROWSER EXECUTION", t::INK_3))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(option_card(true, true, "Visible browser", "Opens the ATS in your browser with every answer ready; you review the fields and click submit."))
                    .child(option_card(false, false, "Background headless", "Pre-fill silently in the background — not available yet. WorkCat never submits out of sight.")),
            )
    }

    fn cfg_voice(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let v = &self.agent.data["voice"];
        if self.agent.voice.is_some() {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(9.))
                .pb(px(4.))
                .border_t_1()
                .border_color(ink(0x12))
                .child(eyebrow("WRITING VOICE", t::INK_3))
                .child(self.cfg_input(CfgField::VoiceName, "Name it — e.g. Direct & Metric-Led", 40, false, window, cx))
                .child(self.cfg_input(CfgField::VoiceGuide, "How drafts should sound — e.g. Lead with shipped craft and numbers.", 90, false, window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(10.))
                        .child(link("cfg-voice-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.cfg_cancel_voice(window, cx))))
                        .child(primary("cfg-voice-save", "Save voice", !self.agent.busy).on_click(cx.listener(|this, _, window, cx| this.cfg_save_voice(window, cx)))),
                );
        }
        let name = v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Not set");
        let guide = v["guide"].as_str().filter(|g| !g.is_empty()).map_or("Drafted answers use a neutral, factual tone until you set a voice.".to_string(), |g| format!("“{g}”"));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .pt(px(9.))
            .pb(px(4.))
            .border_t_1()
            .border_color(ink(0x12))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(format!("Writing Voice  ·  {name}")))
                    .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(guide)),
            )
            .child(
                div()
                    .id("cfg-voice-edit")
                    .flex_none()
                    .cursor_pointer()
                    .child(mono(9., FontWeight::SEMIBOLD, rgb(t::ACCENT)).child("Edit voice →"))
                    .on_click(cx.listener(|this, _, window, cx| this.cfg_edit_voice(window, cx))),
            )
    }

    fn cfg_privacy(&self) -> Div {
        let row = |title: &'static str, body: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .py(px(9.))
                .border_b_1()
                .border_color(ink(0x12))
                .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(body))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(eyebrow("PRIVACY", t::INK_3))
            .child(row("Provider keys", "Sealed with your server's encryption key; WorkCat only ever shows the last 4 characters."))
            .child(row("What a model sees", "Your Career Memory facts and the job post, only for the provider you route to. Pick a provider whose data terms you trust."))
            .child(row("Answers you approve", "Stay on your WorkCat server and are reused for the same question next time."))
    }

    /// The page's workspace column.
    pub(super) fn cfg_page(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let body = match self.agent.tab {
            CfgTab::Providers => self.cfg_providers(cx),
            CfgTab::General => div()
                .flex()
                .flex_col()
                .gap(px(15.))
                .child(self.cfg_safety())
                .child(self.cfg_model_strip(cx))
                .child(self.cfg_browser())
                .child(self.cfg_voice(window, cx)),
            CfgTab::Browser => div().flex().flex_col().gap(px(15.)).child(self.cfg_browser()).child(self.cfg_safety()),
            CfgTab::Voice => div().flex().flex_col().gap(px(15.)).child(self.cfg_voice(window, cx)).child(self.cfg_privacy()),
        };
        let (glyph, footer) = if self.agent.tab == CfgTab::Providers {
            ("icons/lucide/terminal.svg", "Any OpenAI-compatible provider  ·  Keys are sealed on your WorkCat server, never shown again.")
        } else {
            ("icons/lucide/lock.svg", "Drafts always pause for your approval  ·  Provider keys are sealed on your WorkCat server.")
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t::SURFACE))
            .child(self.cfg_header(cx))
            .child(div().id("cfg-body").flex_1().min_h_0().overflow_y_scroll().p(px(20.)).child(body))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(20.))
                    .py(px(11.))
                    .border_t_1()
                    .border_color(ink(0x14))
                    .child(div().flex().items_center().gap(px(7.)).child(icon(glyph, 12., t::TEAL_INK)).child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(footer)))
                    .child(mono(8.5, FontWeight::MEDIUM, rgb(t::INK_3)).child(if self.agent.demo { "Demo data" } else { "Saved on change" })),
            )
    }

    /// The sidebar footer's "Agent Settings ⌘," entry, on every page.
    pub(super) fn cfg_nav(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.page == Page::AgentSettings;
        div()
            .id("cfg-nav")
            .flex()
            .items_center()
            .justify_between()
            .px(px(9.))
            .py(px(7.))
            .rounded(px(9.))
            .cursor_pointer()
            .border_1()
            .map(|d| if on { d.bg(tint(t::ACCENT, 0x1a)).border_color(tint(t::ACCENT, 0)) } else { d.bg(rgb(t::SURFACE)).border_color(tint(t::ACCENT, 0x55)) })
            .on_click(cx.listener(|this, _, window, cx| this.cfg_show(CfgTab::General, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(icon("icons/lucide/sliders-horizontal.svg", 12.5, t::ACCENT))
                    .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::INK)).child("Agent Settings")),
            )
            .child(div().px(px(5.)).py(px(1.5)).rounded(px(5.)).bg(tint(t::ACCENT, 0x26)).child(mono(8., FontWeight::SEMIBOLD, rgb(t::ACCENT)).child("⌘,")))
    }
}

/// "deepseek-v3.2, kimi-k2 +3".
fn pinned_names(p: &Value) -> String {
    let models: Vec<&str> = p["models"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    match models.len() {
        0 => "no models pinned".into(),
        n if n <= 3 => models.join(", "),
        n => format!("{} +{}", models[..3].join(", "), n - 3),
    }
}
