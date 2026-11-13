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
    assert_eq!(saved.text, "Airflow: Scheduled nightly DAGs");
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
