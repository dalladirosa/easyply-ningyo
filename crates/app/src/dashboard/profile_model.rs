//! The pure parts of the Profile page: what to show, the import review text, file checks.
//! Facts now come from the server (`career_protocol::facts`), not local SQLite.

use career_protocol::facts::{self, CandidateDto, FactDto, FactKind, RoleMeta};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Plain,
    Role,
    Bullet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowVm {
    /// `None` for an answer: answers are shown, not edited here.
    pub id: Option<i64>,
    pub kind: RowKind,
    pub text: String,
    pub tag: &'static str,
    pub differs: bool,
}

impl RowVm {
    /// Answers are shown, not edited here.
    pub fn editable(&self) -> bool {
        self.id.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionVm {
    pub title: &'static str,
    pub rows: Vec<RowVm>,
}

/// (ProfileSection name, title) in page order. Extras sit at the end.
const SECTIONS: [(&str, &str); 7] = [
    ("contact", "Contact"),
    ("summary", "Summary"),
    ("experience", "Experience"),
    ("skills", "Skills"),
    ("education", "Education"),
    ("told_user", "Things you told Career Island"),
    ("extras", "Extras"),
];

/// The short provenance tag beside a row.
fn tag(source: &str) -> &'static str {
    match source {
        "cv" => "CV",
        "linkedin" | "linked_in" => "LinkedIn",
        "import" => "Import",
        "migration" => "Migration",
        _ => "You",
    }
}

fn row(f: &FactDto) -> RowVm {
    let (kind, text) = match &f.kind {
        FactKind::Role => {
            let meta = f.role_meta.clone().unwrap_or_default();
            let org = meta.org.as_deref().unwrap_or("");
            let title = meta.title.as_deref().unwrap_or(&f.text);
            let dates = meta.dates.as_deref().unwrap_or("");
            (
                RowKind::Role,
                if dates.is_empty() {
                    format!("{title} \u{b7} {org}")
                } else {
                    format!("{title} \u{b7} {org} \u{b7} {dates}")
                },
            )
        }
        FactKind::Bullet => (RowKind::Bullet, f.text.clone()),
        FactKind::NotTrue => (RowKind::Plain, format!("Not true: {}", f.text)),
        FactKind::Told => match &f.answers {
            Some(req) => (RowKind::Plain, format!("{} (answers: {req})", f.text)),
            None => (RowKind::Plain, f.text.clone()),
        },
        _ => (RowKind::Plain, f.text.clone()),
    };
    RowVm {
        id: Some(f.id),
        kind,
        text,
        tag: tag(&f.source),
        differs: f.differs,
    }
}

/// A role fact's org, normalised — the link bullets carry in `role_meta`.
fn role_org(f: &FactDto) -> Option<String> {
    if f.kind != FactKind::Role {
        return None;
    }
    f.role_meta
        .as_ref()
        .and_then(|m| m.org.clone())
        .map(|o| facts::normalise(&o))
}

fn bullet_org(f: &FactDto) -> Option<String> {
    if f.kind != FactKind::Bullet {
        return None;
    }
    f.role_meta
        .as_ref()
        .and_then(|m| m.org.clone())
        .map(|o| facts::normalise(&o))
}

/// Non-empty sections in page order; each role is followed by its bullets (matched by org).
pub fn profile_sections(facts: &[FactDto]) -> Vec<SectionVm> {
    let mut out = Vec::new();
    for (section, title) in SECTIONS {
        let in_section = || {
            facts
                .iter()
                .filter(move |f| f.section.name() == section)
        };
        let rows: Vec<RowVm> = if section == "experience" {
            let roles: Vec<&FactDto> = in_section()
                .filter(|f| f.kind == FactKind::Role)
                .collect();
            let mut bullets: Vec<&FactDto> = in_section()
                .filter(|f| f.kind == FactKind::Bullet)
                .collect();
            let mut rows = Vec::new();
            for role in &roles {
                rows.push(row(role));
                let org = role_org(role);
                let mut i = 0;
                while i < bullets.len() {
                    if org.is_some() && bullet_org(bullets[i]) == org {
                        rows.push(row(bullets.remove(i)));
                    } else {
                        i += 1;
                    }
                }
            }
            // Orphan bullets (no matching role) still show, at the end.
            rows.extend(bullets.iter().map(|b| row(b)));
            rows
        } else {
            in_section().map(row).collect()
        };
        if !rows.is_empty() {
            out.push(SectionVm { title, rows });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewList {
    /// For example "5 proposed".
    pub label: String,
    /// One line per item.
    pub items: Vec<String>,
}

/// Group a batch's candidates into review lists: what will be added, what is
/// already in the profile, what the user has decided.
pub fn candidate_lists(candidates: &[CandidateDto], existing: &[FactDto]) -> Vec<ReviewList> {
    let mut proposed = Vec::new();
    let mut dupes = Vec::new();
    let mut rejected = Vec::new();
    let existing_keys: std::collections::HashSet<String> = existing
        .iter()
        .map(|f| {
            facts::match_key(
                f.kind,
                &f.text,
                f.role_meta.as_ref().and_then(|m| m.org.as_deref()),
            )
        })
        .collect();
    for c in candidates {
        let line = candidate_line(c);
        match c.decision.as_str() {
            "reject" => rejected.push(line),
            _ if existing_keys.contains(&c.match_key) => dupes.push(line),
            _ => proposed.push(line),
        }
    }
    let mut out = Vec::new();
    if !proposed.is_empty() {
        out.push(ReviewList {
            label: format!("{} proposed", proposed.len()),
            items: proposed,
        });
    }
    if !dupes.is_empty() {
        out.push(ReviewList {
            label: format!("{} already in your profile", dupes.len()),
            items: dupes,
        });
    }
    if !rejected.is_empty() {
        out.push(ReviewList {
            label: format!("{} you rejected", rejected.len()),
            items: rejected,
        });
    }
    out
}

fn candidate_line(c: &CandidateDto) -> String {
    match &c.role_meta {
        Some(m) if c.kind == FactKind::Role => {
            let org = m.org.as_deref().unwrap_or("");
            let dates = m.dates.as_deref().unwrap_or("");
            if dates.is_empty() {
                format!("{} · {}", c.text, org)
            } else {
                format!("{} · {} · {}", c.text, org, dates)
            }
        }
        _ => c.text.clone(),
    }
}

/// The question shown before a delete; a role also says how many bullets go with it.
pub fn delete_prompt(facts: &[FactDto], id: i64) -> String {
    let Some(f) = facts.iter().find(|f| f.id == id) else {
        return "Delete this fact?".to_string();
    };
    if f.kind == FactKind::Role {
        let org = role_org(f);
        let n = facts
            .iter()
            .filter(|b| b.kind == FactKind::Bullet && bullet_org(b) == org)
            .count();
        if n == 0 {
            "Delete this role?".to_string()
        } else {
            format!("Delete this role and its {n} bullets?")
        }
    } else {
        "Delete this fact?".to_string()
    }
}

/// Role metadata the PATCH should send for a fact being edited, preserving
/// fields the form doesn't own (role_ref).
pub fn edited_meta(f: &FactDto, title: &str, org: &str, dates: &str) -> RoleMeta {
    let mut m = f.role_meta.clone().unwrap_or_default();
    m.title = Some(title.into());
    m.org = Some(org.into());
    m.dates = Some(dates.into());
    m
}

/// The consent body: names what is sent and where it goes.
pub fn consent_text(server_url: &str) -> String {
    format!(
        "Your document is uploaded to {server_url}, stored encrypted, and read by the AI provider to pull out profile facts. Nothing is applied until you review it."
    )
}

pub fn is_pdf_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub fn is_docx_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"))
}

const MAX_DOC_BYTES: u64 = 20 * 1024 * 1024;

/// Reads a document for upload (pdf, docx or text). Refuses big files by size
/// before reading. Messages never hold the path.
pub fn read_document(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|_| "Could not read that file.".to_string())?;
    if meta.len() > MAX_DOC_BYTES {
        return Err("That file is too large to import (over 20 MB).".to_string());
    }
    std::fs::read(path).map_err(|_| "Could not read that file.".to_string())
}

/// The MIME type the server uses to pick an extractor.
pub fn content_type(path: &Path) -> &'static str {
    if is_pdf_path(path) {
        "application/pdf"
    } else if is_docx_path(path) {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    } else {
        "text/plain"
    }
}

#[cfg(test)]
mod tests;
