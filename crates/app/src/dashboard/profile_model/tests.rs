use super::*;
use career_core::profile::NewFact;
use career_core::reimport::Conflict;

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

fn role(id: FactId, org: &str) -> Fact {
    let kind = FactKind::Role {
        org: org.into(),
        title: "Analyst".into(),
        dates: "2021 to 2024".into(),
    };
    fact(id, kind, "r")
}

fn nf(text: &str) -> NewFact {
    NewFact {
        kind: FactKind::Skill,
        text: text.into(),
        source: Source::Cv,
    }
}

fn review() -> ImportReview {
    ImportReview {
        source: Source::Cv,
        added: vec![nf("SQL"), nf("dbt"), nf("Go")],
        updated: vec![],
        conflicts: vec![Conflict {
            existing: 1,
            incoming: nf("Rust"),
        }],
        gone: vec![2],
        kept_user: vec![1, 2],
        unchanged: 4,
    }
}

#[test]
fn sections_come_in_page_order_and_skip_empty_ones() {
    let facts = vec![
        fact(5, FactKind::Skill, "SQL"),
        fact(1, FactKind::Summary, "Analyst"),
        fact(6, FactKind::Education, "BSc"),
    ];
    let titles: Vec<_> = profile_sections(&facts, &[])
        .iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Summary", "Skills", "Education"]);
    assert!(profile_sections(&[], &[]).is_empty());
}

#[test]
fn bullets_sit_under_their_role() {
    let facts = vec![
        role(1, "Kopi"),
        role(2, "Bluebird"),
        fact(3, FactKind::Bullet { role: 2 }, "second role bullet"),
        fact(4, FactKind::Bullet { role: 1 }, "first role bullet"),
    ];
    let s = &profile_sections(&facts, &[])[0];
    assert_eq!(s.title, "Experience");
    let rows: Vec<_> = s.rows.iter().map(|r| (r.kind, r.text.as_str())).collect();
    assert_eq!(
        rows,
        [
            (RowKind::Role, "Analyst \u{b7} Kopi \u{b7} 2021 to 2024"),
            (RowKind::Bullet, "first role bullet"),
            (RowKind::Role, "Analyst \u{b7} Bluebird \u{b7} 2021 to 2024"),
            (RowKind::Bullet, "second role bullet"),
        ]
    );
    assert!(s.rows[0].editable() && s.rows[1].editable());
}

#[test]
fn told_user_holds_told_not_true_and_answers() {
    let mut conflicting = fact(2, FactKind::Told, "Used Tableau");
    conflicting.differs = true;
    let facts = vec![fact(1, FactKind::NotTrue, "I know Java"), conflicting];
    let answers = vec![("salary".to_string(), "15 jt".to_string())];
    let s = &profile_sections(&facts, &answers)[0];
    assert_eq!(s.title, "Things you told Career Island");
    assert_eq!(s.rows[0].text, "Not true: I know Java");
    assert!(s.rows[1].differs);
    assert_eq!(s.rows[2].text, "salary: 15 jt");
    assert_eq!((s.rows[2].id, s.rows[2].editable()), (None, false));
}

#[test]
fn review_summary_counts_each_kind() {
    assert_eq!(
        review_summary(&review()),
        ["3 added", "1 conflict", "1 removed", "2 kept (your edits)"]
    );
    let one = ImportReview {
        added: vec![nf("x")],
        conflicts: vec![],
        gone: vec![],
        kept_user: vec![1],
        ..review()
    };
    assert_eq!(review_summary(&one), ["1 added", "1 kept (your edit)"]);
    let none = ImportReview {
        added: vec![],
        conflicts: vec![],
        gone: vec![],
        kept_user: vec![],
        ..review()
    };
    assert!(review_summary(&none).is_empty());
}

#[test]
fn review_lists_name_the_items() {
    let facts = vec![
        fact(2, FactKind::Skill, "Excel"),
        fact(1, FactKind::Skill, "R"),
    ];
    let lists = review_lists(&review(), &facts);
    assert_eq!(lists[0].items, ["SQL", "dbt", "Go"]);
    assert_eq!(lists[1].items, ["Rust"]);
    assert_eq!(lists[2].items, ["Excel"]);
    assert_eq!(lists[3].items, ["R", "Excel"]);
}

#[test]
fn consent_is_needed_until_given() {
    let s = Settings::default();
    assert!(import_needs_consent_first(&s));
    let given = Settings {
        import_consent: true,
        ..s
    };
    assert!(!import_needs_consent_first(&given));
}

#[test]
fn only_pdf_paths_are_accepted() {
    for ok in ["/a/cv.pdf", "/a/CV.PDF", "x.Pdf"] {
        assert!(is_pdf_path(Path::new(ok)), "{ok}");
    }
    for bad in ["/a/cv.docx", "/a/pdf", "/a/cv.pdf.exe", ""] {
        assert!(!is_pdf_path(Path::new(bad)), "{bad}");
    }
}

#[test]
fn read_pdf_refuses_wrong_type_and_big_files_without_reading() {
    let dir = std::env::temp_dir().join(format!("ci-profile-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.pdf");
    std::fs::write(&small, b"%PDF-1.4").unwrap();
    assert_eq!(read_pdf(&small).unwrap(), b"%PDF-1.4");
    // A sparse file: the size is over the limit but nothing is stored.
    let big = dir.join("big.pdf");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_PDF_BYTES as u64 + 1)
        .unwrap();
    assert!(read_pdf(&big).unwrap_err().contains("too big"));
    let other = dir.join("cv.txt");
    std::fs::write(&other, b"x").unwrap();
    assert!(read_pdf(&other).is_err());
    let missing = read_pdf(&dir.join("none.pdf")).unwrap_err();
    assert!(!missing.contains("none.pdf"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn role_delete_prompt_counts_bullets() {
    let facts = vec![
        role(1, "A"),
        fact(2, FactKind::Bullet { role: 1 }, "x"),
        fact(3, FactKind::Bullet { role: 1 }, "y"),
        fact(4, FactKind::Bullet { role: 9 }, "z"),
        fact(5, FactKind::Skill, "SQL"),
    ];
    assert_eq!(
        delete_prompt(&facts, 1),
        "Delete this? This also removes its 2 bullets."
    );
    assert_eq!(delete_prompt(&facts, 5), "Delete this?");
    assert_eq!(
        delete_prompt(&facts[..2], 1),
        "Delete this? This also removes its 1 bullet."
    );
}

#[test]
fn told_answer_shows_the_requirement_it_answers() {
    let answer = Fact {
        answers: Some("Airflow".into()),
        ..fact(1, FactKind::Told, "Scheduled nightly DAGs")
    };
    let old = fact(2, FactKind::Told, "Used Tableau");
    let s = &profile_sections(&[answer, old], &[])[0];
    assert_eq!(s.rows[0].text, "Scheduled nightly DAGs (answers: Airflow)");
    assert_eq!(s.rows[1].text, "Used Tableau");
}

#[test]
fn consent_names_the_connected_host_model_and_source() {
    let s = Settings {
        provider_base_url: "https://openrouter.ai/api/v1".into(),
        provider_model: "glm-5.3".into(),
        ..Settings::default()
    };
    let cv = consent_text(Source::Cv, &s);
    assert!(cv.contains("your CV to openrouter.ai (glm-5.3)"), "{cv}");
    let li = consent_text(Source::LinkedIn, &s);
    assert!(
        li.contains("your LinkedIn profile to openrouter.ai"),
        "{li}"
    );
    let local = Settings {
        provider_base_url: "http://localhost:8080/v1".into(),
        ..s
    };
    assert!(consent_text(Source::Cv, &local).contains("to localhost:8080 ("));
}
