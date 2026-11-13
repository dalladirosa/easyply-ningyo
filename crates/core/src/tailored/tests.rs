use super::*;
use crate::profile::{Fact, FactKind, Source};

fn fact(id: FactId, kind: FactKind, text: &str) -> Fact {
    Fact {
        id,
        kind,
        text: text.into(),
        source: Source::Cv,
        user_owned: false,
        differs: false,
        answers: None,
    }
}

fn line(text: &str, ids: &[FactId]) -> CvLine {
    CvLine {
        text: text.into(),
        fact_ids: ids.to_vec(),
    }
}

fn cv(lines: Vec<CvLine>) -> TailoredCv {
    TailoredCv {
        summary: vec![],
        sections: vec![CvSection {
            heading: "Experience".into(),
            lines,
        }],
    }
}

fn kept(cv: &TailoredCv) -> Vec<String> {
    cv.sections
        .iter()
        .flat_map(|s| s.lines.iter().map(|l| l.text.clone()))
        .collect()
}

fn reasons(removed: &[RemovedLine]) -> Vec<RemovedReason> {
    removed.iter().map(|r| r.reason.clone()).collect()
}

fn role(id: FactId) -> Fact {
    fact(
        id,
        FactKind::Role {
            org: "Kopi Studio".into(),
            title: "Data Analyst".into(),
            dates: "2021 to 2024".into(),
        },
        "Data Analyst, Kopi Studio",
    )
}

#[test]
fn line_without_facts_is_removed() {
    let facts = [fact(1, FactKind::Skill, "SQL")];
    let (out, removed) = check_cv(&cv(vec![line("Wrote SQL", &[])]), &facts, &[]);
    assert!(out.sections.is_empty());
    assert_eq!(reasons(&removed), vec![RemovedReason::NoFacts]);
    assert_eq!(removed[0].text, "Wrote SQL");
}

#[test]
fn unknown_id_is_removed() {
    let facts = [fact(1, FactKind::Skill, "SQL")];
    let (_, removed) = check_cv(&cv(vec![line("SQL", &[1, 9])]), &facts, &[]);
    assert_eq!(reasons(&removed), vec![RemovedReason::UnknownFact(9)]);
}

#[test]
fn invented_number_is_removed() {
    let facts = [fact(1, FactKind::Told, "Cut report time by 30%")];
    let input = cv(vec![
        line("Cut report time by 45%", &[1]),
        line("Cut report time by 30%", &[1]),
    ]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert_eq!(kept(&out), vec!["Cut report time by 30%"]);
    assert_eq!(reasons(&removed), vec![RemovedReason::Number("45%".into())]);
}

#[test]
fn injected_tool_is_removed() {
    let facts = [fact(1, FactKind::Told, "Built dashboards in Looker")];
    let input = cv(vec![
        line("Built dashboards in Looker and Kubernetes", &[1]),
        line("Built dashboards in Looker.", &[1]),
    ]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert_eq!(kept(&out), vec!["Built dashboards in Looker."]);
    assert_eq!(
        reasons(&removed),
        vec![RemovedReason::Name("kubernetes".into())]
    );
}

#[test]
fn known_skill_not_cited_is_removed() {
    let facts = [
        fact(1, FactKind::Told, "Built dashboards in Looker"),
        fact(2, FactKind::Skill, "Tableau"),
    ];
    let input = cv(vec![
        line("Built dashboards in Looker and tableau", &[1]),
        line("Built dashboards in Looker and tableau", &[1, 2]),
    ]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert_eq!(kept(&out), vec!["Built dashboards in Looker and tableau"]);
    assert_eq!(
        reasons(&removed),
        vec![RemovedReason::Name("tableau".into())]
    );
}

#[test]
fn not_true_fact_blocks_line() {
    let facts = [
        fact(1, FactKind::Told, "Ran kubernetes clusters"),
        fact(2, FactKind::NotTrue, "Kubernetes"),
    ];
    let input = cv(vec![
        line("Ran kubernetes clusters", &[1]),
        line("Cited the negative fact", &[2]),
    ]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert!(out.sections.is_empty());
    assert_eq!(
        reasons(&removed),
        vec![RemovedReason::NotTrueFact(2), RemovedReason::NotTrueFact(2)]
    );
}

#[test]
fn bullet_line_may_name_its_role_org() {
    let facts = [
        role(1),
        fact(
            2,
            FactKind::Bullet { role: 1 },
            "Built dashboards in Looker",
        ),
    ];
    let input = cv(vec![
        line("Built Looker dashboards at Kopi Studio, 2021", &[2]),
        line("Built Looker dashboards at Acme", &[2]),
    ]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert_eq!(
        kept(&out),
        vec!["Built Looker dashboards at Kopi Studio, 2021"]
    );
    assert_eq!(reasons(&removed), vec![RemovedReason::Name("acme".into())]);
}

#[test]
fn name_token_rules() {
    let facts = [fact(1, FactKind::Told, "Built dashboards in Looker")];
    for (text, token) in [
        ("Built Looker's dashboards", None),
        ("Built Looker, dashboards", None),
        ("Built dashboards in Looker", None),
        ("dbtCloud dashboards in Looker", Some("dbtcloud")),
        ("built node.js dashboards in Looker", Some("node js")),
        ("Built ci/cd dashboards in Looker", Some("ci cd")),
    ] {
        let (_, removed) = check_cv(&cv(vec![line(text, &[1])]), &facts, &[]);
        let want: Vec<RemovedReason> = token
            .map(|t| RemovedReason::Name(t.into()))
            .into_iter()
            .collect();
        assert_eq!(reasons(&removed), want, "{text}");
    }
}

#[test]
fn reworded_line_with_same_names_stays_and_is_marked_reworded() {
    let facts = [fact(1, FactKind::Told, "Built dashboards in Looker")];
    let input = cv(vec![line("Looker dashboards, built end to end", &[1])]);
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert!(removed.is_empty());
    assert_eq!(
        line_changes(&out, &facts),
        vec![vec![], vec![LineChange::Reworded]]
    );
}

#[test]
fn moved_line_is_marked_moved() {
    let facts = [
        role(1),
        fact(
            2,
            FactKind::Bullet { role: 1 },
            "Built dashboards in Looker",
        ),
        fact(3, FactKind::Bullet { role: 1 }, "Wrote SQL reports"),
    ];
    let input = TailoredCv {
        summary: vec![],
        sections: vec![CvSection {
            heading: "Experience".into(),
            lines: vec![
                line("Data Analyst, Kopi Studio", &[1]),
                line("Wrote SQL reports", &[3]),
                line("Built dashboards in Looker", &[2]),
            ],
        }],
    };
    assert_eq!(
        line_changes(&input, &facts),
        vec![
            vec![],
            vec![LineChange::Same, LineChange::Moved, LineChange::Moved]
        ]
    );
}

#[test]
fn empty_section_is_dropped() {
    let facts = [fact(1, FactKind::Skill, "SQL")];
    let input = TailoredCv {
        summary: vec![line("Invented", &[])],
        sections: vec![
            CvSection {
                heading: "Skills".into(),
                lines: vec![line("SQL", &[1])],
            },
            CvSection {
                heading: "Awards".into(),
                lines: vec![line("Award", &[])],
            },
        ],
    };
    let (out, removed) = check_cv(&input, &facts, &[]);
    assert!(out.summary.is_empty());
    assert_eq!(out.sections.len(), 1);
    assert_eq!(out.sections[0].heading, "Skills");
    assert_eq!(removed.len(), 2);
}

#[test]
fn remove_lines_marks_verifier() {
    let input = cv(vec![line("A", &[1]), line("B", &[1])]);
    let (out, removed) = remove_lines(&input, &["B".to_string()]);
    assert_eq!(kept(&out), vec!["A"]);
    assert_eq!(reasons(&removed), vec![RemovedReason::Verifier]);
}

#[test]
fn requirement_gap_ignores_unknown_ids() {
    let facts = [fact(1, FactKind::Skill, "SQL")];
    let req = |ids: &[FactId]| Requirement {
        text: "SQL".into(),
        covered_by: ids.to_vec(),
    };
    assert!(req(&[]).is_gap(&facts));
    assert!(req(&[7]).is_gap(&facts));
    assert!(!req(&[1, 7]).is_gap(&facts));
}

#[test]
fn open_gaps_skips_answered_and_skipped() {
    let facts = [
        fact(1, FactKind::Told, "Used dbt daily for two years"),
        fact(2, FactKind::NotTrue, "Kubernetes"),
    ];
    let reqs: Vec<Requirement> = ["dbt", "Kubernetes", "Airflow", "Go"]
        .iter()
        .map(|t| Requirement {
            text: t.to_string(),
            covered_by: vec![],
        })
        .collect();
    let open = open_gaps(&reqs, &facts, &["Go".to_string()]);
    let texts: Vec<&str> = open.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, vec!["Airflow"]);
}

mod bypass;

/// Role 1 at Kopi Studio with bullet 3; role 2 at Acme with bullet 4.
fn two_jobs() -> Vec<Fact> {
    let acme = FactKind::Role {
        org: "Acme".into(),
        title: "Data Analyst".into(),
        dates: "2019 to 2021".into(),
    };
    vec![
        role(1),
        fact(2, acme, "Data Analyst, Acme"),
        fact(
            3,
            FactKind::Bullet { role: 1 },
            "Built weekly sales dashboards",
        ),
        fact(4, FactKind::Bullet { role: 2 }, "Cleaned the billing data"),
    ]
}

#[test]
fn bullet_under_wrong_role_is_removed() {
    let input = cv(vec![
        line("Data Analyst, Acme", &[2]),
        line("Built weekly sales dashboards", &[3]),
        line("Cleaned the billing data", &[4]),
    ]);
    let (out, removed) = check_cv(&input, &two_jobs(), &[]);
    assert_eq!(
        kept(&out),
        vec!["Data Analyst, Acme", "Cleaned the billing data"]
    );
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].text, "Built weekly sales dashboards");
    assert_eq!(reasons(&removed), vec![RemovedReason::Misplaced]);
}

#[test]
fn bullet_after_its_role_is_kept() {
    let input = cv(vec![
        line("Data Analyst, Kopi Studio", &[1]),
        line("Built weekly sales dashboards", &[3]),
        line("Data Analyst, Acme", &[2]),
        line("Cleaned the billing data", &[4]),
    ]);
    let (out, removed) = check_cv(&input, &two_jobs(), &[]);
    assert_eq!(kept(&out).len(), 4);
    assert!(removed.is_empty());
}

#[test]
fn bullets_without_any_role_lines_are_kept() {
    let input = cv(vec![
        line("Built weekly sales dashboards", &[3]),
        line("Cleaned the billing data", &[4]),
    ]);
    let (out, removed) = check_cv(&input, &two_jobs(), &[]);
    assert_eq!(kept(&out).len(), 2);
    assert!(removed.is_empty());
}

#[test]
fn removed_role_line_takes_its_bullets() {
    let input = cv(vec![
        line("Data Analyst, Acme", &[2]),
        line("Cleaned the billing data", &[4]),
        line("Data Analyst, Kopi Studio, 2015", &[1]),
        line("Built weekly sales dashboards", &[3]),
    ]);
    let (out, removed) = check_cv(&input, &two_jobs(), &[]);
    assert_eq!(
        kept(&out),
        vec!["Data Analyst, Acme", "Cleaned the billing data"]
    );
    assert_eq!(
        reasons(&removed),
        vec![
            RemovedReason::Number("2015".into()),
            RemovedReason::Misplaced
        ]
    );
    // Every role line failing does not make its bullets exempt.
    let (out, _) = check_cv(&cv(input.sections[0].lines[2..].to_vec()), &two_jobs(), &[]);
    assert!(out.sections.is_empty());
}
