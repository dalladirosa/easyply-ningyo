//! The Profile page: facts you can correct, and CV / LinkedIn import with a review before saving.

use super::connection::make_provider;
use super::jobs;
use super::profile_model::{
    consent_text, delete_prompt, import_needs_consent_first, profile_sections, read_pdf,
    review_lists, SectionVm,
};
use super::profile_state::{Field, Panel, Task};
use crate::dashboard::{key_source, KeySource, Signals};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{Context, FocusHandle, KeyDownEvent, PathPromptOptions, SharedString, Window};
use career_agent::import::{extract_facts, ImportInput, MAX_TEXT_CHARS};
use career_core::profile::{Fact, FactId, FactKind, NewFact, Source};
use career_core::reimport::{apply_import, review_import};
use career_core::{Settings, Store};
use std::path::PathBuf;
use std::rc::Rc;

pub struct ProfilePage {
    pub(super) store: Rc<Store>,
    pub(super) signals: Rc<Signals>,
    pub(super) font: SharedString,
    pub(super) facts: Vec<Fact>,
    pub(super) sections: Vec<SectionVm>,
    pub(super) panel: Panel,
    /// The fact whose Delete is waiting for a second click.
    pub(super) confirm: Option<FactId>,
    /// What the review on screen came from; only a pasted import empties the paste box.
    import_task: Task,
    pub(super) paste_open: bool,
    pub(super) paste: TextEdit,
    pub(super) paste_focus: FocusHandle,
    pub(super) edit_focus: FocusHandle,
    /// A file panel is open; they can outlive the window and stack, so allow one.
    pub(super) picking: bool,
    pub(super) importing: bool,
    pub(super) status: Option<(bool, SharedString)>,
    /// Focus for the Consent and Review panels, so Enter and Esc reach them.
    pub(super) overlay_focus: FocusHandle,
    /// What the running import read; kept after a failure so Try again needs no second pick.
    pending: Option<(Chosen, Source)>,
    pub(super) retry: Option<(Chosen, Source)>,
}

type Extracted = Result<Vec<NewFact>, String>;

impl ProfilePage {
    pub fn new(
        store: Rc<Store>,
        signals: Rc<Signals>,
        font: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        jobs::run(cx, key_source, |this, source, cx| {
            this.signals.key_known.set(Some(source != KeySource::None));
            cx.notify();
        });
        let mut page = ProfilePage {
            store,
            signals,
            font,
            facts: Vec::new(),
            sections: Vec::new(),
            panel: Panel::Idle,
            confirm: None,
            import_task: Task::Cv,
            paste_open: false,
            paste: TextEdit::new(true, MAX_TEXT_CHARS),
            paste_focus: cx.focus_handle(),
            edit_focus: cx.focus_handle(),
            picking: false,
            importing: false,
            status: None,
            overlay_focus: cx.focus_handle(),
            pending: None,
            retry: None,
        };
        page.reload();
        page
    }

    pub(super) fn say(&mut self, good: bool, text: impl Into<SharedString>) {
        self.retry = None;
        self.status = Some((good, text.into()));
    }

    pub(super) fn reload(&mut self) {
        let loaded = self.store.facts().and_then(|f| {
            let a = self.store.answers()?;
            Ok((f, a))
        });
        match loaded {
            Ok((facts, answers)) => {
                self.sections = profile_sections(&facts, &answers);
                self.facts = facts;
            }
            Err(e) => self.say(false, format!("Could not read your profile: {e}")),
        }
    }

    pub(super) fn can_import(&self) -> bool {
        self.connected() == Some(true) && !self.picking && !self.importing
    }

    /// Edit and Delete wait while an import runs, so its result cannot land on top of them.
    pub(super) fn can_change(&self) -> bool {
        !self.importing
    }

    pub(super) fn paste_ready(&self) -> bool {
        !self.paste.text.trim().is_empty()
    }

    pub(super) fn start(&mut self, task: Task, cx: &mut Context<Self>) {
        if !matches!(self.panel, Panel::Idle)
            || !self.can_import()
            || (task == Task::LinkedInText && !self.paste_ready())
        {
            return;
        }
        match Settings::load(&self.store) {
            Ok(s) if import_needs_consent_first(&s) => {
                self.panel = Panel::Consent(task, consent_text(task.source(), &s))
            }
            Ok(_) => return self.go(task, cx),
            Err(e) => self.say(false, format!("Could not read settings: {e}")),
        }
        cx.notify();
    }

    pub(super) fn accept_consent(&mut self, task: Task, cx: &mut Context<Self>) {
        let saved = Settings::load(&self.store).and_then(|s| {
            Settings {
                import_consent: true,
                ..s
            }
            .save(&self.store)
        });
        self.panel = Panel::Idle;
        match saved {
            Ok(()) => self.go(task, cx),
            Err(e) => {
                self.say(false, format!("Could not save settings: {e}"));
                cx.notify();
            }
        }
    }

    fn go(&mut self, task: Task, cx: &mut Context<Self>) {
        if task == Task::LinkedInText {
            let text = self.paste.text.clone();
            self.import_task = task;
            return self.extract(Chosen::Text(text), task.source(), cx);
        }
        self.picking = true;
        self.status = None;
        self.import_task = task;
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            // A cancelled, failed or dropped panel all mean "no file".
            let path = match asked.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            // Err: the window closed while the panel was open.
            let _ = this.update(cx, |this, cx| match path {
                Some(p) => {
                    this.picking = false;
                    this.extract(Chosen::File(p), task.source(), cx)
                }
                None => {
                    this.picking = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads, calls the model and extracts on the background executor. Messages never hold the
    /// path or the contents.
    fn extract(&mut self, chosen: Chosen, source: Source, cx: &mut Context<Self>) {
        let settings = match Settings::load(&self.store) {
            Ok(s) => s,
            Err(e) => {
                self.say(false, format!("Could not read settings: {e}"));
                return cx.notify();
            }
        };
        self.importing = true;
        self.say(true, "Reading\u{2026}");
        self.pending = Some((chosen.clone(), source));
        jobs::run(
            cx,
            move || -> Extracted {
                let input = match chosen {
                    Chosen::File(p) => ImportInput::Pdf(read_pdf(&p)?),
                    Chosen::Text(t) => ImportInput::Text(t),
                };
                let provider = make_provider(&settings).map_err(|e| e.to_string())?;
                let pdf = settings.pdf_capable.unwrap_or(false);
                extract_facts(&provider, &input, source, pdf)
                    .map_err(|e| e.user_message().to_string())
            },
            move |this, result, cx| this.extracted(result, source, cx),
        );
        cx.notify();
    }

    fn extracted(&mut self, result: Extracted, source: Source, cx: &mut Context<Self>) {
        self.importing = false;
        let last = self.pending.take();
        let reviewed = result.and_then(|incoming| {
            let tombs = self.store.tombstones().map_err(|e| e.to_string())?;
            Ok(review_import(&self.facts, &tombs, &incoming, source))
        });
        let mut shown = None;
        match reviewed {
            Ok(r) => {
                let lists = review_lists(&r, &self.facts);
                if lists.is_empty() {
                    self.say(true, "Nothing new in this import.");
                } else {
                    self.status = None;
                    shown = Some((Box::new(r), lists));
                }
            }
            Err(e) => {
                self.say(false, format!("{e} Your profile was not changed."));
                self.retry = last;
            }
        }
        self.panel = std::mem::replace(&mut self.panel, Panel::Idle).after_import(shown);
        cx.notify();
    }

    /// Runs the failed import again on the same file or text.
    pub(super) fn try_again(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.panel, Panel::Idle) || !self.can_import() {
            return;
        }
        if let Some((chosen, source)) = self.retry.take() {
            self.extract(chosen, source, cx);
        }
    }

    /// Enter accepts consent, Cmd+Enter saves a review, Esc closes either.
    pub(super) fn overlay_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (enter, esc) = (k.key == "enter", k.key == "escape");
        match &self.panel {
            Panel::Consent(task, _) if enter => {
                let task = *task;
                self.accept_consent(task, cx)
            }
            Panel::Review(..) if enter && k.modifiers.platform => self.save_review(cx),
            Panel::Consent(..) | Panel::Review(..) if esc => self.close_panel(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn save_review(&mut self, cx: &mut Context<Self>) {
        let Panel::Review(review, _) = &self.panel else {
            return;
        };
        let saved = apply_import(&self.store, review);
        match &saved {
            Ok(()) => {
                if self.import_task == Task::LinkedInText {
                    self.paste = TextEdit::new(true, MAX_TEXT_CHARS);
                    self.paste_open = false;
                }
                self.reload();
                self.say(true, "Profile updated.");
            }
            Err(e) => self.say(false, format!("Could not save the import: {e}")),
        }
        self.panel = std::mem::replace(&mut self.panel, Panel::Idle).after_apply(saved.is_ok());
        cx.notify();
    }

    pub(super) fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.panel = Panel::Idle;
        self.status = None;
        cx.notify();
    }

    pub(super) fn open_edit(&mut self, id: FactId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change() {
            return;
        }
        let Some(fact) = self.facts.iter().find(|f| f.id == id) else {
            return;
        };
        self.panel = Panel::edit(fact);
        self.confirm = None;
        self.status = None;
        window.focus(&self.edit_focus);
        cx.notify();
    }

    pub(super) fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Panel::Edit { id, fields, .. } = &self.panel else {
            return;
        };
        let t: Vec<String> = fields.iter().map(|e| e.text.trim().to_owned()).collect();
        let is_role = matches!(
            self.facts.iter().find(|f| f.id == *id).map(|f| &f.kind),
            Some(FactKind::Role { .. })
        );
        let saved = match (is_role, t.as_slice()) {
            (true, [title, org, _]) if title.is_empty() || org.is_empty() => {
                Err("A role needs a title and an organisation.".to_string())
            }
            (true, [title, org, dates]) => self
                .store
                .update_role(*id, org, title, dates)
                .map_err(|e| format!("Could not save: {e}")),
            (false, [text]) if text.is_empty() => {
                Err("A fact cannot be empty. Delete it instead.".to_string())
            }
            (false, [text]) => self
                .store
                .update_fact_text(*id, text)
                .map_err(|e| format!("Could not save: {e}")),
            _ => return,
        };
        match saved {
            Ok(_) => {
                self.panel = Panel::Idle;
                self.status = None;
                self.reload();
            }
            Err(e) => self.say(false, e),
        }
        cx.notify();
    }

    pub(super) fn ask_delete(&mut self, id: FactId, cx: &mut Context<Self>) {
        if self.can_change() {
            self.confirm = Some(id);
            cx.notify();
        }
    }

    pub(super) fn delete_prompt(&self, id: FactId) -> String {
        delete_prompt(&self.facts, id)
    }

    pub(super) fn delete(&mut self, id: FactId, cx: &mut Context<Self>) {
        self.confirm = None;
        if self.can_change() {
            match self.store.delete_fact(id) {
                Ok(()) => self.reload(),
                Err(e) => self.say(false, format!("Could not delete: {e}")),
            }
        }
        cx.notify();
    }

    pub(super) fn type_into(
        &mut self,
        field: Field,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let edit = match (field, &self.panel) {
            (Field::Edit, Panel::Edit { fields, active, .. }) => match fields.get(*active) {
                Some(edit) => edit,
                None => return,
            },
            // No typing behind an overlay: Enter there must not start an import.
            (Field::Paste, Panel::Idle) => &self.paste,
            _ => return,
        };
        if matches!(field, Field::Edit) && k.key == "tab" {
            if let Panel::Edit { fields, active, .. } = &mut self.panel {
                *active = (*active + 1) % fields.len();
            }
            cx.stop_propagation();
            return cx.notify();
        }
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => edit.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => {
                match field {
                    Field::Edit => self.save_edit(cx),
                    Field::Paste => self.start(Task::LinkedInText, cx),
                }
                return cx.stop_propagation();
            }
            KeyOutcome::Cancel => {
                match field {
                    Field::Edit => self.close_panel(cx),
                    Field::Paste => window.blur(),
                }
                return cx.stop_propagation();
            }
            KeyOutcome::Ignore => return,
        };
        match (field, &mut self.panel) {
            (Field::Edit, Panel::Edit { fields, active, .. }) => {
                if let Some(slot) = fields.get_mut(*active) {
                    *slot = next;
                }
            }
            (Field::Edit, _) => return,
            (Field::Paste, _) => self.paste = next,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

/// What the user picked to import.
#[derive(Clone)]
pub(super) enum Chosen {
    File(PathBuf),
    Text(String),
}
