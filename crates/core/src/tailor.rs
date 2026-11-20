use crate::cv::{BulletRef, Cv};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    En,
    Id,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirements {
    pub language: Lang,
    pub items: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailoredCv {
    pub language: Lang,
    pub summary: Option<TailoredLine>,
    pub sections: Vec<TailoredSection>,
    pub coverage: Vec<Coverage>,
    pub gaps: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailoredSection {
    pub source: usize,
    pub entries: Vec<TailoredEntry>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailoredEntry {
    pub source: usize,
    pub bullets: Vec<TailoredLine>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailoredLine {
    pub source: BulletRef,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub requirement: String,
    pub sources: Vec<BulletRef>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    BadSection(usize),
    BadEntry { section: usize, entry: usize },
    BadSource(BulletRef),
    InventedNumber { source: BulletRef, number: String },
    UnknownWord(String),
    CoverageIsGap(String),
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '#' | '.' | '%' | '-' | '/')))
        .map(|s| s.trim_matches(['.', '-', '/']))
        .filter(|s| !s.is_empty())
}

fn numbers(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',')))
        .map(|s| s.trim_matches(['.', ',']))
        .filter(|s| s.chars().any(|c| c.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

pub fn validate(profile: &Cv, t: &TailoredCv) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut vocabulary = HashSet::new();
    let mut add = |text: &str| {
        vocabulary.extend(tokens(text).map(|s| s.to_lowercase()));
    };
    add(&profile.name);
    add(&profile.headline);
    for contact in &profile.contact {
        add(contact);
    }
    for section in &profile.sections {
        add(&section.title);
        for entry in &section.entries {
            add(&entry.heading);
            for text in &entry.bullets {
                add(text);
            }
        }
    }
    let mut lines = Vec::new();
    if let Some(line) = &t.summary {
        lines.push(line);
    }
    for section in &t.sections {
        if profile.sections.get(section.source).is_none() {
            violations.push(Violation::BadSection(section.source));
        }
        for entry in &section.entries {
            if profile
                .sections
                .get(section.source)
                .and_then(|s| s.entries.get(entry.source))
                .is_none()
            {
                violations.push(Violation::BadEntry {
                    section: section.source,
                    entry: entry.source,
                });
            }
            lines.extend(&entry.bullets);
        }
    }
    for line in lines {
        if let Some(original) = profile.bullet(line.source) {
            let allowed = numbers(original);
            for number in numbers(&line.text).difference(&allowed) {
                violations.push(Violation::InventedNumber {
                    source: line.source,
                    number: number.clone(),
                });
            }
        } else {
            violations.push(Violation::BadSource(line.source));
        }
        if t.language == Lang::En {
            for word in tokens(&line.text) {
                if (word
                    .chars()
                    .any(|c| c.is_uppercase() || c.is_ascii_digit() || !c.is_alphanumeric()))
                    && !vocabulary.contains(&word.to_lowercase())
                {
                    violations.push(Violation::UnknownWord(word.into()));
                }
            }
        }
    }
    for coverage in &t.coverage {
        for source in &coverage.sources {
            if profile.bullet(*source).is_none() {
                violations.push(Violation::BadSource(*source));
            }
        }
        if t.gaps.contains(&coverage.requirement) {
            violations.push(Violation::CoverageIsGap(coverage.requirement.clone()));
        }
    }
    violations
}

fn keywords(text: &str) -> HashSet<String> {
    tokens(text)
        .map(str::to_lowercase)
        .filter(|s| {
            !matches!(
                s.as_str(),
                "a" | "an"
                    | "the"
                    | "and"
                    | "or"
                    | "in"
                    | "of"
                    | "to"
                    | "with"
                    | "for"
                    | "dan"
                    | "atau"
                    | "di"
                    | "ke"
                    | "dengan"
                    | "untuk"
                    | "yang"
            )
        })
        .collect()
}

pub fn offline_tailor(profile: &Cv, requirements: &Requirements) -> TailoredCv {
    let all = keywords(&requirements.items.join(" "));
    let score = |text: &str| keywords(text).intersection(&all).count();
    let mut result = TailoredCv {
        language: requirements.language,
        summary: None,
        sections: Vec::new(),
        coverage: Vec::new(),
        gaps: Vec::new(),
    };
    for (s, section) in profile.sections.iter().enumerate() {
        let mut entries: Vec<_> = section
            .entries
            .iter()
            .enumerate()
            .map(|(e, entry)| {
                let mut bullets: Vec<_> = entry
                    .bullets
                    .iter()
                    .enumerate()
                    .map(|(b, text)| TailoredLine {
                        source: BulletRef {
                            section: s,
                            entry: e,
                            bullet: b,
                        },
                        text: text.clone(),
                    })
                    .collect();
                bullets.sort_by_cached_key(|line| std::cmp::Reverse(score(&line.text)));
                TailoredEntry { source: e, bullets }
            })
            .collect();
        entries.sort_by_cached_key(|entry| {
            std::cmp::Reverse(entry.bullets.iter().map(|b| score(&b.text)).sum::<usize>())
        });
        result.sections.push(TailoredSection { source: s, entries });
    }
    for requirement in &requirements.items {
        let wanted = keywords(requirement);
        let mut sources = Vec::new();
        for section in &result.sections {
            for entry in &section.entries {
                for line in &entry.bullets {
                    if !keywords(&line.text).is_disjoint(&wanted) {
                        sources.push(line.source);
                    }
                }
            }
        }
        if sources.is_empty() {
            result.gaps.push(requirement.clone());
        } else {
            result.coverage.push(Coverage {
                requirement: requirement.clone(),
                sources,
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cv::parse_cv_text;
    fn fixture() -> (Cv, Requirements) {
        (parse_cv_text("Alex\nEngineer\nExperience\nFirst\n- Maintained SQL\nSecond\n- Built tools\n- Built Rust services for 20 clients"), Requirements { language: Lang::En, items: vec!["Rust services".into(), "Kubernetes".into()] })
    }
    #[test]
    fn offline_orders_and_covers_without_changes() {
        let (cv, req) = fixture();
        let t = offline_tailor(&cv, &req);
        assert_eq!(t.sections[0].entries[0].source, 1);
        assert_eq!(t.sections[0].entries[0].bullets[0].source.bullet, 1);
        assert_eq!(t.gaps, ["Kubernetes"]);
        assert_eq!(t.coverage[0].requirement, "Rust services");
        for e in &t.sections[0].entries {
            for b in &e.bullets {
                assert_eq!(Some(b.text.as_str()), cv.bullet(b.source));
            }
        }
        assert!(validate(&cv, &t).is_empty());
        let empty = offline_tailor(&Cv::default(), &req);
        assert_eq!(empty.gaps, req.items);
        assert!(validate(&Cv::default(), &empty).is_empty());
    }
    #[test]
    fn rejects_inventions_and_invalid_references() {
        let (cv, req) = fixture();
        let mut t = offline_tailor(&cv, &req);
        t.sections[0].entries[0].bullets[0].text = "Built Kubernetes for 200 clients".into();
        let errors = validate(&cv, &t);
        assert!(errors
            .iter()
            .any(|v| matches!(v, Violation::InventedNumber { number, .. } if number == "200")));
        assert!(errors.contains(&Violation::UnknownWord("Kubernetes".into())));
        t.language = Lang::Id;
        assert!(validate(&cv, &t)
            .iter()
            .any(|v| matches!(v, Violation::InventedNumber { .. })));
        assert!(!validate(&cv, &t)
            .iter()
            .any(|v| matches!(v, Violation::UnknownWord(_))));
        t.sections[0].source = 99;
        t.sections[0].entries[0].source = 99;
        t.coverage[0].sources[0].bullet = 99;
        t.summary = Some(TailoredLine {
            source: BulletRef {
                section: 99,
                entry: 0,
                bullet: 0,
            },
            text: "bad".into(),
        });
        t.gaps.push(t.coverage[0].requirement.clone());
        let errors = validate(&cv, &t);
        assert!(errors.iter().any(|v| matches!(v, Violation::BadSource(_))));
        assert!(errors.contains(&Violation::BadSection(99)));
        assert!(errors
            .iter()
            .any(|v| matches!(v, Violation::BadEntry { .. })));
        assert!(errors
            .iter()
            .any(|v| matches!(v, Violation::CoverageIsGap(_))));
    }

    #[test]
    fn validates_tech_symbols_and_numbers_against_the_specific_bullet() {
        let cv = parse_cv_text("Alex\nEngineer\nExperience\nAcme\n- Built C++ services for 10 clients\n- Used AWS for 20 clients");
        let req = Requirements {
            language: Lang::En,
            items: Vec::new(),
        };
        let mut t = offline_tailor(&cv, &req);
        assert_eq!(t.sections[0].entries[0].bullets[0].source.bullet, 0);
        assert!(validate(&cv, &t).is_empty());
        t.sections[0].entries[0].bullets[0].text = "Built C# services for 20 clients".into();
        let errors = validate(&cv, &t);
        assert!(errors.contains(&Violation::UnknownWord("C#".into())));
        assert!(errors
            .iter()
            .any(|v| matches!(v, Violation::InventedNumber { number, .. } if number == "20")));
    }
}
