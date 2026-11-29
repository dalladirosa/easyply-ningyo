//! The Agent Settings provider modal ("Connect Provider" / "Configure Command Code" /
//! custom endpoint), at the pen.dev frames' sizes.

use super::agent::{CfgField, ModalKind, ProviderModal};
use super::hunter_rules::close_button;
use super::hunter_view::{link, pill};
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, text};
use super::TrackerWindow;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, SharedString, Stateful, Window};

/// Models shown before "Browse N more".
const PINS_SHOWN: usize = 5;

fn segment(id: &'static str, label: &'static str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(9.))
        .border_1()
        .border_color(if on { tint(t::ACCENT, 0x66) } else { ink(0x16) })
        .when(on, |d| d.bg(rgb(t::PANEL)))
        .cursor_pointer()
        .child(text(10., if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }, rgb(if on { t::INK } else { t::INK_2 })).child(label))
}

fn eyebrow(label: impl Into<SharedString>, color: u32) -> Div {
    mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label.into())
}

/// A teal (or muted) info card: dot + title, then a line of detail.
fn info_card(ok: bool, title: impl Into<SharedString>, right: Option<String>, body: impl Into<SharedString>) -> Div {
    let color = if ok { t::TEAL } else { t::INK_3 };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(13.))
        .py(px(11.))
        .rounded(px(10.))
        .bg(if ok { tint(t::TEAL, 0x10) } else { rgb(t::PANEL).into() })
        .border_1()
        .border_color(if ok { tint(t::TEAL, 0x30) } else { ink(0x14) })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().flex().items_center().gap(px(7.)).child(dot(7., rgb(color))).child(text(11., FontWeight::SEMIBOLD, rgb(if ok { t::TEAL_INK } else { t::INK })).child(title.into())))
                .children(right.map(|r| mono(8.5, FontWeight::SEMIBOLD, rgb(t::TEAL_INK)).child(r))),
        )
        .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_BODY)).child(body.into()))
}

impl TrackerWindow {
    fn modal_pins(&self, m: &ProviderModal, cx: &mut Context<Self>) -> Div {
        let shown: Vec<String> = if m.show_all {
            m.available.clone()
        } else {
            // Pinned first, then the rest up to the fold.
            let mut v: Vec<String> = m.pinned.clone();
            v.extend(m.available.iter().filter(|a| !m.pinned.contains(a)).cloned());
            v.truncate(PINS_SHOWN.max(m.pinned.len()));
            v
        };
        let more = m.available.len().saturating_sub(shown.len());
        let chips = shown.into_iter().map(|model| {
            let on = m.pinned.contains(&model);
            let id = SharedString::from(format!("cfg-pin-{model}"));
            let label = if on { format!("✓ {model}") } else { model.clone() };
            div()
                .id(id)
                .flex_none()
                .px(px(11.))
                .py(px(5.))
                .rounded_full()
                .border_1()
                .map(|d| if on { d.bg(tint(t::TEAL, 0x14)).border_color(tint(t::TEAL, 0x36)) } else { d.bg(rgb(t::PANEL)).border_color(ink(0x18)) })
                .cursor_pointer()
                .child(mono(9., FontWeight::SEMIBOLD, rgb(if on { t::TEAL_INK } else { t::INK_2 })).child(label))
                .on_click(cx.listener(move |this, _, _, cx| this.cfg_pin(model.clone(), cx)))
        });
        let browse = (more > 0 || m.show_all).then(|| {
            div()
                .id("cfg-browse")
                .flex_none()
                .px(px(11.))
                .py(px(5.))
                .rounded_full()
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x18))
                .cursor_pointer()
                .child(mono(9., FontWeight::SEMIBOLD, rgb(t::INK_2)).child(if m.show_all { "Show fewer ↑".to_string() } else { format!("+ Browse {more} more →") }))
                .on_click(cx.listener(|this, _, _, cx| this.cfg_show_all(cx)))
        });
        let empty = m.available.is_empty().then(|| text(9.5, FontWeight::NORMAL, rgb(t::INK_3)).child("Test the connection to list this provider's models."));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(eyebrow("ENABLED MODELS IN WORKCAT PICKER", t::INK_3))
                    .child(eyebrow(format!("{} of {} pinned", m.pinned.len(), m.available.len()), t::TEAL_INK)),
            )
            .child(div().flex().flex_wrap().gap(px(7.)).children(chips).children(browse))
            .children(empty)
    }

    fn modal_command_code(&self, m: &ProviderModal, window: &Window, cx: &mut Context<Self>) -> Div {
        let account = if m.use_login {
            match (&m.login_key, self.agent.demo) {
                (Some(_), _) | (None, true) => info_card(true, "Signed in · Command Code", Some("~/.commandcode/auth.json".into()), "WorkCat sends this login's token to your server once; it is sealed there and never shown again."),
                (None, false) => info_card(false, "No Command Code login found", None, "Run `cmd login` in Terminal, then reopen this window — or switch to API key."),
            }
        } else {
            div().child(self.cfg_input(CfgField::Key, "Paste COMMANDCODE_API_KEY", 60, true, window, cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(segment("cfg-cc-login", "Command Code login (/login)", m.use_login).on_click(cx.listener(|this, _, window, cx| this.cfg_use_login(true, window, cx))))
                    .child(segment("cfg-cc-key", "API Key (COMMANDCODE_API_KEY)", !m.use_login).on_click(cx.listener(|this, _, window, cx| this.cfg_use_login(false, window, cx)))),
            )
            .child(account)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(ink(0x12))
                    .opacity(0.6)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(text(11., FontWeight::SEMIBOLD, rgb(t::INK)).child("Enforce Zero Data Retention (CMD_ZDR=1)"))
                            .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child("Not available yet — WorkCat can't pass this flag through the gateway API.")),
                    )
                    .child(div().w(px(32.)).h(px(19.)).flex_none().flex().items_center().p(px(2.5)).rounded_full().bg(ink(0x1f)).child(div().size(px(14.)).rounded_full().bg(rgb(t::SURFACE)))),
            )
            .child(self.modal_pins(m, cx))
    }

    fn modal_custom(&self, m: &ProviderModal, window: &Window, cx: &mut Context<Self>) -> Div {
        let local = self.agent.data["allow_local"] == true;
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(eyebrow("BASE URL", t::INK_3))
                    .child(self.cfg_input(CfgField::BaseUrl, "https://openrouter.ai/api/v1", 60, false, window, cx))
                    .child(text(9., FontWeight::NORMAL, rgb(t::INK_3)).child(if local {
                        "This server allows local endpoints (Ollama on http://127.0.0.1:11434/v1)."
                    } else {
                        "Public https endpoints only — your server calls this URL, so private addresses are blocked."
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(eyebrow("API KEY", t::INK_3))
                    .child(self.cfg_input(CfgField::Key, if m.pinned.is_empty() { "Paste the provider's API key" } else { "Leave empty to keep the saved key" }, 60, true, window, cx)),
            )
            .child(self.modal_pins(m, cx))
    }

    /// Claude Bridge / ChatGPT: no key; the server runs the CLI signed in on this Mac.
    fn modal_subscription(&self, m: &ProviderModal, cx: &mut Context<Self>) -> Div {
        let saved = super::agent::provider(&self.agent.data, m.kind.provider()).is_some();
        let ready = saved || matches!(m.test, Some(Ok(_)));
        let (cli, login, title, plan_note) = match m.kind {
            ModalKind::ClaudeBridge => (
                "claude",
                "claude, then /login",
                "Your Claude Code login",
                "Runs count against your Claude plan. The agent pauses when a Claude usage window passes 80%, so the rest stays yours.",
            ),
            _ => (
                "codex",
                "codex login",
                "Your Codex login (ChatGPT plan)",
                "Runs count against your ChatGPT plan. Codex doesn't report usage, so keep an eye on your limits.",
            ),
        };
        let account = if ready {
            info_card(true, title, Some(cli.into()), "The server runs this CLI with every tool, plugin and MCP server turned off, so a job posting or email can't make it read files or run commands.")
        } else {
            info_card(false, title, None, format!("Sign in once in Terminal ({login}), then test the connection. The server finds the {cli} CLI on this Mac and never sees your password or token."))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(account)
            .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(plan_note))
            .child(self.modal_pins(m, cx))
    }

    /// The modal over the whole window, when open.
    pub(super) fn cfg_modal(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let m = self.agent.modal.as_ref()?;
        let saved = super::agent::provider(&self.agent.data, m.kind.provider()).is_some();
        let (title, sub) = match (m.kind, m.connect_tabs) {
            (ModalKind::Custom, _) => ("Custom Endpoint", "Any OpenAI-compatible API: OpenRouter, Together, Groq, or a self-hosted gateway."),
            (_, true) => ("Connect Provider", "Use a model subscription or gateway for WorkCat's agent."),
            (ModalKind::CommandCode, false) => ("Configure Command Code", "Run frontier & open-weight models through Command Code's OpenAI-compatible gateway."),
            (ModalKind::ClaudeBridge, false) => ("Claude Bridge", "Drafts and scans run on your Claude plan through Claude Code on this Mac."),
            (ModalKind::ChatGpt, false) => ("ChatGPT Subscription", "Drafts and scans run on your ChatGPT plan through Codex on this Mac."),
        };
        let tabs = (m.connect_tabs && m.kind != ModalKind::Custom).then(|| {
            div()
                .flex()
                .gap(px(8.))
                .child(segment("cfg-seg-bridge", "Claude Bridge", m.kind == ModalKind::ClaudeBridge).on_click(cx.listener(|this, _, window, cx| this.cfg_modal_kind(ModalKind::ClaudeBridge, window, cx))))
                .child(segment("cfg-seg-chatgpt", "ChatGPT Sub (OAuth)", m.kind == ModalKind::ChatGpt).on_click(cx.listener(|this, _, window, cx| this.cfg_modal_kind(ModalKind::ChatGpt, window, cx))))
                .child(segment("cfg-seg-cc", "Command Code", m.kind == ModalKind::CommandCode).on_click(cx.listener(|this, _, window, cx| this.cfg_modal_kind(ModalKind::CommandCode, window, cx))))
        });
        let body = match m.kind {
            ModalKind::ClaudeBridge | ModalKind::ChatGpt => self.modal_subscription(m, cx),
            ModalKind::CommandCode => self.modal_command_code(m, window, cx),
            ModalKind::Custom => self.modal_custom(m, window, cx),
        };
        let test = {
            let (label, color) = match &m.test {
                Some(Ok(ms)) => (format!("Connected ({ms}ms)"), t::TEAL_INK),
                Some(Err(_)) => ("Test failed — retry".to_string(), t::RED),
                None => ("Test connection".to_string(), t::TEAL_INK),
            };
            div()
                .id("cfg-test")
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(11.))
                .py(px(6.))
                .rounded_full()
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x18))
                .cursor_pointer()
                .child(icon("icons/lucide/zap.svg", 11., color))
                .child(mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label))
                .on_click(cx.listener(|this, _, _, cx| this.cfg_test(cx)))
        };
        let error = match &m.test {
            Some(Err(e)) => Some(text(9., FontWeight::NORMAL, rgb(t::RED)).child(e.clone())),
            _ => None,
        };
        let save_label = match m.kind {
            ModalKind::CommandCode => "Save Command Code",
            ModalKind::Custom => "Save Endpoint",
            ModalKind::ClaudeBridge => "Save Claude Bridge",
            ModalKind::ChatGpt => "Save ChatGPT",
        };
        let save = pill("cfg-save", None, save_label, t::INK, t::SURFACE)
            .when(self.agent.busy, |d| d.opacity(0.45))
            .on_click(cx.listener(|this, _, window, cx| this.cfg_save_provider(window, cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(ink(0x2e))
                .child(
                    div()
                        .w(px(536.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(18.))
                        .rounded(px(14.))
                        .bg(rgb(t::SURFACE))
                        .border_1()
                        .border_color(ink(0x24))
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                                        .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child(sub)),
                                )
                                .child(close_button("cfg-close").on_click(cx.listener(|this, _, window, cx| this.cfg_close_modal(window, cx)))),
                        )
                        .children(tabs)
                        .child(body)
                        .children(error)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(ink(0x14))
                                .child(div().child(test))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.))
                                        .child(if saved {
                                            link("cfg-disconnect", "Disconnect", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.cfg_disconnect(window, cx)))
                                        } else {
                                            link("cfg-cancel", "Cancel", t::INK_3).on_click(cx.listener(|this, _, window, cx| this.cfg_close_modal(window, cx)))
                                        })
                                        .child(save),
                                ),
                        ),
                ),
        )
    }
}
