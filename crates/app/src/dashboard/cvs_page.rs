//! The CVs page: paste a job post, tailor a CV from the profile, answer gaps, export a PDF.

use super::connection::make_provider;
use super::cvs_fake;
use super::cvs_state::CvsState;
use super::jobs;
use crate::popover::snapshot::now_secs;
use crate::popover::{key_source, KeySource, Signals};
use crate::text_field::TextEdit;
use gpui::{Context, FocusHandle, SharedString, Subscription, Window};
use career_agent::tailor::{tailor, TailorResult, MAX_POST_CHARS};
use career_core::profile::Fact;
use career_core::tailoring_store::{answer_gap, GapAnswer, Tailoring};
use career_core::{Settings, Store};
use std::rc::Rc;

const NAME_MAX_CHARS: usize = 120;
const GAP_MAX_CHARS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Paste,
    Company,
    Role,
    Gap,
}

/// What a finished tailoring is saved as.
enum Target {
    New { post: String },
    Rerun(i64),
}

pub struct CvsPage {
    pub(super) store: Rc<Store>,
    pub(super) signals: Rc<Signals>,
    pub(super) font: SharedString,
    pub(super) facts: Vec<Fact>,
    pub(super) list: Vec<Tailoring>,
    pub(super) current: Option<Tailoring>,
    pub(super) state: CvsState,
    pub(super) paste: TextEdit,
    pub(super) company: TextEdit,
    pub(super) role: TextEdit,
    /// The requirement being answered "Yes" and the one-line detail.
    pub(super) gap: Option<(String, TextEdit)>,
    pub(super) focus: [FocusHandle; 4],
    /// Keeps the focus-out listeners that save the names alive.
    _blur: Vec<Subscription>,
    pub(super) confirm: Option<i64>,
    pub(super) removed_open: bool,
    /// A save panel is open; they can outlive the window and stack, so allow one.
    pub(super) exporting: bool,
    pub(super) status: Option<(bool, SharedString)>,
}

impl CvsPage {
    pub fn new(
        store: Rc<Store>,
        signals: Rc<Signals>,
        font: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        jobs::run(cx, key_source, |this, source, cx| {
            this.signals.key_known.set(Some(source != KeySource::None));
            cx.notify();
        });
        let mut page = CvsPage {
            store,
            signals,
            font,
            facts: Vec::new(),
            list: Vec::new(),
            current: None,
            state: CvsState::Idle,
            paste: TextEdit::new(true, MAX_POST_CHARS),
            company: TextEdit::new(false, NAME_MAX_CHARS),
            role: TextEdit::new(false, NAME_MAX_CHARS),
            gap: None,
            focus: std::array::from_fn(|_| cx.focus_handle()),
            _blur: Vec::new(),
            confirm: None,
            removed_open: false,
            exporting: false,
            status: None,
        };
        page._blur = [Field::Company, Field::Role]
            .into_iter()
            .map(|f| {
                let handle = page.focus_of(f).clone();
                cx.on_blur(&handle, window, |this, _, cx| {
                    this.commit_names();
                    cx.notify();
                })
            })
            .collect();
        page.reload();
        if let Some(first) = page.list.first().map(|t| t.id) {
            page.select(first);
        }
        page
    }

    pub(super) fn say(&mut self, good: bool, text: impl Into<SharedString>) {
        self.status = Some((good, text.into()));
    }

    pub(super) fn focus_of(&self, field: Field) -> &FocusHandle {
        &self.focus[field as usize]
    }

    pub(super) fn reload(&mut self) {
        let loaded = self
            .store
            .facts()
            .and_then(|f| Ok((f, self.store.tailorings()?)));
        match loaded {
            Ok((facts, list)) => {
                let open = self.current.as_ref().map(|t| t.id);
                self.current = list.iter().find(|t| Some(t.id) == open).cloned();
                self.facts = facts;
                self.list = list;
            }
            Err(e) => self.say(false, format!("Could not read your tailorings: {e}")),
        }
    }

    /// The page came into view: the profile, key or records may have changed elsewhere.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.reload();
        cx.notify();
    }

    /// `None` while the Keychain check runs; the Connection page updates it on save and remove.
    pub(super) fn connected(&self) -> Option<bool> {
        self.signals.key_known.get()
    }

    pub(super) fn select(&mut self, id: i64) {
        self.commit_names();
        let Some(t) = self.list.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        self.company = self.company.with_text(&t.company);
        self.role = self.role.with_text(&t.role);
        self.current = Some(t);
        self.gap = None;
        self.confirm = None;
        self.removed_open = false;
        self.status = None;
    }

    pub(super) fn busy(&self) -> bool {
        self.state.is_running()
    }

    pub(super) fn can_tailor(&self) -> bool {
        (self.connected() == Some(true) || cvs_fake::enabled())
            && !self.busy()
            && !self.paste.text.trim().is_empty()
    }

    pub(super) fn tailor_new(&mut self, cx: &mut Context<Self>) {
        if !self.can_tailor() {
            return;
        }
        let post = self.paste.text.clone();
        self.run_tailor(Target::New { post: post.clone() }, post, cx);
    }

    fn run_tailor(&mut self, target: Target, post: String, cx: &mut Context<Self>) {
        let settings = match Settings::load(&self.store) {
            Ok(s) => s,
            Err(e) => {
                self.say(false, format!("Could not read settings: {e}"));
                return cx.notify();
            }
        };
        // Read now: the profile may have changed on another page since this one loaded it.
        let facts = match self.store.facts() {
            Ok(f) => f,
            Err(e) => {
                self.say(false, format!("Could not read your profile: {e}"));
                return cx.notify();
            }
        };
        self.facts = facts.clone();
        self.state = std::mem::replace(&mut self.state, CvsState::Idle).start();
        self.status = None;
        jobs::run(
            cx,
            move || -> Result<TailorResult, String> {
                let done = |r: Result<TailorResult, _>| {
                    r.map_err(|e: career_agent::tailor::TailorError| e.user_message().to_string())
                };
                match cvs_fake::provider(&facts) {
                    Some(fake) => done(tailor(&fake, &post, &facts)),
                    None => {
                        let provider = make_provider(&settings).map_err(|e| e.to_string())?;
                        done(tailor(&provider, &post, &facts))
                    }
                }
            },
            move |this, result, cx| this.tailored(target, result, cx),
        );
        cx.notify();
    }

    fn tailored(
        &mut self,
        target: Target,
        result: Result<TailorResult, String>,
        cx: &mut Context<Self>,
    ) {
        let saved = result.and_then(|r| self.save_result(&target, r));
        let rerun = match target {
            Target::Rerun(id) => Some(id),
            Target::New { .. } => None,
        };
        self.state =
            std::mem::replace(&mut self.state, CvsState::Idle).finish(saved.clone(), rerun);
        match saved {
            Ok(id) => {
                if matches!(target, Target::New { .. }) {
                    self.paste = TextEdit::new(true, MAX_POST_CHARS);
                }
                self.reload();
                self.select(id);
            }
            // The answer is already a fact, so its gap is closed; "Tailor again" retries the run.
            Err(_) if rerun.is_some() => self.say(
                false,
                "Your answer is saved; tailoring again failed. Use Tailor again to retry.",
            ),
            Err(e) => self.say(false, e),
        }
        cx.notify();
    }

    /// Nothing is left half-saved: a record whose CV could not be written is removed again.
    fn save_result(&self, target: &Target, r: TailorResult) -> Result<i64, String> {
        let fail = |e: career_core::StoreError| format!("Could not save: {e}");
        match target {
            Target::New { post } => {
                let t = self
                    .store
                    .insert_tailoring(&r.company, &r.role, post, &r.requirements, now_secs())
                    .map_err(fail)?;
                let full = Tailoring {
                    cv: Some(r.cv),
                    removed: r.removed,
                    ..t.clone()
                };
                self.store.update_tailoring(&full).map_err(|e| {
                    // Best effort: the error below is what the user needs to see.
                    let _ = self.store.delete_tailoring(t.id);
                    fail(e)
                })?;
                Ok(t.id)
            }
            Target::Rerun(id) => {
                let t = self.store.tailoring(*id).map_err(fail)?;
                let full = Tailoring {
                    requirements: r.requirements,
                    cv: Some(r.cv),
                    removed: r.removed,
                    ..t
                };
                self.store.update_tailoring(&full).map_err(fail)?;
                Ok(*id)
            }
        }
    }

    pub(super) fn ask_yes(
        &mut self,
        requirement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        self.gap = Some((requirement, TextEdit::new(false, GAP_MAX_CHARS)));
        self.status = None;
        window.focus(self.focus_of(Field::Gap));
        cx.notify();
    }

    /// Saves the detail as a Told fact, then tailors this record again with it.
    pub(super) fn submit_yes(&mut self, cx: &mut Context<Self>) {
        let (Some((req, edit)), Some(t)) = (&self.gap, &self.current) else {
            return;
        };
        if self.busy() {
            return;
        }
        if edit.text.trim().is_empty() {
            self.say(false, "Write one line about it first, or choose No.");
            return cx.notify();
        }
        let (id, post) = (t.id, t.post.clone());
        match answer_gap(&self.store, id, req, &GapAnswer::Yes(edit.text.clone())) {
            Ok(_) => {
                self.reload();
                self.run_tailor(Target::Rerun(id), post, cx);
            }
            Err(e) => {
                self.say(false, format!("Could not save: {e}"));
                cx.notify();
            }
        }
    }

    /// Re-runs the tailoring of record `id` after a failed re-run, without asking again.
    pub(super) fn tailor_again(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if let Some(post) = self
            .list
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.post.clone())
        {
            self.run_tailor(Target::Rerun(id), post, cx);
        }
    }

    pub(super) fn answer(&mut self, requirement: &str, answer: GapAnswer, cx: &mut Context<Self>) {
        let Some(id) = self.current.as_ref().map(|t| t.id) else {
            return;
        };
        if self.busy() {
            return;
        }
        match answer_gap(&self.store, id, requirement, &answer) {
            Ok(_) => {
                self.reload();
                self.select(id);
            }
            Err(e) => self.say(false, format!("Could not save: {e}")),
        }
        cx.notify();
    }

    pub(super) fn ask_delete(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.busy() {
            self.confirm = Some(id);
            cx.notify();
        }
    }

    pub(super) fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        self.confirm = None;
        if !self.busy() {
            match self.store.delete_tailoring(id) {
                Ok(()) => {
                    if self.current.as_ref().map(|t| t.id) == Some(id) {
                        self.current = None;
                    }
                    self.reload();
                }
                Err(e) => self.say(false, format!("Could not delete: {e}")),
            }
        }
        cx.notify();
    }
}
