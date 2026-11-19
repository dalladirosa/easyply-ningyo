use super::*;
use career_protocol::facts::{ProfileSection, RoleMeta};

fn dto(id: i64, kind: FactKind, section: ProfileSection, text: &str) -> FactDto {
    FactDto {
        id,
        section,
        kind,
        text: text.into(),
        role_meta: None,
        source: "cv".into(),
        user_owned: false,
        differs: false,
        answers: None,
    }
}

fn role(id: i64, org: &str) -> FactDto {
    let mut f = dto(
        id,
        FactKind::Role,
        ProfileSection::Experience,
        "Analyst",
    );
    f.role_meta = Some(RoleMeta {
        org: Some(org.into()),
        title: Some("Analyst".into()),
        dates: Some("2021-2024".into()),
        role_ref: None,
    });
    f
}

fn bullet(id: i64, org: &str, text: &str) -> FactDto {
    let mut f = dto(id, FactKind::Bullet, ProfileSection::Experience, text);
    f.role_meta = Some(RoleMeta {
        org: Some(org.into()),
        ..Default::default()
    });
    f
}

#[test]
fn sections_come_in_page_order_and_skip_empty_ones() {
    let facts = vec![
        dto(5, FactKind::Skill, ProfileSection::Skills, "SQL"),
        dto(1, FactKind::Summary, ProfileSection::Summary, "Analyst"),
        dto(6, FactKind::Education, ProfileSection::Education, "BSc"),
    ];
    let titles: Vec<_> = profile_sections(&facts).iter().map(|s| s.title).collect();
    assert_eq!(titles, ["Summary", "Skills", "Education"]);
    assert!(profile_sections(&[]).is_empty());
}

#[test]
fn bullets_sit_under_their_role() {
    let facts = vec![
        role(1, "Kopi"),
        role(2, "Bluebird"),
        bullet(3, "bluebird", "second role bullet"),
        bullet(4, "kopi", "first role bullet"),
    ];
    let s = &profile_sections(&facts)[0];
    assert_eq!(s.title, "Experience");
    let rows: Vec<_> = s.rows.iter().map(|r| (r.kind, r.text.as_str())).collect();
    assert_eq!(
        rows,
        [
            (RowKind::Role, "Analyst \u{b7} Kopi \u{b7} 2021-2024"),
            (RowKind::Bullet, "first role bullet"),
            (RowKind::Role, "Analyst \u{b7} Bluebird \u{b7} 2021-2024"),
            (RowKind::Bullet, "second role bullet"),
        ]
    );
    assert!(s.rows[0].editable() && s.rows[1].editable());
}

#[test]
fn told_user_holds_told_and_not_true() {
    let mut told = dto(1, FactKind::Told, ProfileSection::ToldUser, "Used Tableau");
    told.differs = true;
    let not_true = dto(2, FactKind::NotTrue, ProfileSection::ToldUser, "I know Java");
    let s = &profile_sections(&[not_true, told])[0];
    assert_eq!(s.title, "Things you told Career Island");
    assert_eq!(s.rows[0].text, "Not true: I know Java");
    assert!(s.rows[1].differs);
}

#[test]
fn candidates_group_by_decision_and_duplication() {
    let existing = vec![dto(1, FactKind::Skill, ProfileSection::Skills, "Rust")];
    let mk = facts::match_key(FactKind::Skill, "Rust", None);
    let c = |id: &str, decision: &str, key: &str, text: &str| CandidateDto {
        id: id.into(),
        section: ProfileSection::Skills,
        kind: FactKind::Skill,
        text: text.into(),
        role_meta: None,
        match_key: key.into(),
        decision: decision.into(),
    };
    let cands = vec![
        c("a", "pending", "skills|sql", "SQL"),
        c("b", "pending", &mk, "Rust"),
        c("c", "reject", "skills|go", "Go"),
    ];
    let lists = candidate_lists(&cands, &existing);
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[0].label, "1 proposed");
    assert_eq!(lists[1].label, "1 already in your profile");
    assert_eq!(lists[2].label, "1 you rejected");
}
