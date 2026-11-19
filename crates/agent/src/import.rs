//! Turns a CV PDF or pasted LinkedIn text into profile facts via the model.

use crate::provider::{ChatRequest, Provider, ProviderError};
use career_core::profile::{pending_role, FactKind, NewFact, Source};
use serde_json::{json, Value};
use std::time::Duration;

pub const MAX_PDF_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_TEXT_CHARS: usize = 60_000;
const MAX_STRING_CHARS: usize = 500;
const MAX_FACTS: usize = 200;
const IMPORT_TIMEOUT: Duration = Duration::from_secs(120);

const SYSTEM: &str = "You read a CV or LinkedIn profile and list what it says. \
Extract only what is written. Do not summarise, rephrase or add anything. \
Keep the person's own wording. Answer with JSON only.";

pub enum ImportInput {
    Pdf(Vec<u8>),
    Text(String),
}

/// Carries no text, only the kind of failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    NoText,
    TooLarge,
    Provider(ProviderError),
    BadOutput,
}

impl ImportError {
    pub fn user_message(&self) -> &'static str {
        match self {
            ImportError::NoText => "This PDF has no text Career Island can read.",
            ImportError::TooLarge => "This file is too big to import. Try a shorter CV.",
            ImportError::Provider(e) => e.user_message(),
            ImportError::BadOutput => "The model's answer was not usable. Try again.",
        }
    }
}

fn schema() -> Value {
    let strings = json!({"type": "array", "items": {"type": "string"}});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["contact", "summary", "roles", "skills", "education"],
        "properties": {
            "contact": strings,
            "summary": strings,
            "roles": {"type": "array", "items": {
                "type": "object",
                "additionalProperties": false,
                "required": ["org", "title", "dates", "bullets"],
                "properties": {
                    "org": {"type": "string"},
                    "title": {"type": "string"},
                    "dates": {"type": "string"},
                    "bullets": strings
                }
            }},
            "skills": strings,
            "education": strings
        }
    })
}

pub fn extract_facts(
    provider: &dyn Provider,
    input: &ImportInput,
    source: Source,
    pdf_capable: bool,
) -> Result<Vec<NewFact>, ImportError> {
    let (user, pdf) = match input {
        ImportInput::Pdf(bytes) if bytes.len() > MAX_PDF_BYTES => {
            return Err(ImportError::TooLarge)
        }
        ImportInput::Pdf(bytes) if pdf_capable => {
            ("The CV is attached.".to_string(), Some(bytes.clone()))
        }
        ImportInput::Pdf(bytes) => (pdf_text(bytes)?, None),
        ImportInput::Text(t) => (t.clone(), None),
    };
    if pdf.is_none() {
        if user.trim().is_empty() {
            return Err(ImportError::NoText);
        }
        if user.chars().count() > MAX_TEXT_CHARS {
            return Err(ImportError::TooLarge);
        }
    }
    let req = ChatRequest {
        system: SYSTEM.into(),
        user,
        pdf,
        schema_name: "profile_import",
        schema: schema(),
        timeout: IMPORT_TIMEOUT,
    };
    let raw = provider.complete(&req).map_err(ImportError::Provider)?;
    parse_facts(&raw, source)
}

/// A corrupt PDF counts as having no readable text; the parser may panic on bad input.
fn pdf_text(bytes: &[u8]) -> Result<String, ImportError> {
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .ok()
        .and_then(Result::ok)
        .ok_or(ImportError::NoText)
}

fn clean(s: &str) -> String {
    s.trim().chars().take(MAX_STRING_CHARS).collect()
}

fn strings(v: &Value, key: &str) -> Result<Vec<String>, ImportError> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or(ImportError::BadOutput)?
        .iter()
        .map(|s| s.as_str().map(clean).ok_or(ImportError::BadOutput))
        .map(|r| r.map(|s| s.trim().to_string()))
        .filter(|r| !matches!(r, Ok(s) if s.is_empty()))
        .collect()
}

fn text(v: &Value, key: &str) -> Result<String, ImportError> {
    v.get(key)
        .and_then(Value::as_str)
        .map(clean)
        .ok_or(ImportError::BadOutput)
}

fn role_text(title: &str, org: &str, dates: &str) -> String {
    match dates {
        "" => format!("{title}, {org}"),
        d => format!("{title}, {org}, {d}"),
    }
}

fn parse_facts(raw: &str, source: Source) -> Result<Vec<NewFact>, ImportError> {
    let v: Value = serde_json::from_str(raw).map_err(|_| ImportError::BadOutput)?;
    let fact = |kind: FactKind, text: String| NewFact { kind, text, source };
    let mut out: Vec<NewFact> = Vec::new();
    for t in strings(&v, "contact")? {
        out.push(fact(FactKind::Contact, t));
    }
    for t in strings(&v, "summary")? {
        out.push(fact(FactKind::Summary, t));
    }
    for r in v
        .get("roles")
        .and_then(Value::as_array)
        .ok_or(ImportError::BadOutput)?
    {
        let (org, title, dates) = (text(r, "org")?, text(r, "title")?, text(r, "dates")?);
        let bullets = strings(r, "bullets")?;
        if org.is_empty() || title.is_empty() {
            continue;
        }
        let index = out.len();
        out.push(fact(
            FactKind::Role {
                org: org.clone(),
                title: title.clone(),
                dates: dates.clone(),
            },
            role_text(&title, &org, &dates),
        ));
        for b in bullets {
            out.push(fact(
                FactKind::Bullet {
                    role: pending_role(index),
                },
                b,
            ));
        }
    }
    for t in strings(&v, "skills")? {
        out.push(fact(FactKind::Skill, t));
    }
    for t in strings(&v, "education")? {
        out.push(fact(FactKind::Education, t));
    }
    out.truncate(MAX_FACTS);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::FakeProvider;

    const HELLO: &[u8] = include_bytes!("../tests/fixtures/hello.pdf");
    const BLANK: &[u8] = include_bytes!("../tests/fixtures/blank.pdf");

    fn ok(json: &str) -> FakeProvider {
        FakeProvider::new(vec![Ok(json.to_string())])
    }

    const EMPTY: &str = r#"{"contact":[],"summary":[],"roles":[],"skills":[],"education":[]}"#;

    #[test]
    fn text_input_becomes_facts() {
        let p = ok(r#"{"contact":["a@b.sg"],"summary":["Analyst"],
            "roles":[{"org":"Kopi Studio","title":"Data Analyst","dates":"2021 to 2024",
              "bullets":["Built dashboards"," Cut report time "]}],
            "skills":["SQL","Python","Excel"],"education":["BSc"]}"#);
        let facts =
            extract_facts(&p, &ImportInput::Text("cv".into()), Source::LinkedIn, false).unwrap();
        let kinds: Vec<_> = facts.iter().map(|f| f.kind.clone()).collect();
        assert_eq!(facts.len(), 9);
        assert_eq!(kinds[0], FactKind::Contact);
        assert_eq!(kinds[1], FactKind::Summary);
        assert!(matches!(&kinds[2], FactKind::Role { org, title, dates }
            if org == "Kopi Studio" && title == "Data Analyst" && dates == "2021 to 2024"));
        assert_eq!(
            kinds[3],
            FactKind::Bullet {
                role: pending_role(2)
            }
        );
        assert_eq!(
            kinds[4],
            FactKind::Bullet {
                role: pending_role(2)
            }
        );
        assert_eq!(facts[4].text, "Cut report time");
        assert_eq!(
            kinds[5..],
            [
                FactKind::Skill,
                FactKind::Skill,
                FactKind::Skill,
                FactKind::Education
            ]
        );
        assert!(facts.iter().all(|f| f.source == Source::LinkedIn));
        assert_eq!(p.requests()[0].timeout, Duration::from_secs(120));
    }

    #[test]
    fn pdf_capable_sends_pdf() {
        let p = ok(EMPTY);
        extract_facts(&p, &ImportInput::Pdf(HELLO.to_vec()), Source::Cv, true).unwrap();
        assert_eq!(p.requests()[0].pdf.as_deref(), Some(HELLO));
    }

    #[test]
    fn not_pdf_capable_sends_extracted_text() {
        let p = ok(EMPTY);
        extract_facts(&p, &ImportInput::Pdf(HELLO.to_vec()), Source::Cv, false).unwrap();
        let req = &p.requests()[0];
        assert!(req.pdf.is_none());
        assert!(req.user.contains("Hello Bay"), "{}", req.user.len());
    }

    #[test]
    fn image_only_pdf_is_no_text_without_a_call() {
        let p = FakeProvider::new(vec![]);
        let r = extract_facts(&p, &ImportInput::Pdf(BLANK.to_vec()), Source::Cv, false);
        assert_eq!(r.err(), Some(ImportError::NoText));
        assert!(p.requests().is_empty());
    }

    #[test]
    fn bad_json_is_bad_output() {
        let r = extract_facts(
            &ok("not json"),
            &ImportInput::Text("cv".into()),
            Source::Cv,
            false,
        );
        assert_eq!(r.err(), Some(ImportError::BadOutput));
    }

    #[test]
    fn missing_fields_are_bad_output() {
        for json in [
            r#"{"contact":[],"summary":[],"roles":[],"skills":[]}"#,
            r#"{"contact":[],"summary":[],"roles":[{"org":"A","title":"B"}],"skills":[],"education":[]}"#,
            r#"{"contact":"x","summary":[],"roles":[],"skills":[],"education":[]}"#,
        ] {
            let r = extract_facts(
                &ok(json),
                &ImportInput::Text("cv".into()),
                Source::Cv,
                false,
            );
            assert_eq!(r.err(), Some(ImportError::BadOutput), "{json}");
        }
    }

    #[test]
    fn role_without_org_is_dropped() {
        let p = ok(r#"{"contact":[],"summary":[],"roles":[
            {"org":" ","title":"Lead","dates":"","bullets":["orphan"]},
            {"org":"Acme","title":"Dev","dates":"","bullets":["kept"]}],
            "skills":[],"education":[]}"#);
        let facts = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false).unwrap();
        assert_eq!(facts.len(), 2);
        assert_eq!(
            facts[1].kind,
            FactKind::Bullet {
                role: pending_role(0)
            }
        );
    }

    #[test]
    fn role_text_is_title_org_dates() {
        let p = ok(r#"{"contact":[],"summary":[],"roles":[
            {"org":"Kopi Studio","title":"Data Analyst","dates":" 2021 to 2024 ","bullets":[]},
            {"org":"Kopi Studio","title":"Data Analyst","dates":"  ","bullets":[]}],
            "skills":[],"education":[]}"#);
        let facts = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false).unwrap();
        assert_eq!(facts[0].text, "Data Analyst, Kopi Studio, 2021 to 2024");
        assert_eq!(facts[1].text, "Data Analyst, Kopi Studio");
    }

    #[test]
    fn dropped_role_keeps_bullet_offset() {
        let p = ok(r#"{"contact":["a@b.sg"],"summary":[],"roles":[
            {"org":"","title":"Lead","dates":"","bullets":["orphan"]},
            {"org":"Acme","title":"Dev","dates":"","bullets":["kept"]}],
            "skills":[],"education":[]}"#);
        let facts = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false).unwrap();
        assert_eq!(facts.len(), 3);
        assert_eq!(
            facts[2].kind,
            FactKind::Bullet {
                role: pending_role(1)
            }
        );
    }

    #[test]
    fn long_strings_are_capped_and_empties_dropped() {
        let long = "x".repeat(900);
        let p = ok(&format!(
            r#"{{"contact":[],"summary":["{long}","  "],"roles":[],"skills":[],"education":[]}}"#
        ));
        let facts = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false).unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].text.chars().count(), 500);
    }

    #[test]
    fn fact_count_is_capped() {
        let skills = vec!["\"s\""; 250].join(",");
        let p = ok(&format!(
            r#"{{"contact":[],"summary":[],"roles":[],"skills":[{skills}],"education":[]}}"#
        ));
        let facts = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false).unwrap();
        assert_eq!(facts.len(), 200);
    }

    #[test]
    fn oversized_input_is_too_large() {
        let p = FakeProvider::new(vec![]);
        let big_text = ImportInput::Text("a".repeat(MAX_TEXT_CHARS + 1));
        let big_pdf = ImportInput::Pdf(vec![0; MAX_PDF_BYTES + 1]);
        for input in [&big_text, &big_pdf] {
            let r = extract_facts(&p, input, Source::Cv, true);
            assert_eq!(r.err(), Some(ImportError::TooLarge));
        }
        assert!(p.requests().is_empty());
    }

    #[test]
    fn provider_error_passes_through() {
        let p = FakeProvider::new(vec![Err(ProviderError::Timeout)]);
        let r = extract_facts(&p, &ImportInput::Text("cv".into()), Source::Cv, false);
        assert_eq!(r.err(), Some(ImportError::Provider(ProviderError::Timeout)));
    }
}
