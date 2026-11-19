//! Debug builds only: `CAREER_ISLAND_FAKE_PROVIDER=1` answers the CVs page with canned, made-up
//! replies
//! so the page can be tried without a key or a real call. Release builds have no such path.

use career_agent::provider::FakeProvider;
use career_core::profile::Fact;

#[cfg(debug_assertions)]
pub(super) fn enabled() -> bool {
    std::env::var("CAREER_ISLAND_FAKE_PROVIDER").as_deref() == Ok("1")
}

#[cfg(not(debug_assertions))]
pub(super) fn enabled() -> bool {
    false
}

/// Two replies (tailor, then verifier) built from the facts in hand, so the ids are real.
#[cfg(debug_assertions)]
pub(super) fn provider(facts: &[Fact]) -> Option<FakeProvider> {
    use career_core::profile::FactKind;
    use serde_json::json;
    if !enabled() {
        return None;
    }
    let first = |pick: fn(&FactKind) -> bool| facts.iter().filter(move |f| pick(&f.kind));
    let line = |f: &Fact, text: &str| json!({ "text": text, "fact_ids": [f.id] });
    let covered = |ask: &str| -> Vec<i64> {
        let ask = ask.to_lowercase();
        facts
            .iter()
            .filter(|f| matches!(f.kind, FactKind::Skill | FactKind::Told))
            .filter(|f| f.text.to_lowercase().starts_with(&ask))
            .map(|f| f.id)
            .collect()
    };
    let requirements: Vec<_> = ["SQL", "Looker", "A/B testing"]
        .iter()
        .map(|ask| json!({ "text": ask, "fact_ids": covered(ask) }))
        .collect();
    let summary: Vec<_> = first(|k| *k == FactKind::Summary)
        .map(|f| line(f, "Analyst who turns messy product data into decisions."))
        .collect();
    let bullets: Vec<_> = first(|k| matches!(k, FactKind::Bullet { .. })).collect();
    let mut experience: Vec<_> = first(|k| matches!(k, FactKind::Role { .. }))
        .map(|f| line(f, &f.text))
        .collect();
    experience.extend(bullets.iter().rev().map(|f| line(f, &f.text)));
    // A made-up claim the "never invent" check must remove.
    experience.extend(
        bullets
            .first()
            .map(|f| line(f, "Lifted conversion by 45%.")),
    );
    let skills: Vec<_> = first(|k| matches!(k, FactKind::Skill | FactKind::Told))
        .map(|f| line(f, &f.text))
        .collect();
    let tailored = json!({
        "company": "Example Co",
        "role": "Product Analyst",
        "requirements": requirements,
        "summary": summary,
        "sections": [
            { "heading": "Experience", "lines": experience },
            { "heading": "Skills", "lines": skills },
        ],
    });
    let verified = json!({ "unsupported": [] });
    Some(FakeProvider::new(vec![
        Ok(tailored.to_string()),
        Ok(verified.to_string()),
    ]))
}

#[cfg(not(debug_assertions))]
pub(super) fn provider(_facts: &[Fact]) -> Option<FakeProvider> {
    None
}
