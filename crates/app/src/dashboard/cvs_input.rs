//! Typing into the CVs page's fields.

use super::cvs_page::{CvsPage, Field};
use super::cvs_state::{name_save, NameSave};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{Context, KeyDownEvent, Window};
use career_core::tailoring_store::Tailoring;

impl CvsPage {
    pub(super) fn edit_of(&self, field: Field) -> Option<&TextEdit> {
        match field {
            Field::Paste => Some(&self.paste),
            Field::Company => Some(&self.company),
            Field::Role => Some(&self.role),
            Field::Gap => self.gap.as_ref().map(|(_, e)| e),
        }
    }

    pub(super) fn set_edit(&mut self, field: Field, next: TextEdit) {
        match field {
            Field::Paste => self.paste = next,
            Field::Company => self.company = next,
            Field::Role => self.role = next,
            Field::Gap => {
                if let Some((_, e)) = &mut self.gap {
                    *e = next;
                }
            }
        }
    }

    /// Saves the typed company and role if they changed. Not saved per key: Enter, leaving the
    /// field and picking another record call this.
    pub(super) fn commit_names(&mut self) {
        let Some(t) = &self.current else { return };
        let typed = (self.company.text.clone(), self.role.text.clone());
        match name_save((&t.company, &t.role), (&typed.0, &typed.1)) {
            NameSave::Unchanged => {}
            NameSave::Blank => {
                self.reset_names();
                self.say(false, "Company and role cannot be empty");
            }
            NameSave::Save => {
                let (company, role) = (typed.0.trim().to_string(), typed.1.trim().to_string());
                let saved = self.store.tailoring(t.id).and_then(|stored| {
                    let next = Tailoring {
                        company: company.clone(),
                        role: role.clone(),
                        ..stored
                    };
                    self.store.update_tailoring(&next)
                });
                match saved {
                    Ok(()) => {
                        let id = t.id;
                        for row in self.list.iter_mut().filter(|r| r.id == id) {
                            row.company = company.clone();
                            row.role = role.clone();
                        }
                        if let Some(c) = &mut self.current {
                            c.company = company;
                            c.role = role;
                        }
                    }
                    Err(e) => self.say(false, format!("Could not save: {e}")),
                }
            }
        }
    }

    /// Puts the saved names back into the fields.
    pub(super) fn reset_names(&mut self) {
        if let Some(t) = &self.current {
            self.company = self.company.with_text(&t.company);
            self.role = self.role.with_text(&t.role);
        }
    }

    pub(super) fn type_into(
        &mut self,
        field: Field,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // No typing while a job runs or a save panel is open.
        if self.busy() || (field == Field::Paste && self.exporting) {
            return;
        }
        let Some(edit) = self.edit_of(field) else {
            return;
        };
        let k = &e.keystroke;
        let shortcut = k.modifiers.platform || k.modifiers.control;
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), shortcut) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => edit.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => {
                match field {
                    Field::Paste => self.tailor_new(cx),
                    Field::Gap => self.submit_yes(cx),
                    Field::Company | Field::Role => {
                        self.commit_names();
                        window.blur();
                    }
                }
                cx.stop_propagation();
                return cx.notify();
            }
            KeyOutcome::Cancel => {
                match field {
                    Field::Gap => self.gap = None,
                    Field::Company | Field::Role => {
                        self.reset_names();
                        window.blur();
                    }
                    Field::Paste => window.blur(),
                }
                cx.stop_propagation();
                return cx.notify();
            }
            KeyOutcome::Ignore => return,
        };
        self.set_edit(field, next);
        cx.stop_propagation();
        cx.notify();
    }
}
