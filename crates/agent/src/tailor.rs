//! Tailors the profile to a job post: one tailor call, the "never invent" check, one verifier call.

use crate::provider::{Provider, ProviderError};
use ningyo_core::profile::{Fact, FactId, FactKind};
use ningyo_core::tailored::{
    check_cv, check_placement, remove_lines, CvLine, CvSection, RemovedLine, Requirement,
    TailoredCv,
};
use serde_json::Value;

mod prompt;

pub const MAX_POST_CHARS: usize = 20_000;
const MAX_STRING_CHARS: usize = 500;
const SUMMARY: &str = "Summary";
const HEADINGS: [&str; 4] = [SUMMARY, "Experience", "Skills", "Education"];

pub struct TailorResult {
    pub company: String,
    pub role: String,
    pub requirements: Vec<Requirement>,
    pub cv: TailoredCv,
    pub removed: Vec<RemovedLine>,
}

/// Carries no text, only the kind of failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailorError {
    EmptyPost,
    TooLarge,
    NoFacts,
    Provider(ProviderError),
    BadOutput,
}

impl TailorError {
    pub fn user_message(&self) -> &'static str {
        match self {
            TailorError::EmptyPost => "Paste a job post first.",
            TailorError::TooLarge => "This job post is too long. Paste only the job description.",
            TailorError::NoFacts => "Your profile is empty. Import your CV first.",
            TailorError::Provider(e) => e.user_message(),
            TailorError::BadOutput => "The model's answer was not usable. Try again.",
        }
    }
}

/// The model's first answer, before any check.
struct Draft {
    company: String,
    role: String,
    requirements: Vec<Requirement>,
    cv: TailoredCv,
}

pub fn tailor(
    provider: &dyn Provider,
    post: &str,
    facts: &[Fact],
) -> Result<TailorResult, TailorError> {
    if post.chars().count() > MAX_POST_CHARS {
        return Err(TailorError::TooLarge);
    }
    let post = prompt::strip_delimiters(post);
    if post.trim().is_empty() {
        return Err(TailorError::EmptyPost);
    }
    // Contact facts are not needed to tailor and never become CV lines.
    let facts: Vec<Fact> = facts
        .iter()
        .filter(|f| f.kind != FactKind::Contact)
        .cloned()
        .collect();
    if facts.iter().all(|f| f.kind == FactKind::NotTrue) {
        return Err(TailorError::NoFacts);
    }
    let raw = provider
        .complete(&prompt::tailor_request(&post, &facts))
        .map_err(TailorError::Provider)?;
    let draft = parse_draft(&raw, &facts)?;
    let (checked, check_removed) = check_cv(&draft.cv, &facts, &draft.requirements);
    let raw = provider
        .complete(&prompt::verify_request(&checked, &facts))
        .map_err(TailorError::Provider)?;
    let flagged = flagged_texts(&raw, &checked)?;
    let (verified, verifier_removed) = remove_lines(&checked, &flagged);
    // A role line the verifier removed must not leave its bullets under the role above.
    let (cv, misplaced) = check_placement(&draft.cv, &verified, &facts);
    Ok(TailorResult {
        company: draft.company,
        role: draft.role,
        requirements: draft.requirements,
        cv,
        removed: check_removed
            .into_iter()
            .chain(verifier_removed)
            .chain(misplaced)
            .collect(),
    })
}

/// One line of text: newlines and runs of whitespace become single spaces, so model text cannot
/// fake prompt structure or break the PDF.
fn clean(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_STRING_CHARS)
        .collect()
}

fn text(v: &Value, key: &str) -> Result<String, TailorError> {
    v.get(key)
        .and_then(Value::as_str)
        .map(clean)
        .ok_or(TailorError::BadOutput)
}

fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, TailorError> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or(TailorError::BadOutput)
}

fn line(v: &Value) -> Result<CvLine, TailorError> {
    let fact_ids = array(v, "fact_ids")?
        .iter()
        .map(|id| id.as_i64().ok_or(TailorError::BadOutput))
        .collect::<Result<_, _>>()?;
    Ok(CvLine {
        text: text(v, "text")?,
        fact_ids,
    })
}

/// Lines with empty text are dropped.
fn lines(v: &Value, key: &str) -> Result<Vec<CvLine>, TailorError> {
    array(v, key)?
        .iter()
        .map(line)
        .filter(|l| !matches!(l, Ok(l) if l.text.is_empty()))
        .collect()
}

fn heading(raw: &str) -> Option<&'static str> {
    HEADINGS
        .into_iter()
        .find(|h| h.eq_ignore_ascii_case(raw.trim()))
}

/// Ids only count when they name a fact the person can claim.
fn requirement(line: CvLine, facts: &[Fact]) -> Requirement {
    let claimable = |id: &FactId| {
        facts
            .iter()
            .any(|f| f.id == *id && f.kind != FactKind::NotTrue)
    };
    Requirement {
        text: line.text,
        covered_by: line.fact_ids.into_iter().filter(claimable).collect(),
    }
}

fn parse_draft(raw: &str, facts: &[Fact]) -> Result<Draft, TailorError> {
    let v: Value = serde_json::from_str(raw).map_err(|_| TailorError::BadOutput)?;
    let sections = array(&v, "sections")?
        .iter()
        .map(|s| Ok((heading(&text(s, "heading")?), lines(s, "lines")?)))
        .collect::<Result<Vec<_>, TailorError>>()?;
    let summary = lines(&v, "summary")?
        .into_iter()
        .chain(
            sections
                .iter()
                .filter(|(h, _)| *h == Some(SUMMARY))
                .flat_map(|(_, l)| l.clone()),
        )
        .collect();
    let sections = sections
        .into_iter()
        .filter_map(|(h, lines)| match h {
            Some(h) if h != SUMMARY => Some(CvSection {
                heading: h.into(),
                lines,
            }),
            _ => None,
        })
        .collect();
    Ok(Draft {
        company: text(&v, "company")?,
        role: text(&v, "role")?,
        requirements: lines(&v, "requirements")?
            .into_iter()
            .map(|l| requirement(l, facts))
            .collect(),
        cv: TailoredCv { summary, sections },
    })
}

/// The exact text of each line the verifier flagged by index; an unknown index is bad output.
fn flagged_texts(raw: &str, cv: &TailoredCv) -> Result<Vec<String>, TailorError> {
    let v: Value = serde_json::from_str(raw).map_err(|_| TailorError::BadOutput)?;
    let lines: Vec<&CvLine> = prompt::cv_lines(cv).collect();
    array(&v, "unsupported")?
        .iter()
        .map(|i| {
            i.as_u64()
                .and_then(|i| lines.get(usize::try_from(i).ok()?))
                .map(|l| l.text.clone())
                .ok_or(TailorError::BadOutput)
        })
        .collect()
}

#[cfg(test)]
mod tests;
