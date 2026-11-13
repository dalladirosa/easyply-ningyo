//! Where a bullet sits: in Experience, a bullet line belongs right under a line of its own role.

use super::{CvLine, CvSection, RemovedLine, RemovedReason, TailoredCv};
use crate::profile::{normalise, Fact, FactId, FactKind};

const EXPERIENCE: &str = "experience";

fn is_experience(s: &CvSection) -> bool {
    normalise(&s.heading) == EXPERIENCE
}

/// The roles a line cites.
fn roles(line: &CvLine, facts: &[Fact]) -> Vec<FactId> {
    facts
        .iter()
        .filter(|f| matches!(f.kind, FactKind::Role { .. }) && line.fact_ids.contains(&f.id))
        .map(|f| f.id)
        .collect()
}

/// The parent roles of the bullets a line cites.
fn parents(line: &CvLine, facts: &[Fact]) -> Vec<FactId> {
    facts
        .iter()
        .filter(|f| line.fact_ids.contains(&f.id))
        .filter_map(|f| match f.kind {
            FactKind::Bullet { role } => Some(role),
            _ => None,
        })
        .collect()
}

/// Did the model write any role line in Experience? If not, there is nothing to misplace against.
pub(super) fn has_role_lines(cv: &TailoredCv, facts: &[Fact]) -> bool {
    cv.sections
        .iter()
        .filter(|s| is_experience(s))
        .flat_map(|s| &s.lines)
        .any(|l| !roles(l, facts).is_empty())
}

fn place(lines: &[CvLine], facts: &[Fact], removed: &mut Vec<RemovedLine>) -> Vec<CvLine> {
    let mut current: Vec<FactId> = Vec::new();
    let mut kept = Vec::new();
    for line in lines {
        let own = roles(line, facts);
        if !own.is_empty() {
            current = own;
        }
        if parents(line, facts).iter().all(|p| current.contains(p)) {
            kept.push(line.clone());
        } else {
            removed.push(RemovedLine {
                text: line.text.clone(),
                reason: RemovedReason::Misplaced,
            });
        }
    }
    kept
}

/// Removes Experience bullet lines not under a line of their own role, when the model's
/// `original` CV had role lines there. Run it on what the other checks kept.
pub fn check_placement(
    original: &TailoredCv,
    kept: &TailoredCv,
    facts: &[Fact],
) -> (TailoredCv, Vec<RemovedLine>) {
    if !has_role_lines(original, facts) {
        return (kept.clone(), Vec::new());
    }
    let mut removed = Vec::new();
    let sections = kept
        .sections
        .iter()
        .map(|s| match is_experience(s) {
            true => CvSection {
                heading: s.heading.clone(),
                lines: place(&s.lines, facts, &mut removed),
            },
            false => s.clone(),
        })
        .filter(|s| !s.lines.is_empty())
        .collect();
    let cv = TailoredCv {
        summary: kept.summary.clone(),
        sections,
    };
    (cv, removed)
}
