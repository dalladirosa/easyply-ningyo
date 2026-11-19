//! Which panel is open over the Profile page, and the pure transitions between panels.

use super::profile_model::ReviewList;
use career_protocol::facts::{FactDto, FactKind};

use crate::text_field::TextEdit;

const FACT_MAX_CHARS: usize = 500;
pub(super) const ROLE_LABELS: [&str; 3] = ["Title", "Organisation", "Dates"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Cv,
    LinkedInPdf,
    LinkedInText,
}

#[derive(Clone, Copy)]
pub(super) enum Field {
    Paste,
    Edit,
}

/// A fetched batch and its review lists; `apply` accepts everything pending.
pub(super) type Reviewed = (String, Vec<ReviewList>);

pub(super) enum Panel {
    Idle,
    /// The task waiting on consent and the text naming where it goes.
    Consent(Task, String),
    /// An extracted batch under review: its server id and the grouped lines.
    Review(String, Vec<ReviewList>),
    /// One field for a plain fact; title, organisation and dates for a role.
    Edit {
        id: i64,
        fields: Vec<TextEdit>,
        active: usize,
    },
}

impl Panel {
    pub(super) fn edit(fact: &FactDto) -> Panel {
        let field = |t: &str| TextEdit::new(false, FACT_MAX_CHARS).paste(t);
        let fields = match &fact.kind {
            FactKind::Role => {
                let m = fact.role_meta.clone().unwrap_or_default();
                vec![
                    field(m.title.as_deref().unwrap_or("")),
                    field(m.org.as_deref().unwrap_or("")),
                    field(m.dates.as_deref().unwrap_or("")),
                ]
            }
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
            (Panel::Idle, Some((batch, lists))) => Panel::Review(batch, lists),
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
    use career_protocol::facts::ProfileSection;

    fn dto(kind: FactKind, section: ProfileSection, text: &str) -> FactDto {
        FactDto {
            id: 7,
            section,
            kind,
            text: text.into(),
            role_meta: None,
            source: "cv".into(),
            user_owned: false,
            differs: false,
            answers: None,
        }
    }

    #[test]
    fn a_busy_panel_keeps_the_import_result() {
        let p = Panel::edit(&dto(FactKind::Skill, ProfileSection::Skills, "x"));
        assert!(matches!(
            p.after_import(Some(("b".into(), vec![]))),
            Panel::Edit { .. }
        ));
    }

    #[test]
    fn import_result_does_not_replace_open_edit() {
        let p = Panel::edit(&dto(FactKind::Skill, ProfileSection::Skills, "x"));
        let p = p.after_import(Some(("b".into(), vec![])));
        assert!(matches!(p, Panel::Edit { .. }));
    }

    #[test]
    fn apply_error_keeps_review_open() {
        let p = Panel::Review("b".into(), vec![]);
        assert!(matches!(p.after_apply(false), Panel::Review(..)));
        let p = Panel::Review("b".into(), vec![]);
        assert!(matches!(p.after_apply(true), Panel::Idle));
    }

    #[test]
    fn role_edit_has_three_fields() {
        let mut r = dto(FactKind::Role, ProfileSection::Experience, "Analyst");
        r.role_meta = Some(career_protocol::facts::RoleMeta {
            org: Some("Acme".into()),
            title: Some("Analyst".into()),
            dates: Some("2020".into()),
            role_ref: None,
        });
        let Panel::Edit { fields, .. } = Panel::edit(&r) else {
            panic!("expected edit");
        };
        assert_eq!(fields.len(), 3);
    }
}
