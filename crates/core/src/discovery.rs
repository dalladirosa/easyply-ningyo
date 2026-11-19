#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkMode {
    #[default]
    Any,
    Remote,
    Onsite,
    Hybrid,
}

impl WorkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Remote => "remote",
            Self::Onsite => "onsite",
            Self::Hybrid => "hybrid",
        }
    }
}

impl std::str::FromStr for WorkMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "any" => Ok(Self::Any),
            "remote" => Ok(Self::Remote),
            "onsite" => Ok(Self::Onsite),
            "hybrid" => Ok(Self::Hybrid),
            _ => Err(format!("invalid work mode: {s}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Salary {
    pub amount: f64,
    pub currency: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub roles: Vec<String>,
    pub locations: Vec<String>,
    pub mode: WorkMode,
    pub min_salary: Option<Salary>,
    pub skipped_companies: Vec<String>,
}

impl Rules {
    pub fn has_filter(&self) -> bool {
        !self.roles.is_empty()
            || !self.locations.is_empty()
            || self.mode != WorkMode::Any
            || self.min_salary.is_some()
            || !self.skipped_companies.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_saved_filter_enables_discovery() {
        assert!(!Rules::default().has_filter());
        for rules in [
            Rules {
                roles: vec!["engineer".into()],
                ..Rules::default()
            },
            Rules {
                locations: vec!["Jakarta".into()],
                ..Rules::default()
            },
            Rules {
                mode: WorkMode::Remote,
                ..Rules::default()
            },
            Rules {
                mode: WorkMode::Onsite,
                ..Rules::default()
            },
            Rules {
                mode: WorkMode::Hybrid,
                ..Rules::default()
            },
            Rules {
                min_salary: Some(Salary {
                    amount: 0.0,
                    currency: "USD".into(),
                }),
                ..Rules::default()
            },
            Rules {
                skipped_companies: vec!["Example".into()],
                ..Rules::default()
            },
        ] {
            assert!(rules.has_filter());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Greenhouse,
    Lever,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Greenhouse => "greenhouse",
            Self::Lever => "lever",
        }
    }
}

impl std::str::FromStr for Source {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "greenhouse" => Ok(Self::Greenhouse),
            "lever" => Ok(Self::Lever),
            _ => Err(format!("invalid source: {s}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub source: Source,
    pub token: String,
    pub name: String,
}

impl Watch {
    pub fn has_valid_token(&self) -> bool {
        !self.token.is_empty()
            && self
                .token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Posting {
    pub source: Source,
    pub external_id: String,
    pub company: String,
    pub title: String,
    pub location: String,
    pub url: String,
    pub remote: bool,
    pub mode: WorkMode,
    pub salary_min: Option<f64>,
    pub salary_max: Option<f64>,
    pub salary_currency: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedJob {
    pub id: i64,
    pub application: Option<crate::Application>,
}
