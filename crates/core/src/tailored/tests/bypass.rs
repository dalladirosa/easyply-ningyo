//! Bypasses found in review (fix round 1).

use super::*;

/// Reasons for each line checked alone against `facts` and `reqs`.
fn reasons_each(
    facts: &[Fact],
    reqs: &[Requirement],
    cases: &[(&str, &[FactId])],
) -> Vec<Vec<RemovedReason>> {
    cases
        .iter()
        .map(|(text, ids)| reasons(&check_cv(&cv(vec![line(text, ids)]), facts, reqs).1))
        .collect()
}

fn name(t: &str) -> Vec<RemovedReason> {
    vec![RemovedReason::Name(t.into())]
}

fn number(t: &str) -> Vec<RemovedReason> {
    vec![RemovedReason::Number(t.into())]
}

#[test]
fn one_word_skill_line_is_checked() {
    let facts = [fact(1, FactKind::Skill, "SQL")];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Kubernetes", &[1]),
            ("Kubernetes-certified analyst", &[1]),
            ("Kubernetes and SQL", &[1]),
            ("SQL", &[1]),
        ],
    );
    assert_eq!(
        got,
        vec![
            name("kubernetes"),
            name("kubernetes certified"),
            name("kubernetes"),
            vec![]
        ]
    );
}

#[test]
fn lead_verb_first_word_is_ok() {
    let facts = [fact(1, FactKind::Told, "SQL reporting for finance")];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Led SQL reporting for finance", &[1]),
            ("Managed SQL reporting", &[1]),
            ("The SQL reporting for finance", &[1]),
            ("Owned SQL reporting", &[1]),
            ("Seasoned SQL reporting", &[1]),
        ],
    );
    assert_eq!(got, vec![vec![], vec![], vec![], vec![], name("seasoned")]);
}

#[test]
fn c_sharp_does_not_support_c_plus_plus() {
    let facts = [fact(1, FactKind::Skill, "C#")];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Wrote C# services", &[1]),
            ("Wrote C++ services", &[1]),
            ("Wrote C services", &[1]),
        ],
    );
    assert_eq!(got, vec![vec![], name("c++"), name("c")]);
}

#[test]
fn spelled_number_is_removed() {
    let facts = [
        fact(1, FactKind::Told, "Cut report time by 30%"),
        fact(2, FactKind::Skill, "SQL"),
    ];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Cut report time by forty-five percent", &[1]),
            ("Used SQL for ten years", &[2]),
            ("Cut report time by 30%", &[1]),
        ],
    );
    assert_eq!(got, vec![number("forty"), number("ten"), vec![]]);
}

#[test]
fn tripled_is_removed() {
    let facts = [fact(1, FactKind::Told, "Grew weekly signups")];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Tripled weekly signups", &[1]),
            ("Grew weekly signups, doubled", &[1]),
            ("Grew weekly signups", &[1]),
        ],
    );
    assert_eq!(got, vec![number("Tripled"), number("doubled"), vec![]]);
}

#[test]
fn not_true_answers_reworded_requirement() {
    let facts = [fact(1, FactKind::NotTrue, "Experience with Kubernetes")];
    let reqs: Vec<Requirement> = ["Kubernetes in production", "Terraform"]
        .iter()
        .map(|t| Requirement {
            text: t.to_string(),
            covered_by: vec![],
        })
        .collect();
    let open = open_gaps(&reqs, &facts, &[]);
    let texts: Vec<&str> = open.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, vec!["Terraform"]);
}

#[test]
fn not_true_phrase_blocks_lowercase_line() {
    let facts = [
        fact(1, FactKind::Told, "Built dashboards in Looker"),
        fact(2, FactKind::NotTrue, "Experience with Kubernetes operators"),
    ];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("built dashboards in looker with kubernetes operators", &[1]),
            ("built dashboards in looker", &[1]),
        ],
    );
    assert_eq!(got, vec![vec![RemovedReason::NotTrueFact(2)], vec![]]);
}

#[test]
fn requirement_word_not_in_cited_facts_is_removed() {
    let facts = [fact(1, FactKind::Told, "Built dashboards in Looker")];
    let reqs = [Requirement {
        text: "Experience with Terraform".into(),
        covered_by: vec![],
    }];
    let got = reasons_each(
        &facts,
        &reqs,
        &[
            ("built dashboards in looker and terraform", &[1]),
            ("built dashboards in looker with experience", &[1]),
        ],
    );
    assert_eq!(got, vec![name("terraform"), vec![]]);
}

#[test]
fn function_words_in_requirements_do_not_remove_lines() {
    let facts = [fact(
        1,
        FactKind::Told,
        "Built Looker dashboards used by the sales team",
    )];
    let reqs: Vec<Requirement> = [
        "Ability to build dashboards",
        "You will work with stakeholders to turn data into insights",
    ]
    .iter()
    .map(|t| Requirement {
        text: t.to_string(),
        covered_by: vec![],
    })
    .collect();
    let got = reasons_each(
        &facts,
        &reqs,
        &[("Built Looker dashboards to track sales pipeline", &[1])],
    );
    assert_eq!(got, vec![vec![]]);
}

#[test]
fn summary_adjective_first_word_is_ok() {
    let facts = [fact(1, FactKind::Summary, "Data analyst working in SQL")];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Senior data analyst working in SQL", &[1]),
            ("Results-driven data analyst working in SQL", &[1]),
            ("Seasoned data analyst working in SQL", &[1]),
        ],
    );
    assert_eq!(got, vec![vec![], vec![], name("seasoned")]);
}

#[test]
fn plural_number_words_are_removed() {
    let facts = [fact(
        1,
        FactKind::Told,
        "Built a dashboard used by the sales team",
    )];
    let got = reasons_each(
        &facts,
        &[],
        &[
            ("Built a dashboard used by millions of users", &[1]),
            ("Built a dashboard used by the sales team, halved", &[1]),
            ("Built a dashboard used by the sales team tenfold", &[1]),
        ],
    );
    assert_eq!(
        got,
        vec![number("millions"), number("halved"), number("tenfold")]
    );
}

#[test]
fn one_of_the_is_ok() {
    let facts = [fact(1, FactKind::Told, "Built the main sales dashboard")];
    let got = reasons_each(
        &facts,
        &[],
        &[("Built one of the main sales dashboards", &[1])],
    );
    assert_eq!(got, vec![vec![]]);
}
