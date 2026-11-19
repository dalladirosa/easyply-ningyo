//! The Connection page: provider settings, the key, and Test connection.

use super::connection::{run_test, valid_base_url, TestReport};
use super::jobs;
use crate::dashboard::{key_source, KeySource, Signals};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{ClipboardItem, Context, FocusHandle, KeyDownEvent, SharedString, Window};
use career_agent::secret::{auth_json_path, keychain, read_auth_json, Secret};
use career_core::{Settings, Store};
use std::rc::Rc;

const FIELD_COLS: usize = 48;
const FIELD_MAX_CHARS: usize = 200;

#[derive(Clone, Copy)]
enum Field {
    Url,
    Model,
}

pub struct ConnectionPage {
    store: Rc<Store>,
    signals: Rc<Signals>,
    font: SharedString,
    url: TextEdit,
    model: TextEdit,
    url_focus: FocusHandle,
    model_focus: FocusHandle,
    key_focus: FocusHandle,
    /// `None` while the Keychain check runs in the background.
    key: Option<KeySource>,
    /// The Command Code login file exists (checked when the page opens and after each key change).
    auth_json: bool,
    busy: bool,
    /// Last result line and whether it is good news.
    status: Option<(bool, SharedString)>,
}

impl ConnectionPage {
    pub fn new(
        store: Rc<Store>,
        signals: Rc<Signals>,
        font: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Settings::load(&store).unwrap_or_default();
        jobs::run(cx, key_source, |this, source, cx| {
            this.key_checked(source, cx)
        });
        let edit = TextEdit::new(false, FIELD_MAX_CHARS);
        ConnectionPage {
            store,
            signals,
            font,
            url: edit.with_text(&settings.provider_base_url),
            model: edit.with_text(&settings.provider_model),
            url_focus: cx.focus_handle(),
            model_focus: cx.focus_handle(),
            key_focus: cx.focus_handle(),
            key: None,
            auth_json: auth_json_path().exists(),
            busy: false,
            status: None,
        }
    }

    fn key_checked(&mut self, source: KeySource, cx: &mut Context<Self>) {
        self.key = Some(source);
        self.signals.key_known.set(Some(source != KeySource::None));
        self.auth_json = auth_json_path().exists();
        cx.notify();
    }

    fn say(&mut self, good: bool, text: impl Into<SharedString>) {
        self.status = Some((good, text.into()));
    }

    /// Validates and stores the two fields. A new address or model forgets the PDF check.
    fn save_fields(&mut self) -> Result<Settings, String> {
        let (url, model) = (self.url.text.trim(), self.model.text.trim());
        if !valid_base_url(url) {
            return Err("The API address must start with https://".into());
        }
        if model.is_empty() {
            return Err("Enter a model name.".into());
        }
        let stored =
            Settings::load(&self.store).map_err(|e| format!("Could not read settings: {e}"))?;
        let moved = stored.provider_base_url != url || stored.provider_model != model;
        let next = Settings {
            provider_base_url: url.to_owned(),
            provider_model: model.to_owned(),
            pdf_capable: if moved { None } else { stored.pdf_capable },
            ..stored
        };
        next.save(&self.store)
            .map_err(|e| format!("Could not save settings: {e}"))?;
        Ok(next)
    }

    fn save_clicked(&mut self, cx: &mut Context<Self>) {
        match self.save_fields() {
            Ok(_) => self.say(true, "Saved."),
            Err(e) => self.say(false, e),
        }
        cx.notify();
    }

    fn test_clicked(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let settings = match self.save_fields() {
            Ok(s) => s,
            Err(e) => {
                self.say(false, e);
                return cx.notify();
            }
        };
        self.busy = true;
        self.say(true, "Testing\u{2026}");
        let tested = (
            settings.provider_base_url.clone(),
            settings.provider_model.clone(),
        );
        jobs::run(
            cx,
            move || run_test(&settings),
            move |this, report, cx| this.tested(report, tested, cx),
        );
        cx.notify();
    }

    /// `tested` is the address and model the run used; the PDF result only applies if they are still current.
    fn tested(&mut self, report: TestReport, tested: (String, String), cx: &mut Context<Self>) {
        self.busy = false;
        if report.connected {
            let saved = Settings::load(&self.store).and_then(|s| {
                if (&s.provider_base_url, &s.provider_model) != (&tested.0, &tested.1) {
                    return Ok(());
                }
                Settings {
                    pdf_capable: report.pdf_capable,
                    ..s
                }
                .save(&self.store)
            });
            if let Err(e) = saved {
                eprintln!("connection: cannot save PDF result: {e}");
            }
        }
        self.say(report.connected, report.message);
        cx.notify();
    }

    /// Runs a Keychain job (the key is only ever inside `work`), then re-checks the key state.
    fn key_job(
        &mut self,
        good: &'static str,
        clear_clipboard: bool,
        work: impl FnOnce() -> Result<Option<&'static str>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        jobs::run(
            cx,
            move || work().map(|note| (note, key_source())),
            move |this, done, cx| {
                this.busy = false;
                match done {
                    Ok((note, source)) => {
                        this.say(note.is_none(), note.unwrap_or(good));
                        if note.is_none() && clear_clipboard {
                            // The pasted key must not linger on the clipboard.
                            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                        }
                        this.key_checked(source, cx);
                    }
                    Err(e) => this.say(false, e),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// The clipboard text goes straight into the Keychain; no copy stays in this view.
    fn paste_key(&mut self, cx: &mut Context<Self>) {
        let Some(secret) = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .and_then(Secret::new)
        else {
            self.say(false, "The clipboard has no key in it.");
            return cx.notify();
        };
        self.key_job(
            "Key saved. Clipboard cleared.",
            true,
            move || {
                keychain::save(&secret)
                    .map(|()| None)
                    .map_err(|e| e.to_string())
            },
            cx,
        );
    }

    /// The click is the user's consent to read the Command Code login file.
    fn use_command_code_key(&mut self, cx: &mut Context<Self>) {
        self.key_job(
            "Key saved from Command Code.",
            false,
            || match read_auth_json(&auth_json_path()) {
                Ok(Some(secret)) => keychain::save(&secret)
                    .map(|()| None)
                    .map_err(|e| e.to_string()),
                Ok(None) => Ok(Some("There is no key in the Command Code login file.")),
                Err(e) => Err(e.to_string()),
            },
            cx,
        );
    }

    fn remove_key(&mut self, cx: &mut Context<Self>) {
        self.key_job(
            "Key removed.",
            false,
            || keychain::delete().map(|()| None).map_err(|e| e.to_string()),
            cx,
        );
    }

    fn type_into(
        &mut self,
        field: Field,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let edit = match field {
            Field::Url => &self.url,
            Field::Model => &self.model,
        };
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => edit.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => return self.save_clicked(cx),
            KeyOutcome::Cancel => return window.blur(),
            KeyOutcome::Ignore => return,
        };
        match field {
            Field::Url => self.url = next,
            Field::Model => self.model = next,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn key_pressed(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let blank = TextEdit::new(false, 0);
        match apply_key(&blank, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Paste => self.paste_key(cx),
            KeyOutcome::Cancel => window.blur(),
            _ => return,
        }
        cx.stop_propagation();
    }
}

mod view;

/// The key box text and whether it is good news.
fn key_label(key: Option<KeySource>) -> (&'static str, bool) {
    match key {
        Some(KeySource::Keychain) => ("Key saved", true),
        Some(KeySource::Env) => ("Key from COMMAND_CODE_API_KEY", true),
        Some(KeySource::None) => ("No key", false),
        None => ("Checking\u{2026}", false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_label_names_the_source() {
        assert_eq!(key_label(Some(KeySource::Keychain)), ("Key saved", true));
        assert_eq!(
            key_label(Some(KeySource::Env)).0,
            "Key from COMMAND_CODE_API_KEY"
        );
        assert_eq!(key_label(Some(KeySource::None)), ("No key", false));
        assert!(!key_label(None).1);
    }
}
