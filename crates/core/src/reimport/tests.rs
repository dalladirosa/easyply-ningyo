use super::*;
use crate::profile::{pending_role, FactKind};

pub(super) fn nf(kind: FactKind, text: &str, source: Source) -> NewFact {
    NewFact {
        kind,
        text: text.into(),
        source,
    }
}

pub(super) fn role(title: &str, source: Source) -> NewFact {
    role_at(title, "2021 to 2024", source)
}

pub(super) fn role_at(title: &str, dates: &str, source: Source) -> NewFact {
    let kind = FactKind::Role {
        org: "Kopi Studio".into(),
        title: title.into(),
        dates: dates.into(),
    };
    nf(kind, &format!("{title}, Kopi Studio, {dates}"), source)
}

pub(super) fn promotion_import() -> Vec<NewFact> {
    let bullet = |i, text: &str| {
        nf(
            FactKind::Bullet {
                role: pending_role(i),
            },
            text,
            Source::Cv,
        )
    };
    vec![
        role_at("Analyst", "2019 to 2021", Source::Cv),
        role_at("Senior Analyst", "2021 to 2024", Source::Cv),
        bullet(0, "Cleaned the sales data"),
        bullet(1, "Led the pricing review"),
    ]
}

pub(super) fn cv_import() -> Vec<NewFact> {
    vec![
        role("Analyst", Source::Cv),
        nf(
            FactKind::Bullet {
                role: pending_role(0),
            },
            "Built weekly sales dashboards",
            Source::Cv,
        ),
        nf(FactKind::Skill, "SQL", Source::Cv),
    ]
}

pub(super) fn review(s: &Store, incoming: &[NewFact], source: Source) -> ImportReview {
    review_import(
        &s.facts().unwrap(),
        &s.tombstones().unwrap(),
        incoming,
        source,
    )
}

pub(super) fn import(s: &Store, incoming: &[NewFact], source: Source) -> ImportReview {
    let r = review(s, incoming, source);
    apply_import(s, &r).unwrap();
    r
}

pub(super) fn find(s: &Store, text: &str) -> Fact {
    s.facts()
        .unwrap()
        .into_iter()
        .find(|f| f.text == text)
        .unwrap()
}

#[test]
fn first_import_adds_everything() {
    let s = Store::open_in_memory().unwrap();
    let r = import(&s, &cv_import(), Source::Cv);
    assert_eq!(r.added.len(), 3);
    assert_eq!(r.unchanged, 0);
    let facts = s.facts().unwrap();
    assert_eq!(facts.len(), 3);
    let role_id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    let bullet = find(&s, "Built weekly sales dashboards");
    assert_eq!(bullet.kind, FactKind::Bullet { role: role_id });
    assert!(facts.iter().all(|f| !f.user_owned && !f.differs));
}

#[test]
fn reimport_same_cv_changes_nothing() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let before = s.facts().unwrap();
    let r = import(&s, &cv_import(), Source::Cv);
    assert!(r.added.is_empty() && r.updated.is_empty() && r.gone.is_empty());
    assert!(r.conflicts.is_empty() && r.kept_user.is_empty());
    assert_eq!(r.unchanged, 3);
    assert_eq!(s.facts().unwrap(), before);
}

#[test]
fn user_edit_survives_reimport() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let role_id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    s.update_fact_text(role_id, "Analyst (data), Kopi Studio, 2021 to 2024")
        .unwrap();
    let r = import(&s, &cv_import(), Source::Cv);
    assert_eq!(r.kept_user, vec![role_id]);
    assert!(r.added.is_empty() && r.updated.is_empty() && r.gone.is_empty());
    assert_eq!(
        find(&s, "Analyst (data), Kopi Studio, 2021 to 2024").id,
        role_id
    );
}

#[test]
fn user_owned_role_is_not_updated_when_title_changes() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let role_id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    s.update_fact_text(role_id, "My words").unwrap();
    let r = import(&s, &[role("Lead", Source::Cv)], Source::Cv);
    assert_eq!(r.kept_user, vec![role_id]);
    assert!(r.updated.is_empty());
    assert_eq!(find(&s, "My words").id, role_id);
}

#[test]
fn same_source_title_change_updates_role_and_attaches_new_bullets() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let role_id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    let mut next = cv_import();
    next[0] = role("Senior Analyst", Source::Cv);
    next.push(nf(
        FactKind::Bullet {
            role: pending_role(0),
        },
        "Mentored two juniors",
        Source::Cv,
    ));
    let r = import(&s, &next, Source::Cv);
    assert_eq!(r.updated.len(), 1);
    assert_eq!(r.updated[0].0, role_id);
    let updated = find(&s, "Senior Analyst, Kopi Studio, 2021 to 2024");
    assert_eq!(updated.id, role_id);
    assert!(matches!(&updated.kind, FactKind::Role { title, .. } if title == "Senior Analyst"));
    let bullet = find(&s, "Mentored two juniors");
    assert_eq!(bullet.kind, FactKind::Bullet { role: role_id });
}

#[test]
fn deleted_fact_does_not_return() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    s.delete_fact(find(&s, "SQL").id).unwrap();
    let r = review(&s, &cv_import(), Source::Cv);
    assert!(r.added.is_empty());
    apply_import(&s, &r).unwrap();
    assert!(s.facts().unwrap().iter().all(|f| f.text != "SQL"));
}

#[test]
fn deleted_role_does_not_return_with_its_bullets() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    s.delete_fact(find(&s, "Analyst, Kopi Studio, 2021 to 2024").id)
        .unwrap();
    let r = review(&s, &cv_import(), Source::Cv);
    assert!(r.added.is_empty());
    assert_eq!(r.unchanged, 1);
}

#[test]
fn linkedin_title_differs_is_conflict() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let cv_role = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    let li = vec![
        role("Senior Analyst", Source::LinkedIn),
        nf(
            FactKind::Bullet {
                role: pending_role(0),
            },
            "Led the pricing review",
            Source::LinkedIn,
        ),
    ];
    let r = import(&s, &li, Source::LinkedIn);
    assert_eq!(r.conflicts.len(), 1);
    assert_eq!(r.conflicts[0].existing, cv_role);
    assert!(r.updated.is_empty() && r.gone.is_empty());
    let a = find(&s, "Analyst, Kopi Studio, 2021 to 2024");
    let b = find(&s, "Senior Analyst, Kopi Studio, 2021 to 2024");
    assert!(a.differs && b.differs);
    assert_eq!(a.source, Source::Cv);
    assert_eq!(b.source, Source::LinkedIn);
    let bullet = find(&s, "Led the pricing review");
    assert_eq!(bullet.kind, FactKind::Bullet { role: b.id });
    // Importing the same LinkedIn profile again is quiet.
    let again = review(&s, &li, Source::LinkedIn);
    assert!(again.conflicts.is_empty() && again.added.is_empty() && again.gone.is_empty());
}

#[test]
fn missing_incoming_is_gone_without_tombstone() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let skill = find(&s, "SQL").id;
    let r = import(&s, &cv_import()[..2], Source::Cv);
    assert_eq!(r.gone, vec![skill]);
    assert!(s.tombstones().unwrap().is_empty());
    assert_eq!(s.facts().unwrap().len(), 2);
}

#[test]
fn gone_is_limited_to_the_import_source() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let r = review(&s, &[], Source::LinkedIn);
    assert!(r.gone.is_empty());
}

#[test]
fn told_and_not_true_never_gone() {
    let s = Store::open_in_memory().unwrap();
    s.insert_fact(&nf(FactKind::Told, "I speak Bahasa", Source::Cv), false)
        .unwrap();
    s.insert_fact(&nf(FactKind::NotTrue, "No AWS", Source::Cv), false)
        .unwrap();
    s.insert_fact(&nf(FactKind::Skill, "mine", Source::Cv), true)
        .unwrap();
    let r = import(&s, &cv_import(), Source::Cv);
    assert!(r.gone.is_empty());
    assert_eq!(s.facts().unwrap().len(), 6);
}

#[test]
fn blank_incoming_is_dropped() {
    let s = Store::open_in_memory().unwrap();
    let blank_role = nf(
        FactKind::Role {
            org: " ".into(),
            title: "Analyst".into(),
            dates: String::new(),
        },
        "Analyst",
        Source::Cv,
    );
    let incoming = vec![
        blank_role,
        nf(FactKind::Skill, " , ", Source::Cv),
        nf(FactKind::Summary, "Analyst.", Source::Cv),
    ];
    let r = review(&s, &incoming, Source::Cv);
    assert_eq!(r.added.len(), 1);
}

#[test]
fn apply_is_atomic() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let before = s.facts().unwrap();
    let r = ImportReview {
        source: Source::Cv,
        added: vec![
            nf(FactKind::Skill, "Python", Source::Cv),
            nf(
                FactKind::Bullet {
                    role: pending_role(1),
                },
                "orphan",
                Source::Cv,
            ),
        ],
        updated: vec![],
        conflicts: vec![],
        gone: vec![find(&s, "SQL").id],
        kept_user: vec![],
        unchanged: 0,
    };
    assert!(matches!(apply_import(&s, &r), Err(StoreError::NotFound(_))));
    assert_eq!(s.facts().unwrap(), before);
}

#[test]
fn bullet_with_dangling_pending_role_fails_apply() {
    let s = Store::open_in_memory().unwrap();
    let incoming = vec![nf(
        FactKind::Bullet {
            role: pending_role(3),
        },
        "orphan",
        Source::Cv,
    )];
    let r = review(&s, &incoming, Source::Cv);
    assert!(matches!(apply_import(&s, &r), Err(StoreError::NotFound(_))));
    assert!(s.facts().unwrap().is_empty());
}

#[test]
fn edited_skill_does_not_reimport_original() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let id = find(&s, "SQL").id;
    s.update_fact_text(id, "SQL (advanced)").unwrap();
    let r = import(&s, &cv_import(), Source::Cv);
    assert!(r.added.is_empty() && r.gone.is_empty());
    assert_eq!(find(&s, "SQL (advanced)").id, id);
    assert!(s.facts().unwrap().iter().all(|f| f.text != "SQL"));
}

#[test]
fn deleted_edited_fact_stays_deleted() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let id = find(&s, "SQL").id;
    s.update_fact_text(id, "SQL (advanced)").unwrap();
    s.delete_fact(id).unwrap();
    let r = review(&s, &cv_import(), Source::Cv);
    assert!(r.added.is_empty());
}

#[test]
fn edited_role_still_kept_user() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    s.update_fact_text(id, "Analyst (data), Kopi Studio")
        .unwrap();
    assert!(s.tombstones().unwrap().is_empty());
    let r = review(&s, &cv_import(), Source::Cv);
    assert_eq!(r.kept_user, vec![id]);
    assert!(r.added.is_empty());
}

#[test]
fn edited_role_keeps_pairing_by_org() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    s.update_role(id, "Kopi Studio", "Analyst (data)", "2021 to 2024")
        .unwrap();
    let r = review(&s, &cv_import(), Source::Cv);
    assert_eq!(r.kept_user, vec![id]);
    assert!(r.added.is_empty() && r.gone.is_empty());
}

#[test]
fn edited_then_deleted_role_stays_deleted() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &cv_import(), Source::Cv);
    let id = find(&s, "Analyst, Kopi Studio, 2021 to 2024").id;
    s.update_role(id, "Kopi Studio", "Analyst (data)", "2021 to 2024")
        .unwrap();
    s.delete_fact(id).unwrap();
    let r = review(&s, &cv_import(), Source::Cv);
    assert!(r
        .added
        .iter()
        .all(|f| !matches!(f.kind, FactKind::Role { .. })));
    assert!(r
        .added
        .iter()
        .all(|f| f.text != "Built weekly sales dashboards"));
}

#[test]
fn two_roles_same_org_both_kept() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &promotion_import(), Source::Cv);
    let first = find(&s, "Analyst, Kopi Studio, 2019 to 2021").id;
    let second = find(&s, "Senior Analyst, Kopi Studio, 2021 to 2024").id;
    assert_eq!(
        find(&s, "Cleaned the sales data").kind,
        FactKind::Bullet { role: first }
    );
    assert_eq!(
        find(&s, "Led the pricing review").kind,
        FactKind::Bullet { role: second }
    );
}

#[test]
fn reimport_two_same_org_roles_unchanged() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &promotion_import(), Source::Cv);
    let before = s.facts().unwrap();
    let r = import(&s, &promotion_import(), Source::Cv);
    assert!(r.added.is_empty() && r.updated.is_empty() && r.gone.is_empty());
    assert!(r.conflicts.is_empty() && r.kept_user.is_empty());
    assert_eq!(r.unchanged, 4);
    assert_eq!(s.facts().unwrap(), before);
}
