use super::*;
use crate::fixtures::sample_applications;
use crate::model::Question;
use std::path::PathBuf;

pub(super) fn new_app() -> NewApplication {
    NewApplication {
        company: "Kopi Studio".into(),
        role: "Designer".into(),
        match_pct: 90,
    }
}

fn salary_q() -> Question {
    Question {
        key: "salary".into(),
        prompt: "Expected salary?".into(),
    }
}

/// Unique temp dir, removed on drop (also when a test panics).
pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(name: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("ningyo-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn insert_then_list_round_trips() {
    let store = Store::open_in_memory().unwrap();
    let inserted = store.insert(&new_app(), 100).unwrap();
    assert_eq!(inserted.status, Status::InStage(Stage::Found));
    assert!(!inserted.acknowledged);
    assert_eq!(inserted.submitted_at, None);
    assert_eq!(store.list().unwrap(), vec![inserted]);
}

#[test]
fn list_is_ordered_by_updated_at_descending() {
    let store = Store::open_in_memory().unwrap();
    let old = store.insert(&new_app(), 100).unwrap();
    let newer = store.insert(&new_app(), 200).unwrap();
    let ids: Vec<i64> = store.list().unwrap().iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![newer.id, old.id]);
    store
        .set_status(old.id, &Status::InStage(Stage::Matched), 300)
        .unwrap();
    let ids: Vec<i64> = store.list().unwrap().iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![old.id, newer.id]);
}

#[test]
fn list_empty_is_ok() {
    assert!(Store::open_in_memory().unwrap().list().unwrap().is_empty());
}

#[test]
fn set_status_persists_needs_you_with_question() {
    let store = Store::open_in_memory().unwrap();
    let app = store.insert(&new_app(), 100).unwrap();
    let status = Status::NeedsYou {
        resume_at: Stage::Tailoring,
        question: salary_q(),
    };
    let returned = store.set_status(app.id, &status, 200).unwrap();
    assert_eq!(returned.status, status);
    assert_eq!(returned.updated_at, 200);
    assert_eq!(store.list().unwrap()[0].status, status);
}

#[test]
fn status_encoding_round_trips_awkward_text() {
    let store = Store::open_in_memory().unwrap();
    let app = store.insert(&new_app(), 100).unwrap();
    for text in [
        "a|b",
        "\\",
        "\\|",
        "||",
        "x\\",
        "say \"hi\"\n'it's'",
        "|\\|\\\\|",
        "",
        "needs:a|b",
    ] {
        let question = Question {
            key: text.into(),
            prompt: text.into(),
        };
        let status = Status::NeedsYou {
            resume_at: Stage::Ready,
            question,
        };
        store.set_status(app.id, &status, 200).unwrap();
        assert_eq!(store.list().unwrap()[0].status, status, "text {text:?}");
    }
}

#[test]
fn submitted_at_set_once() {
    let store = Store::open_in_memory().unwrap();
    let app = store.insert(&new_app(), 100).unwrap();
    let submitted = store
        .set_status(app.id, &Status::InStage(Stage::Submitted), 200)
        .unwrap();
    assert_eq!(submitted.submitted_at, Some(200));
    let waiting = store
        .set_status(app.id, &Status::InStage(Stage::Waiting), 300)
        .unwrap();
    assert_eq!(waiting.submitted_at, Some(200));
    assert_eq!(waiting.updated_at, 300);
    let again = store
        .set_status(app.id, &Status::InStage(Stage::Submitted), 400)
        .unwrap();
    assert_eq!(again.submitted_at, Some(200));
}

#[test]
fn set_status_unknown_id_is_not_found() {
    let store = Store::open_in_memory().unwrap();
    let err = store
        .set_status(42, &Status::InStage(Stage::Matched), 1)
        .unwrap_err();
    assert_eq!(err, StoreError::NotFound(42));
}

#[test]
fn acknowledge_sets_flag_and_unknown_id_is_not_found() {
    let store = Store::open_in_memory().unwrap();
    let app = store.insert(&new_app(), 100).unwrap();
    store.acknowledge(app.id).unwrap();
    assert!(store.list().unwrap()[0].acknowledged);
    assert_eq!(store.acknowledge(99), Err(StoreError::NotFound(99)));
}

#[test]
fn answers_round_trip_and_overwrite() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.answer("salary").unwrap(), None);
    store.save_answer("salary", "18.000.000").unwrap();
    assert_eq!(
        store.answer("salary").unwrap(),
        Some("18.000.000".to_string())
    );
    store.save_answer("salary", "20.000.000").unwrap();
    assert_eq!(
        store.answer("salary").unwrap(),
        Some("20.000.000".to_string())
    );
}

#[test]
fn answers_lists_all_sorted_by_key() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.answers().unwrap(), vec![]);
    store.save_answer("tableau", "2 years").unwrap();
    store.save_answer("salary", "18.000.000").unwrap();
    assert_eq!(
        store.answers().unwrap(),
        vec![
            ("salary".to_string(), "18.000.000".to_string()),
            ("tableau".to_string(), "2 years".to_string())
        ]
    );
}

#[test]
fn running_defaults_true_and_persists() {
    let dir = TempDir::new("running");
    let path = dir.0.join("store.db");
    let store = Store::open(&path).unwrap();
    assert!(store.is_running().unwrap());
    store.set_running(false).unwrap();
    assert!(!store.is_running().unwrap());
    drop(store);
    assert!(!Store::open(&path).unwrap().is_running().unwrap());
}

#[test]
fn corrupt_file_is_moved_aside() {
    let dir = TempDir::new("corrupt");
    let path = dir.0.join("store.db");
    let garbage = b"this is definitely not a sqlite database, just some garbage bytes".repeat(20);
    std::fs::write(&path, &garbage).unwrap();
    assert_eq!(Store::open(&path).err(), Some(StoreError::Corrupt));

    let store = open_or_reset(&path, 1234, false).unwrap();
    assert!(store.list().unwrap().is_empty());
    let moved = dir.0.join("store.db.corrupt-1234");
    assert_eq!(std::fs::read(&moved).unwrap(), garbage);
    assert!(path.exists(), "a fresh store replaces the moved file");
}

#[test]
fn open_or_reset_keeps_a_healthy_file() {
    let dir = TempDir::new("healthy");
    let path = dir.0.join("store.db");
    Store::open(&path).unwrap().insert(&new_app(), 1).unwrap();
    let store = open_or_reset(&path, 5, false).unwrap();
    assert_eq!(store.list().unwrap().len(), 1);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn open_or_reset_creates_parent_dir() {
    let dir = TempDir::new("parent");
    let path = dir.0.join("a").join("b").join("store.db");
    let store = open_or_reset(&path, 1, false).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(path.exists());
}

#[test]
fn rename_target_collision_keeps_both_files() {
    let dir = TempDir::new("collide");
    let path = dir.0.join("store.db");
    for round in 0..3u8 {
        std::fs::write(&path, [b'x', round].repeat(300)).unwrap();
        open_or_reset(&path, 77, false).unwrap();
    }
    for (suffix, round) in [("", 0u8), ("-1", 1), ("-2", 2)] {
        let moved = dir.0.join(format!("store.db.corrupt-77{suffix}"));
        assert!(
            std::fs::read(&moved).unwrap() == [b'x', round].repeat(300),
            "{suffix}"
        );
    }
}

#[test]
fn quick_check_failure_is_corrupt() {
    let dir = TempDir::new("quick");
    let path = dir.0.join("store.db");
    let store = Store::open(&path).unwrap();
    for i in 0..300 {
        store
            .insert(
                &NewApplication {
                    company: format!("Co {i}"),
                    role: "x".repeat(80),
                    match_pct: 1,
                },
                i,
            )
            .unwrap();
    }
    drop(store);
    // Valid header and schema page, damaged table pages: only quick_check can notice.
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() > 4096 * 4);
    bytes[4096 * 2..4096 * 4].fill(0xFF);
    std::fs::write(&path, &bytes).unwrap();
    assert!(
        Store::open(&path).is_ok(),
        "plain open does not notice the damage"
    );

    let store = open_or_reset(&path, 9, false).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(std::fs::read(dir.0.join("store.db.corrupt-9")).unwrap() == bytes);
}

#[test]
fn fixtures_insert_cleanly() {
    let store = Store::open_in_memory().unwrap();
    for (i, new) in sample_applications().iter().enumerate() {
        store.insert(new, i as i64).unwrap();
    }
    assert_eq!(store.list().unwrap().len(), 8);
}

#[test]
fn old_store_gets_the_answers_column() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE facts (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, org TEXT,
         title TEXT, dates TEXT, parent INTEGER, text TEXT NOT NULL, source TEXT NOT NULL,
         user_owned INTEGER NOT NULL DEFAULT 0, differs INTEGER NOT NULL DEFAULT 0);
         INSERT INTO facts (kind, text, source) VALUES ('told', 'Airflow: DAGs', 'user');",
    )
    .unwrap();
    let store = Store::init(conn).unwrap();
    assert_eq!(store.facts().unwrap()[0].answers, None);
    let told = store.insert_told("DAGs", "Airflow").unwrap();
    assert_eq!(told.answers.as_deref(), Some("Airflow"));
}

#[test]
fn not_found_names_no_table() {
    assert_eq!(StoreError::NotFound(5).to_string(), "record 5 not found");
}
