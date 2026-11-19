//! The pure parts of the Profile page: what to show, the import review text, file checks.

use career_agent::import::MAX_PDF_BYTES;
use career_core::profile::{Fact, FactId, FactKind, ProfileSection, Source};
use career_core::reimport::ImportReview;
use career_core::Settings;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Plain,
    Role,
    Bullet,
    Answer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowVm {
    /// `None` for an answer: answers are shown, not edited here.
    pub id: Option<FactId>,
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

const SECTIONS: [(ProfileSection, &str); 6] = [
    (ProfileSection::Contact, "Contact"),
    (ProfileSection::Summary, "Summary"),
    (ProfileSection::Experience, "Experience"),
    (ProfileSection::Skills, "Skills"),
    (ProfileSection::Education, "Education"),
    (ProfileSection::ToldUser, "Things you told Career Island"),
];

fn tag(s: Source) -> &'static str {
    match s {
        Source::Cv => "CV",
        Source::LinkedIn => "LinkedIn",
        Source::User => "You",
    }
}

fn row(f: &Fact) -> RowVm {
    let (kind, text) = match &f.kind {
        FactKind::Role { org, title, dates } if dates.is_empty() => {
            (RowKind::Role, format!("{title} \u{b7} {org}"))
        }
        FactKind::Role { org, title, dates } => (
            RowKind::Role,
            format!("{title} \u{b7} {org} \u{b7} {dates}"),
        ),
        FactKind::Bullet { .. } => (RowKind::Bullet, f.text.clone()),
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
        tag: tag(f.source),
        differs: f.differs,
    }
}

/// Non-empty sections in page order; each role is followed by its bullets.
pub fn profile_sections(facts: &[Fact], answers: &[(String, String)]) -> Vec<SectionVm> {
    let mut out = Vec::new();
    for (section, title) in SECTIONS {
        let in_section = || facts.iter().filter(move |f| f.kind.section() == section);
        let mut rows: Vec<RowVm> = if section == ProfileSection::Experience {
            in_section()
                .filter(|f| matches!(f.kind, FactKind::Role { .. }))
                .flat_map(|role| {
                    let bullets = in_section()
                        .filter(|b| matches!(b.kind, FactKind::Bullet { role: r } if r == role.id));
                    std::iter::once(role).chain(bullets).map(row)
                })
                .collect()
        } else {
            in_section().map(row).collect()
        };
        if section == ProfileSection::ToldUser {
            rows.extend(answers.iter().map(|(k, v)| RowVm {
                id: None,
                kind: RowKind::Answer,
                text: format!("{k}: {v}"),
                tag: "Your answer",
                differs: false,
            }));
        }
        if !rows.is_empty() {
            out.push(SectionVm { title, rows });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewList {
    /// For example "3 added".
    pub label: String,
    pub items: Vec<String>,
}

/// One list per kind of change that has something in it; stored facts are named from `facts`.
pub fn review_lists(r: &ImportReview, facts: &[Fact]) -> Vec<ReviewList> {
    let stored = |ids: &[FactId]| -> Vec<String> {
        ids.iter()
            .filter_map(|id| facts.iter().find(|f| f.id == *id).map(|f| row(f).text))
            .collect()
    };
    let new = |t: &career_core::profile::NewFact| t.text.clone();
    let groups = [
        (
            r.added.len(),
            "added",
            "added",
            r.added.iter().map(new).collect(),
        ),
        (
            r.updated.len(),
            "updated",
            "updated",
            r.updated.iter().map(|(_, f)| new(f)).collect(),
        ),
        (
            r.conflicts.len(),
            "conflict",
            "conflicts",
            r.conflicts.iter().map(|c| new(&c.incoming)).collect(),
        ),
        (r.gone.len(), "removed", "removed", stored(&r.gone)),
        (
            r.kept_user.len(),
            "kept (your edit)",
            "kept (your edits)",
            stored(&r.kept_user),
        ),
    ];
    groups
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many, items)| ReviewList {
            label: format!("{n} {}", if n == 1 { one } else { many }),
            items,
        })
        .collect()
}

#[cfg(test)]
/// The count lines of an import review, such as "3 added" and "1 conflict"; empty when nothing changes.
pub fn review_summary(r: &ImportReview) -> Vec<String> {
    review_lists(r, &[]).into_iter().map(|l| l.label).collect()
}

/// The question shown before a delete; a role also says how many bullets go with it.
pub fn delete_prompt(facts: &[Fact], id: FactId) -> String {
    let bullets = facts
        .iter()
        .filter(|f| matches!(f.kind, FactKind::Bullet { role } if role == id))
        .count();
    match bullets {
        0 => "Delete this?".into(),
        1 => "Delete this? This also removes its 1 bullet.".into(),
        n => format!("Delete this? This also removes its {n} bullets."),
    }
}

/// The first import asks before anything leaves the machine.
pub fn import_needs_consent_first(settings: &Settings) -> bool {
    !settings.import_consent
}

/// The consent body: names what is sent and to which host and model, taken from the settings.
pub fn consent_text(source: Source, settings: &Settings) -> String {
    let url = settings.provider_base_url.trim();
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = host.split('/').next().unwrap_or(host);
    let what = match source {
        Source::LinkedIn => "your LinkedIn profile",
        _ => "your CV",
    };
    format!(
        "Career Island sends {what} to {host} ({}) to read it. Nothing is saved until you review \
         the result, and nothing is sent anywhere else.",
        settings.provider_model
    )
}

pub fn is_pdf_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Reads a chosen PDF. Refuses a big file by its size before reading it. Messages never hold the path.
pub fn read_pdf(path: &Path) -> Result<Vec<u8>, String> {
    if !is_pdf_path(path) {
        return Err("Career Island reads PDF files only.".into());
    }
    let unreadable = |_| "Career Island could not read that file.".to_string();
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let len = file.metadata().map_err(unreadable)?.len();
    if len > MAX_PDF_BYTES as u64 {
        return Err(career_agent::import::ImportError::TooLarge
            .user_message()
            .into());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    // The file may grow after the size check; never read past the limit.
    file.take(MAX_PDF_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > MAX_PDF_BYTES {
        return Err(career_agent::import::ImportError::TooLarge
            .user_message()
            .into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
