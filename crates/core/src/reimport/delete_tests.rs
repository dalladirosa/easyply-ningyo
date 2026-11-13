//! Re-import after the user deleted a role.

use super::tests::{find, import, nf, role, role_at};
use super::*;
use crate::profile::{pending_role, FactKind};

#[test]
fn deleting_one_same_org_role_keeps_the_other_on_reimport() {
    let s = Store::open_in_memory().unwrap();
    let roles = || {
        vec![
            role_at("Analyst", "2019 to 2021", Source::Cv),
            role_at("Senior Analyst", "2021 to 2024", Source::Cv),
        ]
    };
    import(&s, &roles(), Source::Cv);
    let senior = find(&s, "Senior Analyst, Kopi Studio, 2021 to 2024").id;
    s.delete_fact(find(&s, "Analyst, Kopi Studio, 2019 to 2021").id)
        .unwrap();
    let new_bullet = nf(
        FactKind::Bullet {
            role: pending_role(1),
        },
        "Ran the forecast",
        Source::Cv,
    );
    let incoming: Vec<NewFact> = roles().into_iter().chain([new_bullet]).collect();
    let r = import(&s, &incoming, Source::Cv);
    assert!(r.gone.is_empty());
    assert_eq!(r.added.len(), 1);
    assert_eq!(
        find(&s, "Ran the forecast").kind,
        FactKind::Bullet { role: senior }
    );
    assert!(s
        .facts()
        .unwrap()
        .iter()
        .all(|f| !f.text.starts_with("Analyst")));
}

#[test]
fn deleting_one_of_differs_pair_clears_differs() {
    let s = Store::open_in_memory().unwrap();
    let cv = || {
        vec![
            role("Analyst", Source::Cv),
            nf(FactKind::Skill, "SQL", Source::Cv),
        ]
    };
    import(&s, &cv(), Source::Cv);
    import(
        &s,
        &[role("Senior Analyst", Source::LinkedIn)],
        Source::LinkedIn,
    );
    let kept = find(&s, "Analyst, Kopi Studio, 2021 to 2024");
    assert!(kept.differs);
    s.delete_fact(find(&s, "Senior Analyst, Kopi Studio, 2021 to 2024").id)
        .unwrap();
    assert!(!find(&s, "Analyst, Kopi Studio, 2021 to 2024").differs);
    let r = import(&s, &cv(), Source::Cv);
    assert!(r.gone.is_empty());
    assert_eq!(find(&s, "Analyst, Kopi Studio, 2021 to 2024").id, kept.id);
}

#[test]
fn deleting_an_unflagged_role_keeps_the_pair_flagged() {
    let s = Store::open_in_memory().unwrap();
    import(&s, &[role("Analyst", Source::Cv)], Source::Cv);
    let li = [
        role("Senior Analyst", Source::LinkedIn),
        role("Lead", Source::LinkedIn),
    ];
    import(&s, &li, Source::LinkedIn);
    let lead = find(&s, "Lead, Kopi Studio, 2021 to 2024");
    assert!(!lead.differs);
    s.delete_fact(lead.id).unwrap();
    assert_eq!(s.facts().unwrap().iter().filter(|f| f.differs).count(), 2);
}
