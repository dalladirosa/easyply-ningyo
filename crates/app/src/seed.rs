//! Dev-only sample data so the popover has something to show. The caller decides whether
//! seeding is allowed (`db_path::seed_allowed`); this module only fills an empty store.

use ningyo_core::fixtures::sample_applications;
use ningyo_core::{
    cv::parse_cv_text,
    store::{Profile, TailoredRecord},
};
use ningyo_core::{Question, Stage, Status, Store, StoreError};
use std::path::Path;

const MIN: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// Inserts the sample jobs and spreads them over the pipeline, but only into a store with no
/// applications yet.
pub fn seed_if_empty(store: &Store, now: i64, out_dir: &Path) -> Result<(), StoreError> {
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
    let cv = parse_cv_text(include_str!("../../tailor/tests/fixtures/sample-cv.md"));
    store.set_profile(&Profile {
        cv: cv.clone(),
        source_name: "sample-cv.md".into(),
        imported_at: now,
    })?;
    let requirements =
        ningyo_tailor::offline_requirements("Requirements\n- Rust\n- Docker\n- Kubernetes");
    let tailored = ningyo_core::tailor::offline_tailor(&cv, &requirements);
    ningyo_core::ensure_private_dir(out_dir, false).map_err(|e| StoreError::Sql(e.to_string()))?;
    let path = out_dir.join(format!("{}-sample.pdf", apps[5].id));
    ningyo_tailor::render_pdf(&cv, &tailored, &path).map_err(StoreError::Sql)?;
    store.save_tailored(&TailoredRecord {
        application_id: apps[5].id,
        requirements,
        cv: tailored,
        engine: "offline".into(),
        pdf_path: path.to_string_lossy().into_owned(),
        created_at: now,
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popover::snapshot::Snapshot;

    #[test]
    fn seeds_an_empty_store_once_and_covers_every_state() {
        let now = 1_700_000_000;
        let store = Store::open_in_memory().unwrap();
        let out = tempfile::tempdir().unwrap();
        seed_if_empty(&store, now, out.path()).unwrap();
        seed_if_empty(&store, now, out.path()).unwrap(); // second call is a no-op
        assert!(store.profile().unwrap().is_some());
        let records = store.tailored_list().unwrap();
        assert_eq!(records.len(), 1);
        assert!(std::fs::read(&records[0].pdf_path)
            .unwrap()
            .starts_with(b"%PDF"));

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
