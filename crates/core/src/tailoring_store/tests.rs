use super::*;
use crate::profile::{FactKind, Source};
use crate::tailored::{open_gaps, CvLine, CvSection, RemovedReason};

fn reqs() -> Vec<Requirement> {
    vec![
        Requirement {
            text: "Airflow".into(),
            covered_by: vec![],
        },
        Requirement {
            text: "Kubernetes".into(),
            covered_by: vec![],
        },
    ]
}

fn new_tailoring(s: &Store, now: i64) -> Tailoring {
    s.insert_tailoring("Kopi Studio", "Analyst", "We want dbt.", &reqs(), now)
        .unwrap()
}

#[test]
fn tailoring_round_trip_and_not_in_applications() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    assert_eq!(t.cv, None);
    assert!(t.removed.is_empty() && t.skipped.is_empty());
    assert_eq!(s.tailoring(t.id).unwrap(), t);
    assert!(s.list().unwrap().is_empty());

    let updated = Tailoring {
        cv: Some(TailoredCv {
            summary: vec![CvLine {
                text: "Analyst".into(),
                fact_ids: vec![1],
            }],
            sections: vec![CvSection {
                heading: "Skills".into(),
                lines: vec![],
            }],
        }),
        removed: vec![RemovedLine {
            text: "x".into(),
            reason: RemovedReason::Number("45%".into()),
        }],
        skipped: vec!["Go".into()],
        ..t.clone()
    };
    s.update_tailoring(&updated).unwrap();
    assert_eq!(s.tailoring(t.id).unwrap(), updated);
    assert!(s.list().unwrap().is_empty());

    s.delete_tailoring(t.id).unwrap();
    assert_eq!(s.tailoring(t.id), Err(StoreError::NotFound(t.id)));
    assert_eq!(s.delete_tailoring(t.id), Err(StoreError::NotFound(t.id)));
    assert_eq!(s.update_tailoring(&t), Err(StoreError::NotFound(t.id)));
}

#[test]
fn tailorings_are_newest_first() {
    let s = Store::open_in_memory().unwrap();
    let a = new_tailoring(&s, 100);
    let b = new_tailoring(&s, 200);
    let c = new_tailoring(&s, 200);
    let ids: Vec<i64> = s.tailorings().unwrap().iter().map(|t| t.id).collect();
    assert_eq!(ids, vec![c.id, b.id, a.id]);
}

#[test]
fn gap_yes_saves_told_fact_and_is_not_asked_again() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    let blank = answer_gap(&s, t.id, "Airflow", &GapAnswer::Yes("   ".into())).unwrap();
    assert_eq!(blank, None);
    assert!(s.facts().unwrap().is_empty());

    let detail = GapAnswer::Yes("  Scheduled nightly DAGs ".into());
    let saved = answer_gap(&s, t.id, "Airflow", &detail).unwrap().unwrap();
    assert_eq!(saved.kind, FactKind::Told);
    assert_eq!(saved.text, "Scheduled nightly DAGs");
    assert_eq!(saved.answers.as_deref(), Some("Airflow"));
    assert_eq!(saved.source, Source::User);
    let open = open_gaps(&reqs(), &s.facts().unwrap(), &[]);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].text, "Kubernetes");
}

#[test]
fn gap_yes_twice_does_not_duplicate() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    let detail = GapAnswer::Yes("Scheduled nightly DAGs".into());
    let first = answer_gap(&s, t.id, "Airflow", &detail).unwrap().unwrap();
    let second = answer_gap(&s, t.id, "Airflow", &detail).unwrap().unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(s.facts().unwrap().len(), 1);
}

#[test]
fn gap_no_saves_not_true() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    let saved = answer_gap(&s, t.id, "Kubernetes", &GapAnswer::No)
        .unwrap()
        .unwrap();
    assert_eq!(saved.kind, FactKind::NotTrue);
    assert_eq!(saved.text, "Kubernetes");
    let open = open_gaps(&reqs(), &s.facts().unwrap(), &[]);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].text, "Airflow");
}

#[test]
fn gap_skip_is_per_tailoring() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    let other = new_tailoring(&s, 200);
    assert_eq!(answer_gap(&s, t.id, "Airflow", &GapAnswer::Skip), Ok(None));
    assert!(s.facts().unwrap().is_empty());
    assert_eq!(
        s.tailoring(t.id).unwrap().skipped,
        vec!["Airflow".to_string()]
    );
    assert!(s.tailoring(other.id).unwrap().skipped.is_empty());

    let facts = s.facts().unwrap();
    let here = open_gaps(&reqs(), &facts, &s.tailoring(t.id).unwrap().skipped);
    let there = open_gaps(&reqs(), &facts, &s.tailoring(other.id).unwrap().skipped);
    assert_eq!(here.len(), 1);
    assert_eq!(there.len(), 2);
    assert_eq!(
        answer_gap(&s, 999, "Airflow", &GapAnswer::Skip),
        Err(StoreError::NotFound(999))
    );
}

fn req(text: &str) -> Requirement {
    Requirement {
        text: text.into(),
        covered_by: vec![],
    }
}

#[test]
fn yes_answer_requirement_text_is_not_citable() {
    let s = Store::open_in_memory().unwrap();
    let reqs = [req("5+ years of Kubernetes at Google")];
    let t = s.insert_tailoring("G", "SRE", "post", &reqs, 1).unwrap();
    let told = answer_gap(
        &s,
        t.id,
        &reqs[0].text,
        &GapAnswer::Yes("used it a bit".into()),
    )
    .unwrap()
    .unwrap();
    let cv = TailoredCv {
        summary: vec![CvLine {
            text: "5+ years of Kubernetes at Google".into(),
            fact_ids: vec![told.id],
        }],
        sections: vec![],
    };
    let (kept, removed) = crate::tailored::check_cv(&cv, &s.facts().unwrap(), &reqs);
    assert!(kept.summary.is_empty());
    assert_eq!(removed.len(), 1);
}

#[test]
fn yes_answer_still_closes_the_gap() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    answer_gap(
        &s,
        t.id,
        "Kubernetes",
        &GapAnswer::Yes("2 years at Acme".into()),
    )
    .unwrap();
    let facts = s.facts().unwrap();
    let open = open_gaps(&reqs(), &facts, &[]);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].text, "Airflow");
    // Another post words it differently.
    let reworded = [req("Hands-on Kubernetes experience")];
    assert!(open_gaps(&reworded, &facts, &[]).is_empty());
}

#[test]
fn same_detail_for_two_requirements_is_two_answers() {
    let s = Store::open_in_memory().unwrap();
    let t = new_tailoring(&s, 100);
    let detail = GapAnswer::Yes("2 years at Acme".into());
    let a = answer_gap(&s, t.id, "Airflow", &detail).unwrap().unwrap();
    let k = answer_gap(&s, t.id, "Kubernetes", &detail)
        .unwrap()
        .unwrap();
    assert_ne!(a.id, k.id);
    assert!(open_gaps(&reqs(), &s.facts().unwrap(), &[]).is_empty());
}

#[test]
fn saved_cv_recheck_drops_deleted_fact_lines() {
    let s = Store::open_in_memory().unwrap();
    let skill = |text: &str| crate::profile::NewFact {
        kind: FactKind::Skill,
        text: text.into(),
        source: Source::Cv,
    };
    let sql = s.insert_fact(&skill("SQL"), false).unwrap();
    let dbt = s.insert_fact(&skill("dbt"), false).unwrap();
    let line = |text: &str, id| CvLine {
        text: text.into(),
        fact_ids: vec![id],
    };
    let earlier = RemovedLine {
        text: "Go".into(),
        reason: RemovedReason::NoFacts,
    };
    let t = Tailoring {
        cv: Some(TailoredCv {
            summary: vec![],
            sections: vec![CvSection {
                heading: "Skills".into(),
                lines: vec![line("SQL", sql.id), line("dbt", dbt.id)],
            }],
        }),
        removed: vec![earlier.clone()],
        ..new_tailoring(&s, 1)
    };
    let (same, removed) = recheck(&t, &s.facts().unwrap()).unwrap();
    assert_eq!(Some(same), t.cv);
    assert_eq!(removed, vec![earlier.clone()]);

    s.delete_fact(sql.id).unwrap();
    let (kept, removed) = recheck(&t, &s.facts().unwrap()).unwrap();
    assert_eq!(kept.sections[0].lines, vec![line("dbt", dbt.id)]);
    let gone = RemovedLine {
        text: "SQL".into(),
        reason: RemovedReason::Outdated,
    };
    assert_eq!(removed, vec![earlier, gone]);
    assert_eq!(recheck(&new_tailoring(&s, 2), &[]), None);
}
