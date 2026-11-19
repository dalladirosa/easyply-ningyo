//! Profile facts: the small, checkable statements a CV is built from.

pub type FactId = i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactKind {
    Contact,
    Summary,
    Role {
        org: String,
        title: String,
        dates: String,
    },
    Bullet {
        role: FactId,
    },
    Skill,
    Education,
    /// A fact the user gave in their own words.
    Told,
    /// A negative fact: never include it, never ask about it.
    NotTrue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileSection {
    Contact,
    Summary,
    Experience,
    Skills,
    Education,
    ToldUser,
}

impl ProfileSection {
    pub fn name(self) -> &'static str {
        match self {
            ProfileSection::Contact => "contact",
            ProfileSection::Summary => "summary",
            ProfileSection::Experience => "experience",
            ProfileSection::Skills => "skills",
            ProfileSection::Education => "education",
            ProfileSection::ToldUser => "told_user",
        }
    }
}

impl FactKind {
    pub fn section(&self) -> ProfileSection {
        match self {
            FactKind::Contact => ProfileSection::Contact,
            FactKind::Summary => ProfileSection::Summary,
            FactKind::Role { .. } | FactKind::Bullet { .. } => ProfileSection::Experience,
            FactKind::Skill => ProfileSection::Skills,
            FactKind::Education => ProfileSection::Education,
            FactKind::Told | FactKind::NotTrue => ProfileSection::ToldUser,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Cv,
    LinkedIn,
    User,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub id: FactId,
    pub kind: FactKind,
    pub text: String,
    pub source: Source,
    pub user_owned: bool,
    pub differs: bool,
    /// For a `Told` gap answer: the requirement it answers. Only used to not ask again; never
    /// part of the citable text.
    pub answers: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFact {
    pub kind: FactKind,
    pub text: String,
    pub source: Source,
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

/// Identity of a fact across imports: section plus normalised text. A role is keyed by its org
/// under `experience-role`, so it never collides with a bullet's `experience` key.
pub fn match_key(kind: &FactKind, text: &str) -> String {
    match kind {
        FactKind::Role { org, .. } => format!("experience-role|{}", normalise(org)),
        _ => format!("{}|{}", kind.section().name(), normalise(text)),
    }
}

/// What deleting a fact remembers: a role by its org, title and dates, so deleting one of two
/// roles at an org does not hide the other; anything else by its `match_key`.
pub fn tombstone_key(kind: &FactKind, text: &str) -> String {
    match kind {
        FactKind::Role { org, title, dates } => format!(
            "experience-role|{}|{}|{}",
            normalise(org),
            normalise(title),
            normalise(dates)
        ),
        _ => match_key(kind, text),
    }
}

/// Incoming bullets (not yet stored) name their role by its position in the same incoming slice.
pub fn pending_role(index: usize) -> FactId {
    -(index as i64) - 1
}

pub fn pending_index(id: FactId) -> Option<usize> {
    (id < 0).then(|| (-(id + 1)) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(title: &str) -> FactKind {
        FactKind::Role {
            org: "Kopi Studio".into(),
            title: title.into(),
            dates: "2021 to 2024".into(),
        }
    }

    #[test]
    fn normalise_ignores_case_space_punctuation() {
        assert_eq!(normalise("  SQL, Python & dbt! "), "sql python dbt");
        assert_eq!(normalise("Café Bandung"), "café bandung");
    }

    #[test]
    fn role_match_key_uses_org() {
        assert_eq!(
            match_key(&role("Analyst"), "Analyst, Kopi Studio"),
            match_key(&role("Lead"), "Lead, Kopi Studio")
        );
        assert_eq!(
            match_key(&role("Analyst"), "x"),
            "experience-role|kopi studio"
        );
        assert_ne!(
            match_key(&role("Analyst"), "kopi studio"),
            match_key(&FactKind::Bullet { role: 1 }, "kopi studio")
        );
    }

    #[test]
    fn pending_role_round_trips() {
        for i in [0, 1, 7] {
            assert_eq!(pending_index(pending_role(i)), Some(i));
        }
        assert_eq!(pending_role(0), -1);
        assert_eq!(pending_index(0), None);
        assert_eq!(pending_index(42), None);
    }

    #[test]
    fn not_true_belongs_to_told_user() {
        assert_eq!(FactKind::NotTrue.section(), ProfileSection::ToldUser);
        assert_eq!(FactKind::Told.section(), ProfileSection::ToldUser);
    }
}
