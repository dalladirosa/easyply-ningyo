//! The Profile page: facts you can correct, and document import with a review
//! before saving. All persistence is the career-server API (M2.9); the local
//! SQLite keeps settings only and its legacy profile rows upload once.

use super::jobs;
use super::profile_model::{
    candidate_lists, consent_text, content_type, delete_prompt, edited_meta, profile_sections,
    read_document, SectionVm,
};
use super::profile_state::{Field, Panel, Task};
use crate::api::Api;
use crate::dashboard::Signals;
use crate::session::{self, Session};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use career_agent::import::MAX_TEXT_CHARS;
use career_core::profile::{FactKind as LocalKind, Source as LocalSource};
use career_core::{Settings, Store};
use career_protocol::facts::{CandidateDto, FactDto, FactKind, NewFactDto, RoleMeta};
use gpui::{Context, FocusHandle, KeyDownEvent, PathPromptOptions, SharedString, Window};
use std::path::PathBuf;
use std::rc::Rc;

pub struct ProfilePage {
    pub(super) store: Rc<Store>,
    pub(super) signals: Rc<Signals>,
    pub(super) font: SharedString,
    pub(super) facts: Vec<FactDto>,
    pub(super) sections: Vec<SectionVm>,
    pub(super) panel: Panel,
    /// The fact whose Delete is waiting for a second click.
    pub(super) confirm: Option<i64>,
    /// What the review on screen came from; only a pasted import empties the paste box.
    import_task: Task,
    pub(super) paste_open: bool,
    pub(super) paste: TextEdit,
    pub(super) paste_focus: FocusHandle,
    pub(super) edit_focus: FocusHandle,
    /// A file panel is open; they can outlive the window and stack, so allow one.
    pub(super) picking: bool,
    /// Any server call is running (fetch, upload, extract, apply, save).
    pub(super) importing: bool,
    pub(super) status: Option<(bool, SharedString)>,
    /// Focus for the Consent and Review panels, so Enter and Esc reach them.
    pub(super) overlay_focus: FocusHandle,
    /// What the running import read; kept after a failure so Try again needs no second pick.
    pending: Option<(Chosen, Task)>,
    pub(super) retry: Option<(Chosen, Task)>,
    /// Resolved API session; `None` until a token exists (M2.8 fills it in).
    session: Option<Session>,
    /// One-shot legacy upload has been kicked (or already ran).
    migrated: bool,
}

/// `get_import` result the page acts on.
type Fetched = Result<(String, Vec<CandidateDto>), String>;

impl ProfilePage {
    pub fn new(
        store: Rc<Store>,
        signals: Rc<Signals>,
        font: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Settings::load(&store).unwrap_or_default();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let session = session::resolve(&settings, home.as_deref());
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
            session,
            migrated: false,
        };
        page.migrate_then_reload(cx);
        page
    }

    fn api(&self) -> Option<Api> {
        self.session.as_ref().map(Api::new)
    }

    pub(super) fn say(&mut self, good: bool, text: impl Into<SharedString>) {
        self.retry = None;
        self.status = Some((good, text.into()));
    }

    /// Signed in (session resolved). `Option` so the view's banner can show
    /// "not connected" without a separate probe.
    pub(super) fn connected(&self) -> Option<bool> {
        Some(self.session.is_some())
    }

    /// Upload the legacy profile once, then always read facts from the server.
    fn migrate_then_reload(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            // No session: nothing to migrate yet; onboarding will revisit.
            self.reload(cx);
            return;
        };
        if self.migrated {
            return self.reload(cx);
        }
        self.migrated = true;
        let db_path = self.signals.db_path.clone();
        self.importing = true;
        jobs::run(
            cx,
            move || -> Result<usize, String> {
                let store = Store::open(&db_path).map_err(|e| e.to_string())?;
                let legacy = store.has_legacy_profile().unwrap_or(false);
                if !legacy {
                    return Ok(0);
                }
                let mut posted = 0usize;
                let local = store.facts().map_err(|e| e.to_string())?;
                for f in &local {
                    let dto = local_to_dto(f);
                    api.create_fact(&dto).map_err(|e| {
                        format!("migration: could not upload a fact: {e}")
                    })?;
                    posted += 1;
                }
                for (key, value) in store.answers().unwrap_or_default() {
                    let dto = NewFactDto::new(FactKind::Told, value).answers(key);
                    api.create_fact(&dto)
                        .map_err(|e| format!("migration: could not upload an answer: {e}"))?;
                    posted += 1;
                }
                for key in store.tombstones().unwrap_or_default() {
                    api.tombstone(&key)
                        .map_err(|e| format!("migration: could not upload a tombstone: {e}"))?;
                }
                store.drop_legacy_profile().map_err(|e| e.to_string())?;
                Ok(posted)
            },
            |this, result, cx| {
                this.importing = false;
                match result {
                    Ok(0) => {}
                    Ok(n) => this.say(true, format!("Moved {n} facts to your account.")),
                    Err(e) => this.say(false, e),
                }
                this.reload(cx);
            },
        );
    }

    /// Fetch the profile from the server and rebuild the sections.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.sections = Vec::new();
            self.facts = Vec::new();
            return;
        };
        self.importing = true;
        jobs::run(
            cx,
            move || api.list_facts(),
            |this, result, cx| {
                this.importing = false;
                match result {
                    Ok(facts) => {
                        this.sections = profile_sections(&facts);
                        this.facts = facts;
                    }
                    Err(e) => this.say(false, format!("Could not read your profile: {e}")),
                }
                cx.notify();
            },
        );
    }

    pub(super) fn can_import(&self) -> bool {
        self.connected() == Some(true) && !self.picking && !self.importing
    }

    /// Edit and Delete wait while an import runs, so its result cannot land on top of them.
    pub(super) fn can_change(&self) -> bool {
        self.connected() == Some(true) && !self.importing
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
        let settings = Settings::load(&self.store).unwrap_or_default();
        if !settings.import_consent {
            let url = self
                .session
                .as_ref()
                .map(|s| s.api_url.clone())
                .unwrap_or_else(|| "your career server".into());
            self.panel = Panel::Consent(task, consent_text(&url));
            cx.notify();
            return;
        }
        self.go(task, cx);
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
            return self.extract(Chosen::Text(text), task, cx);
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
            let path = match asked.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| match path {
                Some(p) => {
                    this.picking = false;
                    this.extract(Chosen::File(p), task, cx)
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

    /// Upload the document, kick the import, poll until extracted. Never holds
    /// the path or contents in a message.
    fn extract(&mut self, chosen: Chosen, task: Task, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.say(false, "Not signed in yet.");
            return cx.notify();
        };
        self.importing = true;
        self.say(true, "Uploading\u{2026}");
        self.pending = Some((chosen.clone(), task));
        jobs::run(
            cx,
            move || -> Result<String, String> {
                let (filename, ctype, bytes) = match &chosen {
                    Chosen::File(p) => {
                        let bytes = read_document(p)?;
                        (
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("document")
                                .to_string(),
                            content_type(p),
                            bytes,
                        )
                    }
                    Chosen::Text(t) => (
                        "paste.txt".to_string(),
                        "text/plain",
                        t.clone().into_bytes(),
                    ),
                };
                let doc = api.upload_document(&filename, ctype, bytes)?;
                let batch = api.start_import(&[doc])?;
                // The extract worker is async; poll until the batch resolves.
                for _ in 0..40 {
                    let (b, _) = api.get_import(&batch.id)?;
                    match b.status.as_str() {
                        "extracted" | "reviewed" | "applied" => return Ok(batch.id),
                        "failed" => {
                            return Err(b.error.unwrap_or_else(|| "import failed".into()))
                        }
                        _ => std::thread::sleep(std::time::Duration::from_millis(500)),
                    }
                }
                Err("The import is taking too long; open it later.".to_string())
            },
            move |this, result, cx| this.extracted(result, cx),
        );
        cx.notify();
    }

    fn extracted(&mut self, batch: Result<String, String>, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.importing = false;
            return cx.notify();
        };
        let last = self.pending.take();
        match batch {
            Ok(id) => {
                // Fetch candidates for the review lists.
                let id2 = id.clone();
                jobs::run(
                    cx,
                    move || -> Fetched {
                        let (_, cands) = api.get_import(&id2)?;
                        Ok((id2, cands))
                    },
                    |this, fetched, cx| {
                        this.importing = false;
                        let mut shown = None;
                        match fetched {
                            Ok((id, cands)) => {
                                let lists = candidate_lists(&cands, &this.facts);
                                if cands.is_empty() {
                                    this.say(true, "Nothing new in this import.");
                                } else {
                                    this.status = None;
                                    shown = Some((id, lists));
                                }
                            }
                            Err(e) => {
                                this.say(false, format!("{e} Your profile was not changed."));
                                this.retry = last;
                            }
                        }
                        this.panel = std::mem::replace(&mut this.panel, Panel::Idle)
                            .after_import(shown);
                        cx.notify();
                    },
                );
            }
            Err(e) => {
                self.importing = false;
                self.say(false, format!("{e} Your profile was not changed."));
                self.retry = last;
                cx.notify();
            }
        }
    }

    /// Runs the failed import again on the same file or text.
    pub(super) fn try_again(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.panel, Panel::Idle) || !self.can_import() {
            return;
        }
        if let Some((chosen, task)) = self.retry.take() {
            self.extract(chosen, task, cx);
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

    /// Apply the batch: every pending candidate becomes a fact server-side.
    pub(super) fn save_review(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            return;
        };
        let Panel::Review(batch, _) = &self.panel else {
            return;
        };
        let batch = batch.clone();
        self.importing = true;
        jobs::run(
            cx,
            move || api.apply_import(&batch),
            |this, applied, cx| {
                this.importing = false;
                let ok = applied.is_ok();
                match applied {
                    Ok(n) => {
                        if this.import_task == Task::LinkedInText {
                            this.paste = TextEdit::new(true, MAX_TEXT_CHARS);
                            this.paste_open = false;
                        }
                        this.say(true, format!("{n} facts saved. Profile updated."));
                    }
                    Err(e) => {
                        this.say(false, format!("Could not save the import: {e}"))
                    }
                }
                this.panel = std::mem::replace(&mut this.panel, Panel::Idle).after_apply(ok);
                if ok {
                    this.reload(cx);
                }
                cx.notify();
            },
        );
    }

    pub(super) fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.panel = Panel::Idle;
        self.status = None;
        cx.notify();
    }

    pub(super) fn open_edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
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
        let Some(api) = self.api() else {
            return;
        };
        let Panel::Edit { id, fields, .. } = &self.panel else {
            return;
        };
        let id = *id;
        let t: Vec<String> = fields.iter().map(|e| e.text.trim().to_owned()).collect();
        let fact = self.facts.iter().find(|f| f.id == id).cloned();
        let is_role = matches!(fact.as_ref().map(|f| f.kind), Some(FactKind::Role));
        let meta = match (is_role, fact.as_ref(), t.as_slice()) {
            (true, Some(f), [title, org, dates]) => {
                if title.is_empty() || org.is_empty() {
                    self.say(false, "A role needs a title and an organisation.");
                    return cx.notify();
                }
                Some(edited_meta(f, title, org, dates))
            }
            (true, ..) => return,
            _ => None,
        };
        let text = match (is_role, t.as_slice()) {
            (false, [text]) => {
                if text.is_empty() {
                    self.say(false, "A fact cannot be empty. Delete it instead.");
                    return cx.notify();
                }
                Some(text.clone())
            }
            (false, _) => return,
            (true, _) => None,
        };
        self.importing = true;
        jobs::run(
            cx,
            move || api.update_fact(id, text.as_deref(), meta.as_ref()),
            |this, saved, cx| {
                this.importing = false;
                match saved {
                    Ok(_) => {
                        this.panel = Panel::Idle;
                        this.status = None;
                        this.reload(cx);
                    }
                    Err(e) => this.say(false, format!("Could not save: {e}")),
                }
                cx.notify();
            },
        );
    }

    pub(super) fn ask_delete(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.can_change() {
            self.confirm = Some(id);
            cx.notify();
        }
    }

    pub(super) fn delete_prompt(&self, id: i64) -> String {
        delete_prompt(&self.facts, id)
    }

    pub(super) fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        self.confirm = None;
        let Some(api) = self.api() else {
            return;
        };
        if !self.can_change() {
            return;
        }
        self.importing = true;
        jobs::run(
            cx,
            move || api.delete_fact(id),
            |this, result, cx| {
                this.importing = false;
                match result {
                    Ok(()) => this.reload(cx),
                    Err(e) => this.say(false, format!("Could not delete: {e}")),
                }
                cx.notify();
            },
        );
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

/// A local fact becomes a NewFactDto for upload (kind + role_meta + source string).
fn local_to_dto(f: &career_core::profile::Fact) -> NewFactDto {
    let (kind, meta) = match &f.kind {
        LocalKind::Role { org, title, dates } => (
            FactKind::Role,
            Some(RoleMeta {
                org: Some(org.clone()),
                title: Some(title.clone()),
                dates: Some(dates.clone()),
                role_ref: None,
            }),
        ),
        LocalKind::Bullet { role: _ } => (FactKind::Bullet, None),
        LocalKind::Contact => (FactKind::Contact, None),
        LocalKind::Summary => (FactKind::Summary, None),
        LocalKind::Skill => (FactKind::Skill, None),
        LocalKind::Education => (FactKind::Education, None),
        LocalKind::Told => (FactKind::Told, None),
        LocalKind::NotTrue => (FactKind::NotTrue, None),
    };
    let mut dto = NewFactDto::new(kind, f.text.clone()).with_meta(meta);
    if let Some(a) = &f.answers {
        dto = dto.answers(a.clone());
    }
    dto.source = Some(
        match f.source {
            LocalSource::Cv => "migration:cv",
            LocalSource::LinkedIn => "migration:linkedin",
            LocalSource::User => "migration:user",
        }
        .into(),
    );
    dto
}

/// What the user picked to import.
#[derive(Clone)]
pub(super) enum Chosen {
    File(PathBuf),
    Text(String),
}
