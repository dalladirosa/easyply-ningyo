//! Which panel is open over the Profile page, and the pure transitions between panels.

use super::profile_model::ReviewList;
use career_core::profile::{Fact, FactId, FactKind, Source};
use career_core::reimport::ImportReview;

use crate::text_field::TextEdit;

const FACT_MAX_CHARS: usize = 500;
pub(super) const ROLE_LABELS: [&str; 3] = ["Title", "Organisation", "Dates"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Cv,
    LinkedInPdf,
    LinkedInText,
}

impl Task {
    pub(super) fn source(self) -> Source {
        if self == Task::Cv {
            Source::Cv
        } else {
            Source::LinkedIn
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Field {
    Paste,
    Edit,
}

pub(super) type Reviewed = (Box<ImportReview>, Vec<ReviewList>);

pub(super) enum Panel {
    Idle,
    /// The task waiting on consent and the text naming where it goes.
    Consent(Task, String),
    Review(Box<ImportReview>, Vec<ReviewList>),
    /// One field for a plain fact; title, organisation and dates for a role.
    Edit {
        id: FactId,
        fields: Vec<TextEdit>,
        active: usize,
    },
}

impl Panel {
    pub(super) fn edit(fact: &Fact) -> Panel {
        let field = |t: &str| TextEdit::new(false, FACT_MAX_CHARS).paste(t);
        let fields = match &fact.kind {
            FactKind::Role { org, title, dates } => vec![field(title), field(org), field(dates)],
            _ => vec![field(&fact.text)],
        };
        Panel::Edit {
            id: fact.id,
            fields,
            active: 0,
        }
    }

    /// A finished import opens its review only when no other panel is up.
    pub(super) fn after_import(self, review: Option<Reviewed>) -> Panel {
        match (self, review) {
            (Panel::Idle, Some((r, lists))) => Panel::Review(r, lists),
            (other, _) => other,
        }
    }

    /// A failed save keeps the review open so nothing has to be fetched again.
    pub(super) fn after_apply(self, saved: bool) -> Panel {
        if saved {
            Panel::Idle
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review() -> ImportReview {
        ImportReview {
            source: Source::Cv,
            added: vec![],
            updated: vec![],
            conflicts: vec![],
            gone: vec![],
            kept_user: vec![],
            unchanged: 0,
        }
    }

    fn edit_panel() -> Panel {
        let f = Fact {
            id: 3,
            kind: FactKind::Skill,
            text: "SQL".into(),
            source: Source::Cv,
            user_owned: false,
            differs: false,
            answers: None,
        };
        Panel::edit(&f)
    }

    #[test]
    fn import_result_does_not_replace_open_edit() {
        let next = edit_panel().after_import(Some((Box::new(review()), vec![])));
        assert!(matches!(next, Panel::Edit { id: 3, .. }));
        let next = Panel::Idle.after_import(Some((Box::new(review()), vec![])));
        assert!(matches!(next, Panel::Review(..)));
    }

    #[test]
    fn apply_error_keeps_review_open() {
        let open = || Panel::Review(Box::new(review()), vec![]);
        assert!(matches!(open().after_apply(false), Panel::Review(..)));
        assert!(matches!(open().after_apply(true), Panel::Idle));
    }

    #[test]
    fn role_edit_has_three_fields() {
        let f = Fact {
            id: 1,
            kind: FactKind::Role {
                org: "Kopi".into(),
                title: "Analyst".into(),
                dates: "2022".into(),
            },
            text: "r".into(),
            source: Source::Cv,
            user_owned: false,
            differs: false,
            answers: None,
        };
        let Panel::Edit { fields, .. } = Panel::edit(&f) else {
            panic!("not an edit panel");
        };
        let texts: Vec<_> = fields.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["Analyst", "Kopi", "2022"]);
    }
}
