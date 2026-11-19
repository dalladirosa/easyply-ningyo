//! `ServerPage`: a dashboard page whose content is fetched from the server
//! (snapshot, applications, approvals, integrations, agent state). One enum
//! per page kind; the render is a compact card list. Actions post back through
//! `Api`, then refetch.

use super::jobs;
use crate::api::Api;
use crate::dashboard::theme;
use crate::session::{self, Session};
use gpui::{div, prelude::*, px, rgb, Context, IntoElement, Render, SharedString, Window};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// Which server-backed page this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerPageKind {
    Overview,
    Applications,
    Approvals,
    Integrations,
    Agent,
    History,
}

impl ServerPageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Applications => "Applications",
            Self::Approvals => "Approvals",
            Self::Integrations => "Integrations",
            Self::Agent => "Agent",
            Self::History => "History",
        }
    }
}

enum Load {
    Idle,
    Loading,
    Ready(Value),
    Failed(String),
}

pub struct ServerPage {
    kind: ServerPageKind,
    session: Option<Session>,
    data: Rc<RefCell<Load>>,
    /// Free-text action input (e.g. "add source URL").
    input: Rc<RefCell<String>>,
    font: SharedString,
    store: Rc<career_core::Store>,
}

impl ServerPage {
    pub fn new(
        kind: ServerPageKind,
        _signals: Rc<crate::dashboard::Signals>,
        font: SharedString,
        store: Rc<career_core::Store>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = career_core::Settings::load(&store).unwrap_or_default();
        let session = session::resolve(&settings, None);
        let this = Self {
            kind,
            session,
            data: Rc::new(RefCell::new(Load::Idle)),
            input: Rc::new(RefCell::new(String::new())),
            font,
            store,
        };
        this.refresh(cx);
        this
    }

    fn api(&self) -> Option<Api> {
        self.session.as_ref().map(Api::new)
    }

    /// Fetch this page's JSON from the server on a background thread.
    fn refresh(&self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else { return };
        let kind = self.kind;
        let data = self.data.clone();
        *data.borrow_mut() = Load::Loading;
        jobs::run(
            cx,
            move || match kind {
                ServerPageKind::Overview => api.snapshot(),
                ServerPageKind::Applications => api.list_applications(),
                ServerPageKind::Approvals => api.list_approvals(),
                ServerPageKind::Integrations => api
                    .list_integrations()
                    .map(|i| json!({"integrations": i, "emails": api.list_emails().unwrap_or(Value::Null), "interviews": api.list_interviews().unwrap_or(Value::Null)})),
                ServerPageKind::Agent => api
                    .agent_state()
                    .map(|a| json!({"agent": a, "sources": api.list_sources().unwrap_or(Value::Null)})),
                ServerPageKind::History => api.snapshot().map(|s| json!({"activity": s["activity"].clone()})),
            },
            {
                let data = data.clone();
                move |_this, result, cx| {
                    *data.borrow_mut() = match result {
                        Ok(v) => Load::Ready(v),
                        Err(e) => Load::Failed(e),
                    };
                    cx.notify();
                }
            },
        );
    }

    /// Run an API action then refresh.
    fn act(&self, cx: &mut Context<Self>, f: impl FnOnce(&Api) -> Result<(), String> + Send + 'static) {
        let Some(api) = self.api() else { return };
        let data = self.data.clone();
        let kind = self.kind;
        jobs::run(
            cx,
            move || f(&api).and_then(|_| match kind {
                ServerPageKind::Overview => api.snapshot(),
                ServerPageKind::Applications => api.list_applications(),
                ServerPageKind::Approvals => api.list_approvals(),
                ServerPageKind::Integrations => api.list_integrations(),
                ServerPageKind::Agent => api.agent_state(),
                ServerPageKind::History => api.snapshot().map(|s| json!({"activity": s["activity"].clone()})),
            }),
            {
                let data = data.clone();
                move |_this, result, cx| {
                    *data.borrow_mut() = match result {
                        Ok(v) => Load::Ready(v),
                        Err(e) => Load::Failed(e),
                    };
                    cx.notify();
                }
            },
        );
    }

    pub fn shown(&self, cx: &mut Context<Self>) {
        self.refresh(cx);
    }
}

fn row(label: impl Into<SharedString>, sub: impl Into<SharedString>, right: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(10.))
        .py(px(7.))
        .border_b_1()
        .border_color(rgb(theme::DIVIDER))
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().text_size(px(12.)).child(label.into()))
                .child(div().text_size(px(10.)).text_color(rgb(theme::MUTED)).child(sub.into())),
        )
        .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child(right.into()))
}

fn vget<'a>(v: &'a Value, k: &str) -> &'a Value {
    &v[k]
}

impl Render for ServerPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.data.borrow();
        let body = match &*data {
            Load::Idle | Load::Loading => div().p(px(16.)).text_color(rgb(theme::MUTED)).child("Loading…").into_any_element(),
            Load::Failed(e) => div().p(px(16.)).text_color(rgb(theme::BAD)).child(format!("Error: {e}")).into_any_element(),
            Load::Ready(v) => self.render_ready(v, cx).into_any_element(),
        };
        div().size_full().overflow_hidden().child(body)
    }
}

impl ServerPage {
    fn render_ready(&self, v: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        match self.kind {
            ServerPageKind::Overview => self.overview(v, cx).into_any_element(),
            ServerPageKind::Applications => self.applications(v, cx).into_any_element(),
            ServerPageKind::Approvals => self.approvals(v, cx).into_any_element(),
            ServerPageKind::Integrations => self.integrations(v, cx).into_any_element(),
            ServerPageKind::Agent => self.agent(v, cx).into_any_element(),
            ServerPageKind::History => self.history(v, cx).into_any_element(),
        }
    }

    fn overview(&self, v: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let today = &v["today"];
        let counts = [
            ("Discovered", today["discovered"].as_u64().unwrap_or(0)),
            ("Matched", today["matched"].as_u64().unwrap_or(0)),
            ("Prepared", today["prepared"].as_u64().unwrap_or(0)),
            ("Submitted", today["submitted_confirmed"].as_u64().unwrap_or(0)),
            ("Approvals", today["approvals_pending"].as_u64().unwrap_or(0)),
        ];
        let chips = counts
            .iter()
            .map(|(l, n)| {
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(rgb(theme::CARD))
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(18.)).child(n.to_string()))
                    .child(div().text_size(px(10.)).text_color(rgb(theme::MUTED)).child(*l))
            })
            .collect::<Vec<_>>();
        let agent = &v["agent"];
        let agent_line = format!(
            "{} · {}",
            agent["state"].as_str().unwrap_or("idle"),
            agent["current"].as_str().unwrap_or("nothing running")
        );
        let paused = agent["paused"].as_bool().unwrap_or(false);
        let pause_label = if paused { "Resume agent" } else { "Pause agent" };
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().gap(px(8.)).children(chips))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().text_size(px(12.)).child(format!("Agent: {agent_line}")))
                    .child(
                        div()
                            .id("pause-btn")
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(rgb(theme::ACCENT))
                            .text_color(rgb(0xffffff))
                            .text_size(px(11.))
                            .child(pause_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(cx, move |api| api.set_agent_paused(!paused))
                            })),
                    ),
            )
            .child(
                div()
                    .id("run-discovery")
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(theme::DIVIDER))
                    .text_size(px(11.))
                    .child("Run discovery now")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.act(cx, |api| api.run_discovery())
                    })),
            )
    }

    fn applications(&self, v: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = v["applications"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|a| {
                let id = a["id"].as_str().unwrap_or("").to_string();
                let title = format!("{} @ {}", a["role"].as_str().unwrap_or("?"), a["company"].as_str().unwrap_or("?"));
                let sub = format!("{} · score {}", a["status"].as_str().unwrap_or("?"), a["score"].as_u64().map(|s| s.to_string()).unwrap_or("-".into()));
                let aid = id.clone();
                let status = a["status"].as_str().unwrap_or("?").to_string();
                let title_s = title.clone();
                let store = self.store.clone();
                let font = self.font.clone();
                div()
                    .id(SharedString::from(id.clone()))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child(row(title, sub, ""))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        let id = aid.clone();
                        let st = status.clone();
                        let title_s = title_s.clone();
                        let store = store.clone();
                        let font = font.clone();
                        if st == "manual_handoff" {
                            // M5.6: fetch the handoff kit and put it on the clipboard.
                            if let Some(api) = this.api() {
                                match api.handoff(&id) {
                                    Ok(kit) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(kit)),
                                    Err(e) => eprintln!("handoff: {e}"),
                                }
                            }
                        } else if st == "ready_to_submit" || st == "prepared" || st == "submitting" {
                            // M5.5: take the submit lease, then open the assisted window.
                            if let Some(api) = this.api() {
                                match api.apply_session(&id) {
                                    Ok(v) => {
                                        let sid = v["session_id"].as_str().unwrap_or("").to_string();
                                        let url = v["url"].as_str().unwrap_or("").to_string();
                                        super::apply_window::open(sid, url, title_s, store, font, cx);
                                    }
                                    Err(e) => eprintln!("apply-session: {e}"),
                                }
                            }
                        } else {
                            this.act(cx, move |api| api.prepare(&id));
                        }
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        div().flex().flex_col().children(rows)
    }

    fn approvals(&self, v: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = v["approvals"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|a| {
                let id = a["id"].as_str().unwrap_or("").to_string();
                let q = a["question"].as_str().unwrap_or("?").to_string();
                let sub = format!("{} · {}", a["kind"].as_str().unwrap_or("?"), a["category"].as_str().unwrap_or(""));
                let aid = id.clone();
                let approve = aid.clone();
                let skip = id.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .py(px(7.))
                    .border_b_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(div().flex().flex_col().child(div().text_size(px(12.)).child(q)).child(div().text_size(px(10.)).text_color(rgb(theme::MUTED)).child(sub)))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                div().id(SharedString::from(format!("ap-{approve}"))).px(px(7.)).py(px(3.)).rounded(px(5.)).bg(rgb(theme::GOOD)).text_size(px(10.)).child("Approve")
                                    .on_click(cx.listener(move |this, _, _, cx| { let id = approve.clone(); this.act(cx, move |api| api.resolve_approval(&id, "approve", None)) })),
                            )
                            .child(
                                div().id(SharedString::from(format!("sk-{skip}"))).px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(rgb(theme::DIVIDER)).text_size(px(10.)).child("Skip")
                                    .on_click(cx.listener(move |this, _, _, cx| { let id = skip.clone(); this.act(cx, move |api| api.resolve_approval(&id, "skip", None)) })),
                            ),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        div().flex().flex_col().children(rows)
    }

    fn integrations(&self, v: &Value, _cx: &mut Context<Self>) -> impl IntoElement {
        let integ = v["integrations"].as_array().cloned().unwrap_or_default();
        let mut rows: Vec<_> = integ
            .iter()
            .map(|c| {
                row(
                    format!("{} ({})", c["provider"].as_str().unwrap_or("?"), c["address"].as_str().unwrap_or("?")),
                    format!("{} · last sync {}", c["status"].as_str().unwrap_or("?"), c["last_synced_at"].as_str().unwrap_or("never")),
                    "",
                )
                .into_any_element()
            })
            .collect();
        for e in v["emails"].as_array().cloned().unwrap_or_default().iter().take(8) {
            rows.push(row(
                e["subject"].as_str().unwrap_or("?").to_string(),
                format!("{} · {}", e["sender"].as_str().unwrap_or(""), e["kind"].as_str().unwrap_or("")),
                e["received_at"].as_str().unwrap_or("")[..10].to_string(),
            ).into_any_element());
        }
        div().flex().flex_col().children(rows)
    }

    fn agent(&self, v: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let a = &v["agent"]["agent"];
        let paused = a["paused"].as_bool().unwrap_or(false);
        let mut rows = vec![
            row("State", format!("{} · autonomy {}", a["state"].as_str().unwrap_or("?"), a["autonomy"].as_str().unwrap_or("?")), "").into_any_element(),
            row("Current", a["current"].as_str().unwrap_or("idle").to_string(), "").into_any_element(),
        ];
        for s in v["sources"].as_array().cloned().unwrap_or_default() {
            rows.push(row(s["token"].as_str().unwrap_or("?").to_string(), s["ats"].as_str().unwrap_or("").to_string(), "").into_any_element());
        }
        let add = self.input.clone();
        div()
            .flex()
            .flex_col()
            .children(rows)
            .child(
                div().flex().gap(px(6.)).p(px(10.))
                    .child(
                        div().id("pause-agent").px(px(8.)).py(px(4.)).rounded(px(6.)).bg(rgb(theme::ACCENT)).text_color(rgb(0xffffff)).text_size(px(11.))
                            .child(if paused { "Resume" } else { "Pause" })
                            .on_click(cx.listener(move |this, _, _, cx| this.act(cx, move |api| api.set_agent_paused(!paused)))),
                    )
                    .child(
                        div().id("run-disc").px(px(8.)).py(px(4.)).rounded(px(6.)).border_1().border_color(rgb(theme::DIVIDER)).text_size(px(11.))
                            .child("Run discovery")
                            .on_click(cx.listener(move |this, _, _, cx| this.act(cx, |api| api.run_discovery()))),
                    )
                    .child(
                        div().id("add-src").px(px(8.)).py(px(4.)).rounded(px(6.)).border_1().border_color(rgb(theme::DIVIDER)).text_size(px(11.))
                            .child(format!("Add: {}", add.borrow().clone()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let url = this.input.borrow().clone();
                                this.act(cx, move |api| api.add_source(&url).map(|_| ()))
                            })),
                    ),
            )
    }

    fn history(&self, v: &Value, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = v["activity"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|e| {
                row(
                    e["message"].as_str().unwrap_or("?").to_string(),
                    e["kind"].as_str().unwrap_or("").to_string(),
                    e["at"].as_str().unwrap_or("")[..16].replace('T', " "),
                )
                .into_any_element()
            })
            .collect::<Vec<_>>();
        div().flex().flex_col().children(rows)
    }
}
