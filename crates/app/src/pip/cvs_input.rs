//! Typing into the CVs page's fields.

use super::cvs_page::{CvsPage, Field};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{Context, KeyDownEvent, Window};
use ningyo_core::tailoring_store::Tailoring;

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

    /// Company and role are saved as they are typed.
    pub(super) fn save_names(&mut self) {
        let Some(t) = &self.current else { return };
        let next = Tailoring {
            company: self.company.text.trim().to_string(),
            role: self.role.text.trim().to_string(),
            ..t.clone()
        };
        match self.store.update_tailoring(&next) {
            Ok(()) => {
                self.current = Some(next);
                self.reload();
            }
            Err(e) => self.say(false, format!("Could not save: {e}")),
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
                    Field::Company | Field::Role => window.blur(),
                }
                return cx.stop_propagation();
            }
            KeyOutcome::Cancel => {
                match field {
                    Field::Gap => self.gap = None,
                    _ => window.blur(),
                }
                cx.stop_propagation();
                return cx.notify();
            }
            KeyOutcome::Ignore => return,
        };
        self.set_edit(field, next);
        if matches!(field, Field::Company | Field::Role) {
            self.save_names();
        }
        cx.stop_propagation();
        cx.notify();
    }
}
