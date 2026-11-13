//! Dev-only sample data so the popover has something to show. The caller decides whether
//! seeding is allowed (`db_path::seed_allowed`); this module only fills an empty store.

use ningyo_core::fixtures::sample_applications;
use ningyo_core::profile::{FactKind, NewFact, Source};
use ningyo_core::{Question, Stage, Status, Store, StoreError};

const MIN: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// Inserts the sample jobs and spreads them over the pipeline, but only into a store with no
/// applications yet.
pub fn seed_if_empty(store: &Store, now: i64) -> Result<(), StoreError> {
    if !store.list()?.is_empty() {
        return Ok(());
    }
    let apps = sample_applications()
        .iter()
        .map(|new| store.insert(new, now - 7 * DAY))
        .collect::<Result<Vec<_>, _>>()?;
    let set =
        |i: usize, stage: Stage, at: i64| store.set_status(apps[i].id, &Status::InStage(stage), at);
    set(0, Stage::Tailoring, now - 2 * MIN)?; // live card
    let ask = Status::InStage(Stage::Tailoring)
        .ask(Question {
            key: "salary".into(),
            prompt: "Expected monthly salary?".into(),
        })
        .map_err(|e| StoreError::Sql(e.to_string()))?;
    store.set_status(apps[1].id, &ask, now - 20)?;
    set(2, Stage::Submitted, now - DAY)?; // earlier days give the week bars variety
    set(2, Stage::Waiting, now - 20 * HOUR)?;
    set(2, Stage::Interview, now - HOUR)?;
    set(3, Stage::Submitted, now - 12 * MIN)?;
    set(4, Stage::Submitted, now - 2 * DAY)?;
    set(4, Stage::Rejected, now - 3 * HOUR)?;
    set(5, Stage::Ready, now - 5 * MIN)?;
    set(6, Stage::Submitted, now - 40 * MIN)?;
    set(6, Stage::Waiting, now - 30 * MIN)?;
    set(7, Stage::Submitted, now - 3 * DAY)?;
    set(7, Stage::Waiting, now - 2 * DAY)?;
    Ok(())
}

/// Debug-only made-up profile so the Profile page has something to show; only into an empty profile.
pub fn seed_profile_if_empty(store: &Store) -> Result<(), StoreError> {
    if !store.facts()?.is_empty() {
        return Ok(());
    }
    let new = |kind, text: &str, source| NewFact {
        kind,
        text: text.into(),
        source,
    };
    let add = |kind, text: &str, source| store.insert_fact(&new(kind, text, source), false);
    add(FactKind::Contact, "Sample Person, Jakarta", Source::Cv)?;
    add(
        FactKind::Summary,
        "Analyst who turns messy data into decisions.",
        Source::Cv,
    )?;
    let role = add(
        FactKind::Role {
            org: "Example Studio".into(),
            title: "Data Analyst".into(),
            dates: "2022 to now".into(),
        },
        "Data Analyst at Example Studio",
        Source::Cv,
    )?;
    add(
        FactKind::Bullet { role: role.id },
        "Built SQL dashboards for three teams.",
        Source::Cv,
    )?;
    add(
        FactKind::Bullet { role: role.id },
        "Mentored two juniors.",
        Source::LinkedIn,
    )?;
    add(FactKind::Skill, "SQL", Source::Cv)?;
    add(FactKind::Skill, "Python", Source::LinkedIn)?;
    add(
        FactKind::Education,
        "BSc Statistics, 2016 to 2020",
        Source::Cv,
    )?;
    let told = add(FactKind::Told, "Used Tableau for 2 years", Source::User)?;
    store.set_differs(told.id, true)?;
    add(FactKind::NotTrue, "Has a driving licence", Source::User)?;
    store.save_answer("salary", "15 to 20 million")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popover::snapshot::Snapshot;
    use ningyo_core::DEFAULT_GOAL;

    #[test]
    fn seeds_an_empty_store_once_and_covers_every_state() {
        let now = 1_700_000_000;
        let store = Store::open_in_memory().unwrap();
        seed_if_empty(&store, now).unwrap();
        seed_if_empty(&store, now).unwrap(); // second call is a no-op

        let snap = Snapshot::from_parts(store.list().unwrap(), true, DEFAULT_GOAL, now, 0);
        assert_eq!(snap.pipeline.rows.len(), 8);
        assert_eq!(
            snap.needs.first.as_ref().map(|q| q.question.key.as_str()),
            Some("salary")
        );
        let s = &snap.pipeline.summary;
        assert_eq!((s.waiting, s.interviews, s.rejected), (3, 1, 1));
        assert!(s.week.iter().filter(|&&n| n > 0).count() >= 3);
        assert!(snap.live().is_some());
    }

    #[test]
    fn seeds_a_profile_once() {
        let store = Store::open_in_memory().unwrap();
        seed_profile_if_empty(&store).unwrap();
        let n = store.facts().unwrap().len();
        assert!(n >= 8);
        seed_profile_if_empty(&store).unwrap();
        assert_eq!(store.facts().unwrap().len(), n);
        assert_eq!(store.answers().unwrap().len(), 1);
    }
}
