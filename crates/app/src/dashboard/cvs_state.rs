//! The pure parts of the CVs page: busy state, requirement marks, file names, removed-line words.

use career_core::profile::Fact;
use career_core::tailored::{RemovedLine, RemovedReason, Requirement};

/// What the page is doing with the model right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CvsState {
    Idle,
    Running,
    /// `rerun` is the record whose re-run failed, so it can offer "Tailor again".
    Failed {
        error: String,
        rerun: Option<i64>,
    },
    /// The tailoring with this id was saved.
    Done(i64),
}

impl CvsState {
    pub(super) fn is_running(&self) -> bool {
        *self == CvsState::Running
    }

    pub(super) fn start(self) -> CvsState {
        CvsState::Running
    }

    /// Only a running job finishes; a stray result changes nothing. `rerun` names the record a
    /// re-run was for.
    pub(super) fn finish(self, result: Result<i64, String>, rerun: Option<i64>) -> CvsState {
        match (self, result) {
            (CvsState::Running, Ok(id)) => CvsState::Done(id),
            (CvsState::Running, Err(error)) => CvsState::Failed { error, rerun },
            (other, _) => other,
        }
    }

    /// The record that should offer "Tailor again": its last re-run failed.
    pub(super) fn retry(&self) -> Option<i64> {
        match self {
            CvsState::Failed { rerun, .. } => *rerun,
            _ => None,
        }
    }
}

/// Each requirement with `true` when the profile covers it, `false` for a gap.
pub(super) fn requirement_marks(reqs: &[Requirement], facts: &[Fact]) -> Vec<(String, bool)> {
    reqs.iter()
        .map(|r| (r.text.clone(), !r.is_gap(facts)))
        .collect()
}

/// `CV - <role> - <company>.pdf` with every character outside letters, digits, space and `-`
/// replaced by `-`.
pub(super) fn export_file_name(role: &str, company: &str) -> String {
    let safe = |s: &str| -> String {
        s.trim()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    let parts = [safe(role), safe(company)]
        .into_iter()
        .filter(|p| !p.is_empty());
    format!(
        "{}.pdf",
        std::iter::once("CV".to_string())
            .chain(parts)
            .collect::<Vec<_>>()
            .join(" - ")
    )
}

/// One line per removed CV line: its text and why Career Island left it out.
pub(super) fn removed_summary(removed: &[RemovedLine]) -> Vec<String> {
    removed
        .iter()
        .map(|r| format!("{}: {}", r.text, reason_words(&r.reason)))
        .collect()
}

fn reason_words(reason: &RemovedReason) -> String {
    match reason {
        RemovedReason::NoFacts => "it names no profile fact".into(),
        RemovedReason::UnknownFact(_) => "it names a fact that is not in your profile".into(),
        RemovedReason::NotTrueFact(_) => "you said this is not true".into(),
        RemovedReason::Number(n) => format!("number {n} not in your profile"),
        RemovedReason::Name(n) => format!("{n} is not in your profile"),
        RemovedReason::Verifier => "the checker could not back it up".into(),
        RemovedReason::Misplaced => "listed under the wrong job".into(),
        RemovedReason::Outdated => "no longer in your profile".into(),
    }
}

/// What committing the company and role fields should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameSave {
    Unchanged,
    /// A blank name is never saved; the old one stays.
    Blank,
    Save,
}

/// Names are saved only when a commit (Enter, leaving the field, picking another record) finds
/// them changed and not blank after trimming.
pub(super) fn name_save(saved: (&str, &str), typed: (&str, &str)) -> NameSave {
    let (company, role) = (typed.0.trim(), typed.1.trim());
    if company.is_empty() || role.is_empty() {
        NameSave::Blank
    } else if (company, role) == saved {
        NameSave::Unchanged
    } else {
        NameSave::Save
    }
}

/// `YYYY-MM-DD` (UTC) of a Unix time in seconds.
pub(super) fn day_label(secs: i64) -> String {
    // Days since 1970-01-01 to a civil date (Hinnant's algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_core::profile::{FactKind, Source};

    fn fact(id: i64) -> Fact {
        Fact {
            id,
            kind: FactKind::Skill,
            text: "SQL".into(),
            source: Source::Cv,
            user_owned: false,
            differs: false,
            answers: None,
        }
    }

    fn req(text: &str, ids: &[i64]) -> Requirement {
        Requirement {
            text: text.into(),
            covered_by: ids.to_vec(),
        }
    }

    #[test]
    fn marks_say_covered_or_gap() {
        let marks = requirement_marks(
            &[req("SQL", &[1]), req("Looker", &[]), req("Go", &[9])],
            &[fact(1)],
        );
        assert_eq!(
            marks,
            [
                ("SQL".into(), true),
                ("Looker".into(), false),
                ("Go".into(), false)
            ]
        );
    }

    #[test]
    fn file_name_follows_role_then_company() {
        assert_eq!(
            export_file_name("Data Analyst", "Kopi Studio"),
            "CV - Data Analyst - Kopi Studio.pdf"
        );
        assert_eq!(
            export_file_name("a/b:c", "x\\y.z"),
            "CV - a-b-c - x-y-z.pdf"
        );
        assert_eq!(export_file_name("  ", ""), "CV.pdf");
        assert_eq!(export_file_name("Analyst", ""), "CV - Analyst.pdf");
    }

    #[test]
    fn removed_lines_come_with_reasons_in_words() {
        let r = |text: &str, reason| RemovedLine {
            text: text.into(),
            reason,
        };
        let out = removed_summary(&[
            r("Lifted sales by 45%.", RemovedReason::Number("45%".into())),
            r("Used Kubernetes.", RemovedReason::Name("kubernetes".into())),
            r("Led a team.", RemovedReason::NoFacts),
            r("Drove a bus.", RemovedReason::NotTrueFact(4)),
            r("Did x.", RemovedReason::Verifier),
            r("Ran y.", RemovedReason::Misplaced),
            r("Used z.", RemovedReason::Outdated),
        ]);
        assert_eq!(
            out[0],
            "Lifted sales by 45%.: number 45% not in your profile"
        );
        assert!(out[1].ends_with("kubernetes is not in your profile"));
        assert!(out[2].ends_with("it names no profile fact"));
        assert!(out[3].ends_with("you said this is not true"));
        assert!(out[4].ends_with("the checker could not back it up"));
        assert!(out[5].ends_with("listed under the wrong job"));
        assert!(out[6].ends_with("no longer in your profile"));
    }

    #[test]
    fn busy_state_ends_on_error() {
        let running = CvsState::Idle.start();
        assert!(running.is_running());
        let failed = running.finish(Err("boom".into()), None);
        assert_eq!(
            failed,
            CvsState::Failed {
                error: "boom".into(),
                rerun: None
            }
        );
        assert!(!failed.is_running());
        assert_eq!(failed.retry(), None);
        assert_eq!(
            CvsState::Idle.start().finish(Ok(7), None),
            CvsState::Done(7)
        );
        // A late result with nothing running is ignored.
        assert_eq!(CvsState::Idle.finish(Ok(1), None), CvsState::Idle);
    }

    #[test]
    fn rerun_failure_offers_tailor_again() {
        let failed = CvsState::Idle.start().finish(Err("boom".into()), Some(5));
        assert_eq!(failed.retry(), Some(5));
        assert_eq!(failed.clone().start().retry(), None);
        assert_eq!(CvsState::Idle.start().finish(Ok(5), Some(5)).retry(), None);
    }

    #[test]
    fn names_save_only_on_commit_and_not_blank() {
        let saved = ("Kopi", "Analyst");
        assert_eq!(name_save(saved, ("Kopi", "Analyst")), NameSave::Unchanged);
        assert_eq!(
            name_save(saved, (" Kopi ", "Analyst ")),
            NameSave::Unchanged
        );
        assert_eq!(name_save(saved, ("Kopi Studio", "Analyst")), NameSave::Save);
        assert_eq!(name_save(saved, ("  ", "Analyst")), NameSave::Blank);
        assert_eq!(name_save(saved, ("Kopi", "")), NameSave::Blank);
    }

    #[test]
    fn day_label_is_a_utc_date() {
        assert_eq!(day_label(1_700_000_000), "2023-11-14");
        assert_eq!(day_label(0), "1970-01-01");
    }
}
