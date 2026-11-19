//! `ApplyWindow` (M5.5): the assisted-apply companion. M5.1 ruled out an
//! embedded browser, so the form itself opens in the default browser; this
//! small window holds the package (answers to paste, one click per field) and
//! the evidence buttons that close the server-side apply session.

use std::rc::Rc;

use career_core::settings::Settings;
use career_core::store::Store;
use gpui::{div, prelude::*, px, rgb, Context, IntoElement, MouseButton, Render, SharedString, Window};
use serde_json::Value;

use crate::api::Api;
use crate::dashboard::{jobs, theme};
use crate::session::{self, Session};

pub struct ApplyWindow {
    session_data: Option<Session>,
    session: String,
    url: String,
    title: String,
    detail: Option<Value>,
    note: SharedString,
    font: SharedString,
    done: bool,
}

/// Opens the floating apply window; called after `apply_session` took the lease.
pub fn open(
    session: String,
    url: String,
    title: String,
    store: Rc<Store>,
    font: SharedString,
    cx: &mut gpui::App,
) {
    let _ = cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
                None,
                gpui::size(px(480.), px(560.)),
                cx,
            ))),
            kind: gpui::WindowKind::Floating,
            focus: true,
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| {
                let settings = Settings::load(&store).unwrap_or_default();
                let session_data = session::resolve(&settings, None);
                let mut w = ApplyWindow {
                    session_data,
                    session,
                    url,
                    title,
                    detail: None,
                    note: SharedString::from(""),
                    font: font.clone(),
                    done: false,
                };
                w.load_detail(cx);
                w
            })
        },
    );
}

impl ApplyWindow {
    fn load_detail(&mut self, cx: &mut Context<Self>) {
        // The package (prepared answers) rides on GET /v1/applications/{id};
        // the session carries app_id in its token payload — easiest is to
        // list applications and find the submitting one.
        let Some(api) = self.api() else { return };
        jobs::run(
            cx,
            move || api.list_applications().and_then(|v| {
                v["applications"].as_array().cloned().unwrap_or_default()
                    .into_iter()
                    .find(|a| a["status"].as_str() == Some("submitting"))
                    .map(|a| api.get_application(a["id"].as_str().unwrap_or("")))
                    .unwrap_or_else(|| Ok(Value::Null))
            }),
            |this, v, cx| {
                match v {
                    Ok(v) => this.detail = Some(v),
                    Err(e) => this.note = SharedString::from(format!("Package load failed: {e}")),
                }
                cx.notify();
            },
        );
    }

    fn api(&self) -> Option<Api> {
        self.session_data.as_ref().map(Api::new)
    }

    fn send_abandon(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.note = "No server session.".into();
            cx.notify();
            return;
        };
        let session = self.session.clone();
        jobs::run(
            cx,
            move || api.abandon(&session),
            |this, r, cx| {
                this.note = SharedString::from(match r {
                    Ok(()) => "Abandoned - the application is back to ready.".into(),
                    Err(e) => format!("Failed: {e}"),
                });
                cx.notify();
            },
        );
    }

    fn send_evidence(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.note = "No server session.".into();
            cx.notify();
            return;
        };
        let session = self.session.clone();
        jobs::run(
            cx,
            move || api.evidence(&session, kind, None, None),
            |this, r, cx| {
                match r {
                    Ok(()) => {
                        this.done = true;
                        this.note = "Recorded. You can close this window.".into();
                    }
                    Err(e) => this.note = SharedString::from(format!("Failed: {e}")),
                }
                cx.notify();
            },
        );
    }

    fn answer_rows(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let Some(d) = &self.detail else { return vec![] };
        d["approvals"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, a)| {
                let label = a["question"].as_str().unwrap_or("field").to_string();
                let text = a["answer"].as_str().unwrap_or("").to_string();
                div()
                    .id(("ans", i))
                    .flex()
                    .justify_between()
                    .items_center()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(div().flex_1().min_w_0().text_size(px(12.)).child(label))
                    .child(
                        div()
                            .id(("copy", i))
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(rgb(theme::CHIP))
                            .text_size(px(11.))
                            .cursor(gpui::CursorStyle::PointingHand)
                            .child("Copy")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for ApplyWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let url = self.url.clone();
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::BG))
            .font_family(self.font.clone())
            .text_color(rgb(theme::TEXT))
            .p(px(16.))
            .gap(px(10.))
            .on_mouse_down(MouseButton::Left, |_, _, _| {})
            .child(div().text_size(px(15.)).child(SharedString::from(self.title.clone())))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child("The form opens in your browser. Paste the answers below, then tell the agent what happened."),
            )
            .child(
                div()
                    .id("open-form")
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(rgb(theme::ACCENT))
                    .text_color(rgb(theme::ON_ACCENT))
                    .text_size(px(13.))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child("Open application form")
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        for row in self.answer_rows(cx) {
            root = root.child(row);
        }
        root = root
            .child(div().flex_1())
            .child(
                div()
                    .id("confirm")
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(rgb(theme::GOOD))
                    .text_size(px(12.))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child("Submitted - I saw the confirmation")
                    .on_click(cx.listener(|this, _, _, cx| this.send_evidence("confirmation_page", cx))),
            )
            .child(
                div()
                    .id("clicked-no-confirm")
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(rgb(theme::CHIP))
                    .text_size(px(12.))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child("I clicked submit - no confirmation seen")
                    .on_click(cx.listener(|this, _, _, cx| this.send_evidence("submit_clicked_no_confirmation", cx))),
            )
            .child(
                div()
                    .id("self-reported")
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(rgb(theme::CHIP))
                    .text_size(px(12.))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child("I submitted it myself earlier")
                    .on_click(cx.listener(|this, _, _, cx| this.send_evidence("user_reported", cx))),
            )
            .child(
                div()
                    .id("abandon")
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(rgb(theme::BAD))
                    .text_size(px(12.))
                    .cursor(gpui::CursorStyle::PointingHand)
                    .child("Abandon (no submit)")
                    .on_click(cx.listener(|this, _, _, cx| this.send_abandon(cx))),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::FAINT))
                    .child(self.note.clone()),
            );
        root
    }
}
