//! Dev-only sample data so the popover has something to show (`NINGYO_SEED=1`).

use ningyo_core::fixtures::sample_applications;
use ningyo_core::{Question, Stage, Status, Store, StoreError};

const MIN: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// Inserts the sample jobs and spreads them over the pipeline, but only when
/// `NINGYO_SEED=1` and the store has no applications yet.
pub fn seed_if_empty(store: &Store, now: i64) -> Result<(), StoreError> {
    if std::env::var("NINGYO_SEED").as_deref() != Ok("1") || !store.list()?.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popover::snapshot::Snapshot;

    // Env vars are process-wide, so one test covers both the off and on cases.
    #[test]
    fn seeds_only_when_asked_and_covers_every_state() {
        let now = 1_700_000_000;
        let store = Store::open_in_memory().unwrap();
        std::env::remove_var("NINGYO_SEED");
        seed_if_empty(&store, now).unwrap();
        assert!(store.list().unwrap().is_empty());

        std::env::set_var("NINGYO_SEED", "1");
        seed_if_empty(&store, now).unwrap();
        seed_if_empty(&store, now).unwrap(); // second call is a no-op
        std::env::remove_var("NINGYO_SEED");

        let snap = Snapshot::from_parts(store.list().unwrap(), true, now, 0);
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
}
