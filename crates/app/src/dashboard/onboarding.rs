//! `OnboardingPage` (M2.8): the 9-step first-run flow — welcome, account/API
//! URL + token, connect test, bio paste, preferences, sources, Gmail, review.
//! Local state only; "Finish" writes `server_url`, stores the token, uploads
//! the bio document, puts preferences, and opens the Overview page.

use super::jobs;
use super::theme;
use crate::api::Api;
use crate::dashboard::{DashboardPage, Signals};
use crate::session::{self, Session};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use career_core::Store;
use gpui::{
    div, prelude::*, px, rgb, Context, IntoElement, KeyDownEvent, Render, SharedString, Window,
};
use serde_json::json;
use std::rc::Rc;

const STEPS: [&str; 9] = [
    "Welcome",
    "Account",
    "Connect",
    "Bio",
    "Preferences",
    "Sources",
    "Email",
    "Review",
    "Done",
];

pub struct OnboardingPage {
    step: usize,
    url_edit: TextEdit,
    token_edit: TextEdit,
    bio_edit: TextEdit,
    roles_edit: TextEdit,
    sources_edit: TextEdit,
    focus: usize, // which edit gets keys: 0=url,1=token,2=bio,3=roles,4=sources
    probe: Rc<std::cell::RefCell<Option<Result<(), String>>>>,
    store: Rc<Store>,
    signals: Rc<Signals>,
    font: SharedString,
}

impl OnboardingPage {
    pub fn new(
        store: Rc<Store>,
        signals: Rc<Signals>,
        font: SharedString,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            step: 0,
            url_edit: TextEdit::new(false, 200).with_text("http://127.0.0.1:8080"),
            token_edit: TextEdit::new(false, 200),
            bio_edit: TextEdit::new(true, 20_000),
            roles_edit: TextEdit::new(false, 300),
            sources_edit: TextEdit::new(true, 1000),
            focus: 0,
            probe: Rc::new(std::cell::RefCell::new(None)),
            store,
            signals,
            font,
        }
    }

    fn session(&self) -> Session {
        Session {
            api_url: self.url_edit.text.trim_end_matches('/').to_string(),
            token: self.token_edit.text.clone(),
        }
    }

    fn edit_mut(&mut self, i: usize) -> Option<&mut TextEdit> {
        match i {
            0 => Some(&mut self.url_edit),
            1 => Some(&mut self.token_edit),
            2 => Some(&mut self.bio_edit),
            3 => Some(&mut self.roles_edit),
            4 => Some(&mut self.sources_edit),
            _ => None,
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(edit) = self.edit_mut(self.focus).map(|e| e.clone()) else { return };
        match apply_key(&edit, &e.keystroke.key, e.keystroke.key_char.as_deref(), e.keystroke.modifiers.platform) {
            KeyOutcome::Changed(next) => {
                if let Some(slot) = self.edit_mut(self.focus) {
                    *slot = next;
                }
                cx.notify();
            }
            KeyOutcome::Submit => self.next(cx),
            _ => {}
        }
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        self.step = (self.step + 1).min(STEPS.len() - 1);
        self.focus = match self.step { 1 => 1, 3 => 2, 4 => 3, 5 => 4, _ => 0 };
        cx.notify();
    }
    fn back(&mut self, cx: &mut Context<Self>) {
        self.step = self.step.saturating_sub(1);
        cx.notify();
    }

    /// Connect test: probe the API with the entered URL+token.
    fn test_connection(&mut self, cx: &mut Context<Self>) {
        let sess = self.session();
        let probe = self.probe.clone();
        jobs::run(
            cx,
            move || Api::new(&sess).ping(),
            move |this, r, cx| {
                *probe.borrow_mut() = Some(r);
                this.next(cx);
            },
        );
    }

    /// Finish: persist settings+token, upload bio, put preferences, open the dashboard.
    fn finish(&mut self, cx: &mut Context<Self>) {
        let sess = self.session();
        let bio = self.bio_edit.text.clone();
        let roles: Vec<String> = self
            .roles_edit
            .text
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let sources: Vec<String> = self
            .sources_edit
            .text
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let url = sess.api_url.clone();
        let token = sess.token.clone();
        jobs::run(
            cx,
            move || {
                let mut s = career_core::Settings::default();
                s.server_url = url;
                session::store_token(&token, None)?;
                let api = Api::new(&Session { api_url: s.server_url.clone(), token });
                if !bio.trim().is_empty() {
                    let _ = api.upload_document("bio.txt", "text/plain", bio.as_bytes().to_vec());
                }
                let _ = api.put_preferences(&json!({
                    "roles": roles,
                    "policy": {"sources": sources},
                }));
                Ok::<(), String>(())
            },
            move |this, _r, cx| {
                this.signals.open_dashboard.set(Some(DashboardPage::Overview));
                cx.notify();
            },
        );
    }

    pub fn shown(&self, _cx: &mut Context<Self>) {}
}

fn primary(label: &'static str, id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(14.))
        .py(px(8.))
        .rounded(px(8.))
        .bg(rgb(theme::ACCENT))
        .text_color(rgb(theme::ON_ACCENT))
        .text_size(px(13.))
        .child(label)
}

fn ghost(label: &'static str, id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(14.))
        .py(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(theme::DIVIDER))
        .text_color(rgb(theme::MUTED))
        .text_size(px(13.))
        .child(label)
}

impl OnboardingPage {
    fn edit_box(&self, i: usize, placeholder: &str, max_rows: usize) -> impl IntoElement {
        let edit = match i {
            0 => &self.url_edit,
            1 => &self.token_edit,
            2 => &self.bio_edit,
            3 => &self.roles_edit,
            _ => &self.sources_edit,
        };
        div()
            .p(px(8.))
            .rounded(px(8.))
            .bg(rgb(theme::CARD))
            .border_1()
            .border_color(rgb(theme::DIVIDER))
            .child(crate::text_field::view(
                edit,
                self.focus == i,
                placeholder,
                self.font.clone(),
                90,
                max_rows,
            ))
    }

    fn step_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        match self.step {
            0 => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().text_size(px(20.)).child("Welcome to Career Island"))
                .child(div().text_size(px(13.)).text_color(rgb(theme::MUTED)).child(
                    "An agent that finds roles, scores them against your profile, prepares \
                     application packages, and asks before it sends anything.",
                ))
                .child(primary("Get started", "ob-start").on_click(cx.listener(|this, _, _, cx| this.next(cx))))
                .into_any_element(),
            1 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Account"))
                .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child("Server URL"))
                .child(self.edit_box(0, "http://127.0.0.1:8080", 1))
                .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child("API token"))
                .child(self.edit_box(1, "ci_…", 1))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Next", "ob-next").on_click(cx.listener(|this, _, _, cx| this.next(cx)))),
                )
                .into_any_element(),
            2 => {
                let probe = self.probe.borrow();
                let msg = match &*probe {
                    None => SharedString::from("Press Test to verify the URL + token."),
                    Some(Ok(())) => SharedString::from("Connected."),
                    Some(Err(e)) => SharedString::from(format!("Failed: {e}")),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().text_size(px(15.)).child("Connect"))
                    .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(msg))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                            .child(primary("Test & continue", "ob-test").on_click(cx.listener(|this, _, _, cx| this.test_connection(cx)))),
                    )
                    .into_any_element()
            }
            3 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Your bio / CV text"))
                .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child("Paste anything; it uploads as a source document."))
                .child(self.edit_box(2, "Paste bio or CV text…", 10))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Next", "ob-next").on_click(cx.listener(|this, _, _, cx| this.next(cx)))),
                )
                .into_any_element(),
            4 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Preferences"))
                .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child("Roles (comma separated)"))
                .child(self.edit_box(3, "Platform Engineer, SRE", 1))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Next", "ob-next").on_click(cx.listener(|this, _, _, cx| this.next(cx)))),
                )
                .into_any_element(),
            5 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Sources"))
                .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child("Board URLs, one per line (Greenhouse, Lever, Ashby, or any posting URL)."))
                .child(self.edit_box(4, "https://boards.greenhouse.io/acme", 5))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Next", "ob-next").on_click(cx.listener(|this, _, _, cx| this.next(cx)))),
                )
                .into_any_element(),
            6 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Email"))
                .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child("Gmail can be connected later from Integrations."))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Skip for now", "ob-skip").on_click(cx.listener(|this, _, _, cx| this.next(cx)))),
                )
                .into_any_element(),
            7 => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("Review"))
                .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(format!(
                    "Server: {}\nRoles: {}\nSources: {}",
                    self.url_edit.text,
                    self.roles_edit.text,
                    self.sources_edit.text,
                )))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ghost("Back", "ob-back").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                        .child(primary("Finish", "ob-finish").on_click(cx.listener(|this, _, _, cx| this.finish(cx)))),
                )
                .into_any_element(),
            _ => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(15.)).child("All set"))
                .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child("Opening the dashboard…"))
                .into_any_element(),
        }
    }
}

impl Render for OnboardingPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dots = STEPS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                div()
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .text_size(px(9.))
                    .when(i == self.step, |d| d.bg(rgb(theme::CHIP)).text_color(rgb(0xffffff)))
                    .when(i != self.step, |d| d.text_color(rgb(theme::FAINT)))
                    .child(*name)
            })
            .collect::<Vec<_>>();
        div()
            .size_full()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .on_key_down(cx.listener(|this, e, _w, cx| this.on_key(e, cx)))
            .child(div().flex().gap(px(4.)).children(dots))
            .child(self.step_body(cx))
    }
}
