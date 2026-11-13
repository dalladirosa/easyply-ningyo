//! A tailored CV and the deterministic "never invent" check: every kept line is backed by the
//! profile facts it cites.

use crate::profile::{normalise, Fact, FactId, FactKind};
use serde::{Deserialize, Serialize};
use words::{content_words, same_ask, token_form, tokens, LEAD_WORDS, NUMBER_WORDS};

mod placement;
mod words;

pub use placement::check_placement;

/// Shorter requirement words are too common to count as names.
const MIN_REQUIREMENT_WORD: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CvLine {
    pub text: String,
    pub fact_ids: Vec<FactId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CvSection {
    pub heading: String,
    pub lines: Vec<CvLine>,
}

/// Contact details are not here: the PDF header always takes them from the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailoredCv {
    pub summary: Vec<CvLine>,
    pub sections: Vec<CvSection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemovedReason {
    NoFacts,
    UnknownFact(FactId),
    NotTrueFact(FactId),
    /// The raw token, e.g. `45%`.
    Number(String),
    /// The normalised token, e.g. `kubernetes`.
    Name(String),
    Verifier,
    /// A bullet not under a line of its own role.
    Misplaced,
    /// A saved line its facts no longer back (see `tailoring_store::recheck`).
    Outdated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedLine {
    pub text: String,
    pub reason: RemovedReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineChange {
    Same,
    Reworded,
    Moved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    pub text: String,
    pub covered_by: Vec<FactId>,
}

impl Requirement {
    /// A gap when no cited id names a fact in the profile.
    pub fn is_gap(&self, facts: &[Fact]) -> bool {
        !self
            .covered_by
            .iter()
            .any(|id| facts.iter().any(|f| f.id == *id))
    }
}

/// Gaps not answered before: no `Told`/`NotTrue` fact asks the same thing (see `same_ask`), and
/// it was not skipped on this tailoring.
pub fn open_gaps(reqs: &[Requirement], facts: &[Fact], skipped: &[String]) -> Vec<Requirement> {
    reqs.iter()
        .filter(|r| r.is_gap(facts) && !answered(r, facts, skipped))
        .cloned()
        .collect()
}

fn answered(r: &Requirement, facts: &[Fact], skipped: &[String]) -> bool {
    let req = normalise(&r.text);
    skipped.iter().any(|s| normalise(s) == req)
        || facts.iter().any(|f| match f.kind {
            // Older answers have no `answers`; their text began with the requirement.
            FactKind::Told => same_ask(f.answers.as_deref().unwrap_or(&f.text), &r.text),
            FactKind::NotTrue => same_ask(&f.text, &r.text),
            _ => false,
        })
}

/// Whole-word match of `needle` in `hay` (both in one token form); an empty needle never matches.
fn has_phrase(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && format!(" {hay} ").contains(&format!(" {needle} "))
}

/// A word without surrounding punctuation or a possessive `'s`.
fn bare_word(word: &str) -> &str {
    let w =
        word.trim_matches(|c: char| ",;:()[]{}\"'!?.\u{2018}\u{2019}\u{201c}\u{201d}".contains(c));
    w.strip_suffix("'s")
        .or_else(|| w.strip_suffix("\u{2019}s"))
        .unwrap_or(w)
}

fn has_digit(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit())
}

/// Digit runs as written, and spelled-out number words (each hyphenated part on its own).
fn number_tokens(word: &str) -> Vec<&str> {
    if has_digit(word) {
        return vec![word];
    }
    word.split(|c: char| !c.is_alphanumeric())
        .filter(|p| {
            let p = p.to_lowercase();
            NUMBER_WORDS.contains(&p.as_str()) || p.ends_with("fold")
        })
        .collect()
}

/// The first word is exempt only when it is a common lead word.
fn is_name_word(word: &str, first: bool) -> bool {
    if first && LEAD_WORDS.contains(&word.to_lowercase().as_str()) {
        return false;
    }
    let mut chars = word.chars();
    let Some(head) = chars.next() else {
        return false;
    };
    let tail: Vec<char> = chars.collect();
    head.is_uppercase()
        || tail.iter().any(|c| c.is_uppercase())
        || tail.iter().any(|c| "+#./".contains(*c))
}

/// Token form of the cited facts' text, each role with its org, title and dates, and each bullet
/// with its parent role's.
fn cited_texts(cited: &[&Fact], facts: &[Fact]) -> Vec<String> {
    let role_parts = |kind: &FactKind| match kind {
        FactKind::Role { org, title, dates } => vec![org.clone(), title.clone(), dates.clone()],
        _ => vec![],
    };
    cited
        .iter()
        .flat_map(|f| {
            let extra = match &f.kind {
                FactKind::Bullet { role } => facts
                    .iter()
                    .find(|r| r.id == *role)
                    .map(|r| role_parts(&r.kind))
                    .unwrap_or_default(),
                kind => role_parts(kind),
            };
            std::iter::once(f.text.clone()).chain(extra)
        })
        .map(|t| token_form(&t))
        .collect()
}

fn verdict(line: &CvLine, facts: &[Fact], requirements: &[Requirement]) -> Option<RemovedReason> {
    if line.fact_ids.is_empty() {
        return Some(RemovedReason::NoFacts);
    }
    let mut cited = Vec::new();
    for id in &line.fact_ids {
        match facts.iter().find(|f| f.id == *id) {
            Some(f) => cited.push(f),
            None => return Some(RemovedReason::UnknownFact(*id)),
        }
    }
    if let Some(f) = cited.iter().find(|f| f.kind == FactKind::NotTrue) {
        return Some(RemovedReason::NotTrueFact(f.id));
    }
    let line_words = tokens(&line.text);
    let blocks = |f: &&Fact| {
        let words = content_words(&f.text);
        f.kind == FactKind::NotTrue
            && !words.is_empty()
            && words.iter().all(|w| line_words.contains(w))
    };
    if let Some(f) = facts.iter().find(blocks) {
        return Some(RemovedReason::NotTrueFact(f.id));
    }
    let line_form = line_words.join(" ");
    let texts = cited_texts(&cited, facts);
    let supported = |token: &str| {
        let t = token_form(token);
        t.is_empty() || texts.iter().any(|c| has_phrase(c, &t))
    };
    let words: Vec<&str> = line
        .text
        .split_whitespace()
        .map(bare_word)
        .filter(|w| !w.is_empty())
        .collect();
    if let Some(n) = words
        .iter()
        .flat_map(|w| number_tokens(w))
        .find(|n| !supported(n))
    {
        return Some(RemovedReason::Number(n.to_string()));
    }
    let name = words
        .iter()
        .enumerate()
        .filter(|(i, w)| !has_digit(w) && is_name_word(w, *i == 0))
        .map(|(_, w)| w.to_string())
        .chain(
            facts
                .iter()
                .filter(|f| f.kind == FactKind::Skill && !line.fact_ids.contains(&f.id))
                .filter(|f| has_phrase(&line_form, &token_form(&f.text)))
                .map(|f| f.text.clone()),
        )
        .chain(
            requirements
                .iter()
                .flat_map(|r| content_words(&r.text))
                .filter(|w| w.chars().count() >= MIN_REQUIREMENT_WORD && line_words.contains(w)),
        )
        .find(|w| !supported(w));
    name.map(|w| RemovedReason::Name(token_form(&w)))
}

/// Keeps the lines `verdict` passes; sections left empty are dropped.
fn filter_cv(
    cv: &TailoredCv,
    verdict: impl Fn(&CvLine) -> Option<RemovedReason>,
) -> (TailoredCv, Vec<RemovedLine>) {
    let mut removed = Vec::new();
    let mut keep = |lines: &[CvLine]| -> Vec<CvLine> {
        lines
            .iter()
            .filter(|l| match verdict(l) {
                Some(reason) => {
                    removed.push(RemovedLine {
                        text: l.text.clone(),
                        reason,
                    });
                    false
                }
                None => true,
            })
            .cloned()
            .collect()
    };
    let summary = keep(&cv.summary);
    let sections = cv
        .sections
        .iter()
        .map(|s| CvSection {
            heading: s.heading.clone(),
            lines: keep(&s.lines),
        })
        .filter(|s| !s.lines.is_empty())
        .collect();
    (TailoredCv { summary, sections }, removed)
}

/// Removes every line that claims something its cited facts do not support, then every bullet
/// not under its own role (`check_placement`).
/// Words of the job's `requirements` count as names when they appear in a line.
pub fn check_cv(
    cv: &TailoredCv,
    facts: &[Fact],
    requirements: &[Requirement],
) -> (TailoredCv, Vec<RemovedLine>) {
    let (checked, removed) = filter_cv(cv, |l| verdict(l, facts, requirements));
    let (placed, misplaced) = check_placement(cv, &checked, facts);
    (placed, removed.into_iter().chain(misplaced).collect())
}

/// Removes the lines a verifier flagged (matched by normalised text).
pub fn remove_lines(cv: &TailoredCv, texts: &[String]) -> (TailoredCv, Vec<RemovedLine>) {
    let flagged: Vec<String> = texts.iter().map(|t| normalise(t)).collect();
    filter_cv(cv, |l| {
        flagged
            .contains(&normalise(&l.text))
            .then_some(RemovedReason::Verifier)
    })
}

/// Per section (the summary is section 0), per line: how the line differs from the profile.
pub fn line_changes(cv: &TailoredCv, facts: &[Fact]) -> Vec<Vec<LineChange>> {
    std::iter::once(&cv.summary)
        .chain(cv.sections.iter().map(|s| &s.lines))
        .map(|lines| {
            lines
                .iter()
                .enumerate()
                .map(|(rank, l)| line_change(l, rank, facts))
                .collect()
        })
        .collect()
}

fn line_change(line: &CvLine, rank: usize, facts: &[Fact]) -> LineChange {
    let [id] = line.fact_ids.as_slice() else {
        return LineChange::Reworded;
    };
    let Some(fact) = facts.iter().find(|f| f.id == *id) else {
        return LineChange::Reworded;
    };
    if normalise(&line.text) != normalise(&fact.text) {
        return LineChange::Reworded;
    }
    let fact_rank = facts
        .iter()
        .filter(|f| f.kind.section() == fact.kind.section())
        .position(|f| f.id == fact.id);
    if fact_rank == Some(rank) {
        LineChange::Same
    } else {
        LineChange::Moved
    }
}

#[cfg(test)]
mod tests;
