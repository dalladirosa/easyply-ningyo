//! Career profile facts + match-key logic shared by the client (SQLite) and the
//! server (Postgres). Kinds are serialized snake_case for the wire + DB.

use serde::{Deserialize, Serialize};

/// One checkable statement the profile is built from (M2.4: kinds extended).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    Contact,
    Summary,
    /// Experience role heading; `role_meta` carries org/title/dates.
    Role,
    /// Bullet under a role; `role_meta` carries the parent role's key.
    Bullet,
    Skill,
    Education,
    /// A fact the user gave in their own words (gap answer etc.).
    Told,
    /// Never include, never ask again.
    NotTrue,
    Certification,
    Project,
    Language,
    Link,
    Location,
    WorkAuthorization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileSection {
    Contact,
    Summary,
    Experience,
    Skills,
    Education,
    ToldUser,
    Extras,
}

impl ProfileSection {
    pub fn name(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::Summary => "summary",
            Self::Experience => "experience",
            Self::Skills => "skills",
            Self::Education => "education",
            Self::ToldUser => "told_user",
            Self::Extras => "extras",
        }
    }
}

impl FactKind {
    pub fn section(self) -> ProfileSection {
        match self {
            Self::Contact => ProfileSection::Contact,
            Self::Summary => ProfileSection::Summary,
            Self::Role | Self::Bullet => ProfileSection::Experience,
            Self::Skill => ProfileSection::Skills,
            Self::Education => ProfileSection::Education,
            Self::Told | Self::NotTrue => ProfileSection::ToldUser,
            Self::Certification
            | Self::Project
            | Self::Language
            | Self::Link
            | Self::Location
            | Self::WorkAuthorization => ProfileSection::Extras,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::Summary => "summary",
            Self::Role => "role",
            Self::Bullet => "bullet",
            Self::Skill => "skill",
            Self::Education => "education",
            Self::Told => "told",
            Self::NotTrue => "not_true",
            Self::Certification => "certification",
            Self::Project => "project",
            Self::Language => "language",
            Self::Link => "link",
            Self::Location => "location",
            Self::WorkAuthorization => "work_authorization",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "contact" => Self::Contact,
            "summary" => Self::Summary,
            "role" => Self::Role,
            "bullet" => Self::Bullet,
            "skill" => Self::Skill,
            "education" => Self::Education,
            "told" => Self::Told,
            "not_true" => Self::NotTrue,
            "certification" => Self::Certification,
            "project" => Self::Project,
            "language" => Self::Language,
            "link" => Self::Link,
            "location" => Self::Location,
            "work_authorization" => Self::WorkAuthorization,
            _ => return None,
        })
    }
}

/// Lowercase; every run of non-alphanumeric characters becomes one space; trimmed.
pub fn normalise(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    out
}

/// Identity of a fact across imports: section plus normalised text. A role is keyed by
/// its org under `experience-role`, so it never collides with a bullet's `experience` key.
pub fn match_key(kind: FactKind, text: &str, role_org: Option<&str>) -> String {
    match kind {
        FactKind::Role => format!("experience-role|{}", normalise(role_org.unwrap_or(text))),
        _ => format!("{}|{}", kind.section().name(), normalise(text)),
    }
}

/// What deleting a fact remembers: a role by org+title+dates so deleting one of two
/// roles at an org does not hide the other; anything else by its `match_key`.
pub fn tombstone_key(
    kind: FactKind,
    text: &str,
    role: Option<(&str, &str, &str)>, // (org, title, dates)
) -> String {
    match (kind, role) {
        (FactKind::Role, Some((org, title, dates))) => format!(
            "experience-role|{}|{}|{}",
            normalise(org),
            normalise(title),
            normalise(dates)
        ),
        _ => match_key(kind, text, None),
    }
}

// ---------- wire DTOs ----------------------------------------------------------

/// `role`/`bullet` metadata stored as JSONB beside the fact text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RoleMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<String>,
    /// For a bullet: the match_key of its parent role, or a `pending:<n>` index into
    /// the same import batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_ref: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FactDto {
    pub id: i64,
    pub section: ProfileSection,
    pub kind: FactKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_meta: Option<RoleMeta>,
    pub source: String,
    pub user_owned: bool,
    pub differs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewFactDto {
    pub kind: FactKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_meta: Option<RoleMeta>,
    #[serde(default)]
    pub source: Option<String>,
    /// Requirement a `told` fact answers (not citable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
}

impl NewFactDto {
    pub fn new(kind: FactKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            role_meta: None,
            source: None,
            answers: None,
        }
    }
    pub fn with_meta(mut self, meta: Option<RoleMeta>) -> Self {
        self.role_meta = meta;
        self
    }
    pub fn source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }
    pub fn answers(mut self, answers: impl Into<String>) -> Self {
        self.answers = Some(answers.into());
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateDto {
    pub id: String, // uuid
    pub section: ProfileSection,
    pub kind: FactKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_meta: Option<RoleMeta>,
    pub match_key: String,
    /// `pending` | `accept` | `reject`
    pub decision: String,
    /// While the import awaits review: `duplicate` (the profile already has it) or `removed`
    /// (the user deleted it before) when apply would skip the candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportBatchDto {
    pub id: String,
    /// `pending` | `extracting` | `extracted` | `reviewed` | `applied` | `failed`
    pub status: String,
    pub candidates: Vec<CandidateDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
