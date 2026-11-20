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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SalaryInterval {
    Month,
    #[default]
    Year,
    Hour,
    Day,
    Week,
}

impl SalaryInterval {
    pub fn from_feed(value: &str) -> Self {
        match value {
            "per-month-salary" => Self::Month,
            "per-hour-wage" | "per-hour-salary" => Self::Hour,
            "per-day-wage" | "per-day-salary" => Self::Day,
            "per-week-wage" | "per-week-salary" => Self::Week,
            _ => Self::Year,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Month => "per-month-salary",
            Self::Year => "per-year-salary",
            Self::Hour => "per-hour-wage",
            Self::Day => "per-day-wage",
            Self::Week => "per-week-wage",
        }
    }

    pub fn annual(self, amount: f64) -> f64 {
        amount
            * match self {
                Self::Month => 12.0,
                Self::Year => 1.0,
                Self::Hour => 2080.0,
                Self::Day => 260.0,
                Self::Week => 52.0,
            }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub roles: Vec<String>,
    pub locations: Vec<String>,
    pub mode: WorkMode,
    pub min_salary: Option<Salary>,
    pub min_salary_abroad: Option<Salary>,
    pub prefer_remote: bool,
    pub prefer_relocation: bool,
    pub skipped_companies: Vec<String>,
}

impl Rules {
    pub fn has_filter(&self) -> bool {
        !self.roles.is_empty()
            || !self.locations.is_empty()
            || self.mode != WorkMode::Any
            || self.min_salary.is_some()
            || self.min_salary_abroad.is_some()
            || !self.skipped_companies.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_saved_filter_enables_discovery() {
        assert!(!Rules::default().has_filter());
        assert!(!Rules {
            prefer_remote: true,
            prefer_relocation: true,
            ..Rules::default()
        }
        .has_filter());
        assert!(Rules {
            min_salary_abroad: Some(Salary {
                amount: 100000.0,
                currency: "USD".into()
            }),
            ..Rules::default()
        }
        .has_filter());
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
    pub relocation: bool,
    pub mode: WorkMode,
    pub salary_min: Option<f64>,
    pub salary_max: Option<f64>,
    pub salary_currency: Option<String>,
    pub salary_interval: SalaryInterval,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedJob {
    pub id: i64,
    pub application: Option<crate::Application>,
}
