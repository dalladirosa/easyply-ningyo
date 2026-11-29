//! Agent Settings (pen.dev "Agent Settings" frames): which model the server-side agent
//! drafts and scans with, the providers behind them, the writing voice, and the safety
//! rules (always on). Data is `/v1/agent/settings`; keys go up once and never come back.
//! In demo mode the page shows a fixture and every save only says so.

use super::hunter::{run, DEMO_NOTE};
use super::{Page, TrackerWindow};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{Context, FocusHandle, KeyDownEvent, SharedString, Window};
use serde_json::{json, Value};

const KEY_MAX_CHARS: usize = 4_096;
const URL_MAX_CHARS: usize = 512;
const VOICE_NAME_MAX_CHARS: usize = 60;
const VOICE_GUIDE_MAX_CHARS: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CfgTab {
    Providers,
    General,
    Browser,
    Voice,
}

impl CfgTab {
    pub const ALL: [CfgTab; 4] = [CfgTab::Providers, CfgTab::General, CfgTab::Browser, CfgTab::Voice];

    pub fn label(self) -> &'static str {
        match self {
            CfgTab::Providers => "Providers & Models",
            CfgTab::General => "General & Safety",
            CfgTab::Browser => "Browser & ATS",
            CfgTab::Voice => "Voice & Privacy",
        }
    }
}

/// The two jobs a model does; matches the server's `ai::Role`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Primary,
    Scout,
}

/// What the provider modal configures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModalKind {
    ClaudeBridge,
    ChatGpt,
    CommandCode,
    Custom,
}

impl ModalKind {
    /// The server's provider name. Claude Bridge and ChatGPT run the signed-in CLI on this
    /// Mac (`claude`, `codex`); the server needs no key for them.
    pub fn provider(self) -> &'static str {
        match self {
            ModalKind::ClaudeBridge => "claude",
            ModalKind::ChatGpt => "codex",
            ModalKind::CommandCode => "commandcode",
            ModalKind::Custom => "custom",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CfgField {
    Key,
    BaseUrl,
    VoiceName,
    VoiceGuide,
}

pub(super) struct ProviderModal {
    pub kind: ModalKind,
    /// Opened from "+ Connect": shows the Claude Bridge / ChatGPT / Command Code switch.
    pub connect_tabs: bool,
    /// Command Code: use the CLI's saved login (`~/.commandcode/auth.json`) or a typed key.
    pub use_login: bool,
    /// The key found in `~/.commandcode/auth.json`, when there is one.
    pub login_key: Option<String>,
    pub key: TextEdit,
    pub base_url: TextEdit,
    /// Models the provider listed on the last test.
    pub available: Vec<String>,
    pub pinned: Vec<String>,
    pub show_all: bool,
    /// Last test: Ok(latency ms) or the error.
    pub test: Option<Result<u64, String>>,
}

pub(super) struct AgentCfg {
    pub demo: bool,
    pub tab: CfgTab,
    pub data: Value,
    pub modal: Option<ProviderModal>,
    /// The routing dropdown that is open.
    pub picker: Option<Route>,
    /// `Some` while the writing voice is being edited: (name, guidance).
    pub voice: Option<(TextEdit, TextEdit)>,
    pub focus: [FocusHandle; 4],
    pub note: Option<(bool, SharedString)>,
    pub busy: bool,
}

impl AgentCfg {
    pub fn new(demo: bool, cx: &mut gpui::App) -> Self {
        AgentCfg {
            demo,
            tab: CfgTab::Providers,
            data: if demo { demo_settings() } else { Value::Null },
            modal: None,
            picker: None,
            voice: None,
            focus: std::array::from_fn(|_| cx.focus_handle()),
            note: None,
            busy: false,
        }
    }

    pub fn focus_of(&self, f: CfgField) -> &FocusHandle {
        &self.focus[f as usize]
    }
}

/// The connected provider entry named `name`, if any.
pub(super) fn provider<'a>(data: &'a Value, name: &str) -> Option<&'a Value> {
    data["providers"].as_array()?.iter().find(|p| p["provider"] == name)
}

/// Every pinned model across connected providers, as "provider/model".
pub(super) fn model_refs(data: &Value) -> Vec<String> {
    data["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| {
            let name = p["provider"].as_str().unwrap_or("").to_string();
            p["models"].as_array().into_iter().flatten().filter_map(move |m| m.as_str().map(|m| format!("{name}/{m}")))
        })
        .collect()
}

/// "commandcode/z-ai/glm-4.6" -> "Command Code · z-ai/glm-4.6": the connection by name, so
/// models from several connected subscriptions read apart in one list.
pub(super) fn pretty(r: &str) -> String {
    match r.split_once('/') {
        Some((p, m)) => format!("{} · {m}", provider_label(p)),
        None => r.to_string(),
    }
}

/// The display name of a provider key.
fn provider_label(p: &str) -> &str {
    match p {
        "claude" => "Claude",
        "codex" => "ChatGPT",
        "commandcode" => "Command Code",
        "custom" => "Custom",
        other => other,
    }
}

/// The model a route uses, as the server resolves it: scout falls back to primary, both to
/// the server default.
pub(super) fn effective(data: &Value, route: Route) -> String {
    let own = match route {
        Route::Primary => data["primary"].as_str(),
        Route::Scout => data["scout"].as_str().or(data["primary"].as_str()),
    };
    match own {
        Some(r) => pretty(r),
        None if data["default"]["provider"] == "none" => "no model — connect a provider".into(),
        None => format!("server default / {}", default_model(data)),
    }
}

/// The server's fallback model: "fixture" means canned answers, "none" means there is no
/// model until a provider is connected.
pub(super) fn default_model(data: &Value) -> String {
    match data["default"]["provider"].as_str() {
        Some("fixture") | None => "demo answers".into(),
        Some("none") => "no model".into(),
        Some(p) => format!("{p} {}", data["default"]["model"].as_str().unwrap_or("")).trim().to_string(),
    }
}

/// The JSON `PUT /v1/agent/settings` takes, keeping whatever isn't being changed.
fn settings_body(data: &Value) -> Value {
    json!({
        "primary": data["primary"], "scout": data["scout"],
        "voice_name": data["voice"]["name"].as_str().unwrap_or(""),
        "voice_guide": data["voice"]["guide"].as_str().unwrap_or(""),
    })
}

/// The key the Command Code CLI saved after `/login`, if any.
fn command_code_login() -> Option<String> {
    let path = career_agent::secret::auth_json_path();
    match career_agent::secret::read_auth_json(&path) {
        Ok(found) => found.map(|s| s.expose().to_string()),
        Err(e) => {
            eprintln!("agent settings: cannot read {}: {e}", path.display());
            None
        }
    }
}

impl TrackerWindow {
    fn cfg_api(&self) -> Option<crate::api::ApiSource> {
        (!self.agent.demo && self.source.settings.is_some()).then(|| self.source.clone())
    }

    pub(super) fn cfg_say(&mut self, ok: bool, msg: impl Into<SharedString>) {
        self.agent.note = Some((ok, msg.into()));
    }

    /// Opens the page on `tab` (the header pill and ⌘, land on General & Safety).
    pub(super) fn cfg_show(&mut self, tab: CfgTab, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.tab = tab;
        self.set_page(Page::AgentSettings, window, cx);
    }

    pub(super) fn cfg_tab(&mut self, tab: CfgTab, cx: &mut Context<Self>) {
        self.agent.tab = tab;
        self.agent.picker = None;
        cx.notify();
    }

    /// Re-reads the settings; runs whenever the page is shown.
    pub(super) fn cfg_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.cfg_api() else { return };
        run(
            cx,
            move || source.api().ok_or("Not signed in to the server".to_string())?.agent_settings(),
            |this, result, cx| {
                match result {
                    Ok(v) => this.agent.data = v,
                    Err(e) => this.cfg_say(false, format!("Could not load agent settings: {e}")),
                }
                cx.notify();
            },
        );
    }

    /// Runs `work` against the server, shows `done_msg`, then re-reads the settings.
    fn cfg_act(
        &mut self,
        cx: &mut Context<Self>,
        done_msg: &'static str,
        work: impl FnOnce(&crate::api::Api) -> Result<(), String> + Send + 'static,
    ) {
        let Some(source) = self.cfg_api() else {
            return self.cfg_say(false, DEMO_NOTE);
        };
        self.agent.busy = true;
        run(
            cx,
            move || work(&source.api().ok_or("Not signed in to the server")?),
            move |this, result, cx| {
                this.agent.busy = false;
                match result {
                    Ok(()) => this.cfg_say(true, done_msg),
                    Err(e) => this.cfg_say(false, e),
                }
                this.cfg_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn cfg_toggle_picker(&mut self, route: Route, cx: &mut Context<Self>) {
        self.agent.picker = (self.agent.picker != Some(route)).then_some(route);
        cx.notify();
    }

    /// A routing pick; `None` returns the route to its fallback.
    pub(super) fn cfg_pick(&mut self, route: Route, model: Option<String>, cx: &mut Context<Self>) {
        self.agent.picker = None;
        let mut body = settings_body(&self.agent.data);
        body[match route {
            Route::Primary => "primary",
            Route::Scout => "scout",
        }] = json!(model);
        self.cfg_act(cx, "Model routing saved", move |api| api.put_agent_settings(&body));
    }

    pub(super) fn cfg_open_modal(&mut self, kind: ModalKind, connect_tabs: bool, window: &mut Window, cx: &mut Context<Self>) {
        let saved = provider(&self.agent.data, kind.provider()).cloned();
        let pinned: Vec<String> = saved
            .as_ref()
            .map(|p| p["models"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let base = saved.as_ref().and_then(|p| p["base_url"].as_str()).unwrap_or("");
        let login_key = (kind == ModalKind::CommandCode && !self.agent.demo).then(command_code_login).flatten();
        let available = if self.agent.demo && kind == ModalKind::CommandCode { demo_models() } else { pinned.clone() };
        self.agent.modal = Some(ProviderModal {
            kind,
            connect_tabs,
            use_login: login_key.is_some() || self.agent.demo,
            login_key,
            key: TextEdit::new(false, KEY_MAX_CHARS),
            base_url: TextEdit::new(false, URL_MAX_CHARS).with_text(base),
            available,
            pinned,
            show_all: false,
            test: None,
        });
        if kind == ModalKind::Custom {
            window.focus(self.agent.focus_of(CfgField::BaseUrl));
        }
        cx.notify();
    }

    pub(super) fn cfg_close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.modal = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    pub(super) fn cfg_modal_kind(&mut self, kind: ModalKind, window: &mut Window, cx: &mut Context<Self>) {
        self.cfg_open_modal(kind, true, window, cx);
    }

    pub(super) fn cfg_use_login(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.agent.modal {
            m.use_login = on;
            m.login_key = if on && !self.agent.demo { command_code_login() } else { m.login_key.take() };
        }
        if !on {
            window.focus(self.agent.focus_of(CfgField::Key));
        }
        cx.notify();
    }

    pub(super) fn cfg_pin(&mut self, model: String, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.agent.modal {
            match m.pinned.iter().position(|p| *p == model) {
                Some(i) => {
                    m.pinned.remove(i);
                }
                None => m.pinned.push(model),
            }
        }
        cx.notify();
    }

    pub(super) fn cfg_show_all(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.agent.modal {
            m.show_all = !m.show_all;
        }
        cx.notify();
    }

    /// The body for a provider save or test: the key only when one was given.
    fn modal_body(m: &ProviderModal) -> Value {
        let key = if m.use_login { m.login_key.clone() } else { Some(m.key.text.trim().to_string()).filter(|k| !k.is_empty()) };
        let base = Some(m.base_url.text.trim().to_string()).filter(|b| !b.is_empty() && m.kind == ModalKind::Custom);
        json!({ "api_key": key, "base_url": base, "models": m.pinned })
    }

    pub(super) fn cfg_test(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.agent.modal else { return };
        let name = m.kind.provider();
        if m.use_login && m.login_key.is_none() && !self.agent.demo {
            return self.cfg_say(false, "No Command Code login found — run `cmd login` in Terminal, or paste an API key");
        }
        let Some(source) = self.cfg_api() else {
            if let Some(m) = &mut self.agent.modal {
                m.test = Some(Ok(140));
            }
            return cx.notify();
        };
        let body = Self::modal_body(m);
        self.agent.busy = true;
        run(
            cx,
            move || source.api().ok_or("Not signed in to the server".to_string())?.test_provider(name, &body),
            |this, result, cx| {
                this.agent.busy = false;
                if let Some(m) = &mut this.agent.modal {
                    match result {
                        Ok(v) => {
                            m.available = v["models"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
                            // First test: pin a handful so the picker isn't empty.
                            if m.pinned.is_empty() {
                                m.pinned = m.available.iter().take(5).cloned().collect();
                            }
                            m.test = Some(Ok(v["latency_ms"].as_u64().unwrap_or(0)));
                        }
                        Err(e) => m.test = Some(Err(e)),
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Saves the provider; with no model chosen yet, its first pinned model becomes primary.
    pub(super) fn cfg_save_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &self.agent.modal else { return };
        let name = m.kind.provider();
        let body = Self::modal_body(m);
        let mut settings = settings_body(&self.agent.data);
        let adopt = settings["primary"].is_null().then(|| m.pinned.first().map(|f| format!("{name}/{f}"))).flatten();
        if let Some(r) = &adopt {
            settings["primary"] = json!(r);
        }
        if self.cfg_api().is_some() {
            self.cfg_close_modal(window, cx);
        }
        self.cfg_act(cx, "Provider saved", move |api| {
            api.put_provider(name, &body)?;
            if adopt.is_some() {
                api.put_agent_settings(&settings)?;
            }
            Ok(())
        });
    }

    pub(super) fn cfg_disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.agent.modal.as_ref().map(|m| m.kind.provider()) else { return };
        if self.cfg_api().is_some() {
            self.cfg_close_modal(window, cx);
        }
        self.cfg_act(cx, "Provider disconnected", move |api| api.delete_provider(name));
    }

    pub(super) fn cfg_edit_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = &self.agent.data["voice"];
        self.agent.voice = Some((
            TextEdit::new(false, VOICE_NAME_MAX_CHARS).with_text(v["name"].as_str().unwrap_or("")),
            TextEdit::new(false, VOICE_GUIDE_MAX_CHARS).with_text(v["guide"].as_str().unwrap_or("")),
        ));
        window.focus(self.agent.focus_of(CfgField::VoiceGuide));
        cx.notify();
    }

    pub(super) fn cfg_cancel_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.voice = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    pub(super) fn cfg_save_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, guide)) = self.agent.voice.take() else { return };
        let mut body = settings_body(&self.agent.data);
        body["voice_name"] = json!(name.text.trim());
        body["voice_guide"] = json!(guide.text.trim());
        window.focus(&self.root_focus);
        self.cfg_act(cx, "Writing voice saved — new drafts use it", move |api| api.put_agent_settings(&body));
    }

    fn cfg_edit(&self, f: CfgField) -> Option<&TextEdit> {
        match f {
            CfgField::Key => self.agent.modal.as_ref().map(|m| &m.key),
            CfgField::BaseUrl => self.agent.modal.as_ref().map(|m| &m.base_url),
            CfgField::VoiceName => self.agent.voice.as_ref().map(|(n, _)| n),
            CfgField::VoiceGuide => self.agent.voice.as_ref().map(|(_, g)| g),
        }
    }

    fn cfg_set_edit(&mut self, f: CfgField, next: TextEdit) {
        let a = &mut self.agent;
        match (f, &mut a.modal, &mut a.voice) {
            (CfgField::Key, Some(m), _) => m.key = next,
            (CfgField::BaseUrl, Some(m), _) => m.base_url = next,
            (CfgField::VoiceName, _, Some((n, _))) => *n = next,
            (CfgField::VoiceGuide, _, Some((_, g))) => *g = next,
            _ => {}
        }
    }

    pub(super) fn cfg_type(&mut self, f: CfgField, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.cfg_edit(f) else { return };
        let k = &e.keystroke;
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), k.modifiers.platform || k.modifiers.control) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => edit.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => {
                cx.stop_propagation();
                return match f {
                    CfgField::Key | CfgField::BaseUrl => self.cfg_test(cx),
                    CfgField::VoiceName | CfgField::VoiceGuide => self.cfg_save_voice(window, cx),
                };
            }
            KeyOutcome::Cancel => {
                cx.stop_propagation();
                return match f {
                    CfgField::Key | CfgField::BaseUrl => self.cfg_close_modal(window, cx),
                    CfgField::VoiceName | CfgField::VoiceGuide => self.cfg_cancel_voice(window, cx),
                };
            }
            KeyOutcome::Ignore => return,
        };
        self.cfg_set_edit(f, next);
        cx.stop_propagation();
        cx.notify();
    }
}

fn demo_models() -> Vec<String> {
    [
        "claude-sonnet-4-5", "deepseek-v3.2", "deepseek-r1", "gemini-2.5-pro", "gemini-2.5-flash", "glm-4.6",
        "glm-4.5-air", "gpt-oss-120b", "kimi-k2", "kimi-k2-thinking", "llama-4-maverick", "minimax-m2", "mistral-large",
        "qwen-3-coder", "qwen-3-max", "qwen-3-235b", "z-ai/glm-5.3-flash", "grok-code-fast",
    ]
    .map(str::to_string)
    .to_vec()
}

/// The page's demo state, shaped like `/v1/agent/settings`.
fn demo_settings() -> Value {
    json!({
        "primary": "commandcode/kimi-k2",
        "scout": "commandcode/glm-4.6",
        "voice": {"name": "Direct & Metric-Led", "guide": "Avoid buzzwords like ‘passionate’ or ‘synergy’. Lead with shipped craft and concrete numbers."},
        "providers": [{
            "provider": "commandcode", "base_url": "https://api.commandcode.ai/provider/v1", "key_hint": "8f2a",
            "models": ["deepseek-v3.2", "gemini-2.5-pro", "kimi-k2", "qwen-3-coder", "glm-4.6"],
        }],
        "default": {"provider": "fixture", "model": "gpt-4o-mini"},
        "allow_local": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_fall_back_like_the_server() {
        let mut d = demo_settings();
        assert_eq!(effective(&d, Route::Primary), "Command Code · kimi-k2");
        assert_eq!(effective(&d, Route::Scout), "Command Code · glm-4.6");
        d["scout"] = Value::Null;
        assert_eq!(effective(&d, Route::Scout), "Command Code · kimi-k2", "scout falls back to primary");
        d["primary"] = Value::Null;
        assert_eq!(effective(&d, Route::Primary), "server default / demo answers");
        d["default"] = json!({"provider": "openai", "model": "gpt-4o-mini"});
        assert_eq!(default_model(&d), "openai gpt-4o-mini");
        // The installed server has no model of its own until a provider is connected.
        d["default"] = json!({"provider": "none", "model": "gpt-4o-mini"});
        assert_eq!(effective(&d, Route::Primary), "no model — connect a provider");
    }

    #[test]
    fn models_from_every_connected_provider_share_one_list() {
        let d = json!({"providers": [
            {"provider": "claude", "models": ["sonnet"]},
            {"provider": "codex", "models": ["gpt-6.2-sol"]},
            {"provider": "commandcode", "models": ["kimi-k2", "z-ai/glm-5"]},
            {"provider": "custom", "models": []},
        ]});
        assert_eq!(model_refs(&d), ["claude/sonnet", "codex/gpt-6.2-sol", "commandcode/kimi-k2", "commandcode/z-ai/glm-5"]);
        assert_eq!(pretty("codex/gpt-6.2-sol"), "ChatGPT · gpt-6.2-sol");
        assert_eq!(pretty("commandcode/z-ai/glm-5"), "Command Code · z-ai/glm-5", "model ids keep their slashes");
        assert!(provider(&d, "custom").is_some() && provider(&d, "nope").is_none());
    }

    #[test]
    fn settings_body_keeps_unchanged_fields() {
        let b = settings_body(&demo_settings());
        assert_eq!(b["primary"], "commandcode/kimi-k2");
        assert_eq!(b["voice_name"], "Direct & Metric-Led");
        assert_eq!(settings_body(&json!({}))["voice_guide"], "");
    }

    #[test]
    fn every_provider_kind_connects_under_its_server_name() {
        assert_eq!(ModalKind::CommandCode.provider(), "commandcode");
        assert_eq!(ModalKind::Custom.provider(), "custom");
        assert_eq!(ModalKind::ClaudeBridge.provider(), "claude");
        assert_eq!(ModalKind::ChatGpt.provider(), "codex");
    }
}
