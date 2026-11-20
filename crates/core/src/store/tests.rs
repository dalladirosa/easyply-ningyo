use super::*;
use crate::fixtures::sample_applications;
use std::path::PathBuf;

#[test]
fn cv_storage_round_trips_and_rejects_invalid_rows() {
    use crate::cv::parse_cv_text;
    use crate::tailor::{offline_tailor, Lang, Requirements};
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.profile().unwrap(), None);
    assert!(store.tailored_list().unwrap().is_empty());
    assert_eq!(store.tailored(99).unwrap(), None);
    assert_eq!(store.job_for_application(99).unwrap(), None);
    let mut profile = Profile {
        cv: parse_cv_text("Sari\nEngineer\nSkills\n- Rust"),
        source_name: "cv.txt".into(),
        imported_at: 10,
    };
    store.set_profile(&profile).unwrap();
    assert_eq!(store.profile().unwrap(), Some(profile.clone()));
    profile.source_name = "updated.md".into();
    store.set_profile(&profile).unwrap();
    assert_eq!(store.profile().unwrap(), Some(profile.clone()));
    let watch = Watch {
        source: Source::Lever,
        token: "demo".into(),
        name: "Demo".into(),
    };
    let job = Posting {
        source: watch.source,
        external_id: "1".into(),
        company: watch.name,
        title: "Engineer".into(),
        location: "Jakarta".into(),
        url: "https://example.com".into(),
        remote: false,
        relocation: true,
        mode: crate::WorkMode::Hybrid,
        salary_min: Some(100.0),
        salary_max: Some(200.0),
        salary_currency: Some("IDR".into()),
        salary_interval: SalaryInterval::Month,
    };
    let recorded = store.record_job(&job, Some(100), 20).unwrap().unwrap();
    let app = recorded.application.unwrap();
    assert_eq!(store.job_id(job.source, "1").unwrap(), Some(recorded.id));
    assert_eq!(
        store.job_for_application(app.id).unwrap(),
        Some((job.clone(), None))
    );
    store
        .set_job_text(recorded.id, "Rust & SQL\nJakarta")
        .unwrap();
    assert_eq!(
        store.job_for_application(app.id).unwrap(),
        Some((job, Some("Rust & SQL\nJakarta".into())))
    );
    store.set_job_text(recorded.id, "Updated").unwrap();
    assert_eq!(
        store.job_text(recorded.id).unwrap().as_deref(),
        Some("Updated")
    );
    assert!(store.set_job_text(999, "bad FK").is_err());
    let requirements = Requirements {
        language: Lang::Id,
        items: vec!["Rust".into()],
    };
    let mut record = TailoredRecord {
        application_id: app.id,
        cv: offline_tailor(&profile.cv, &requirements),
        requirements,
        engine: "offline".into(),
        pdf_path: "cvs/1.pdf".into(),
        created_at: 86_400,
    };
    store.save_tailored(&record).unwrap();
    assert_eq!(store.tailored(app.id).unwrap(), Some(record.clone()));
    assert_eq!(store.tailored_list().unwrap(), [record.clone()]);
    assert_eq!(store.tailored_count_since(86_400).unwrap(), 1);
    assert_eq!(store.tailored_count_since(86_401).unwrap(), 0);
    assert_eq!(store.tailored_count_on_day(86_400, 0).unwrap(), 1);
    assert_eq!(store.tailored_count_on_day(86_399, 0).unwrap(), 0);
    assert_eq!(store.tailored_count_on_day(86_399, 3600).unwrap(), 1);
    record.engine = "claude:test".into();
    record.created_at += 1;
    store.save_tailored(&record).unwrap();
    assert_eq!(store.tailored_list().unwrap(), [record.clone()]);
    store.rematch(None, 90_000, |_, _| None).unwrap();
    assert_eq!(store.tailored(app.id).unwrap(), Some(record.clone()));
    record.engine = "unknown".into();
    assert!(store.save_tailored(&record).is_err());
    record.engine = "offline".into();
    record.application_id = 999;
    assert!(store.save_tailored(&record).is_err());
    store
        .conn
        .execute("UPDATE profile SET cv_json='bad'", [])
        .unwrap();
    assert!(store.profile().is_err());
    store
        .conn
        .execute("UPDATE tailored SET cv_json='bad'", [])
        .unwrap();
    assert!(store.tailored(app.id).is_err());
    assert!(store.tailored_list().is_err());
}

#[test]
fn existing_database_gains_cv_tables_without_losing_rows() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE applications (id INTEGER PRIMARY KEY, company TEXT NOT NULL, role TEXT NOT NULL, status_json TEXT NOT NULL, match_pct INTEGER NOT NULL, updated_at INTEGER NOT NULL, submitted_at INTEGER, acknowledged INTEGER NOT NULL DEFAULT 0); INSERT INTO applications VALUES(1,'Old','Engineer','stage:Found',80,10,NULL,0);").unwrap();
    let store = Store::init(conn).unwrap();
    assert_eq!(store.list().unwrap()[0].company, "Old");
    assert!(store.profile().unwrap().is_none());
    assert!(store.tailored_list().unwrap().is_empty());
    assert_eq!(store.job_text(1).unwrap(), None);
    let profile = Profile {
        cv: crate::cv::Cv::default(),
        source_name: "empty.txt".into(),
        imported_at: 20,
    };
    store.set_profile(&profile).unwrap();
    assert_eq!(store.profile().unwrap(), Some(profile));
}

#[test]
fn list_skips_only_undecodable_status_rows() {
    let store = Store::open_in_memory().unwrap();
    let new = NewApplication {
        company: "Good".into(),
        role: "Engineer".into(),
        match_pct: 80,
    };
    let good = store.insert(&new, 10).unwrap();
    let bad = store.insert(&new, 20).unwrap();
    store
        .conn
        .execute(
            "UPDATE applications SET status_json='future:unknown' WHERE id=?1",
            [bad.id],
        )
        .unwrap();
    assert_eq!(store.list().unwrap(), [good]);
}

#[test]
fn discovery_rules_and_watch_round_trip() {
    use crate::{Rules, Salary, Source, Watch, WorkMode};
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.rules().unwrap(), Rules::default());
    let rules = Rules {
        roles: vec!["a|b\\\n".into(), "engineer".into()],
        locations: vec!["Jakarta".into()],
        mode: WorkMode::Hybrid,
        min_salary: Some(Salary {
            amount: 15000000.0,
            currency: "IDR".into(),
        }),
        skipped_companies: vec!["Skip".into()],
        min_salary_abroad: Some(Salary {
            amount: 100000.0,
            currency: "USD".into(),
        }),
        prefer_remote: true,
        prefer_relocation: true,
    };
    store.set_rules(&rules).unwrap();
    assert_eq!(store.rules().unwrap(), rules);
    store.set_rules(&Rules::default()).unwrap();
    assert_eq!(store.rules().unwrap(), Rules::default());
    assert!(store.watch_list().unwrap().is_empty());
    let mut watch = Watch {
        source: Source::Greenhouse,
        token: "test".into(),
        name: "Test".into(),
    };
    store.add_watch(&watch).unwrap();
    watch.name = "Updated".into();
    store.add_watch(&watch).unwrap();
    assert_eq!(store.watch_list().unwrap(), vec![watch]);
    store.remove_watch(Source::Greenhouse, "test").unwrap();
    store.remove_watch(Source::Greenhouse, "missing").unwrap();
    assert!(store.watch_list().unwrap().is_empty());
}

fn posting() -> crate::Posting {
    crate::Posting {
        source: crate::Source::Greenhouse,
        external_id: "1".into(),
        company: "Test".into(),
        title: "Engineer".into(),
        location: "Remote".into(),
        url: "https://example.com".into(),
        remote: true,
        relocation: false,
        mode: crate::WorkMode::Remote,
        salary_min: Some(100.0),
        salary_max: Some(200.0),
        salary_currency: Some("IDR".into()),
        salary_interval: crate::SalaryInterval::Month,
    }
}

#[test]
fn record_job_deduplicates_and_links_found_application() {
    let store = Store::open_in_memory().unwrap();
    let mut job = posting();
    let recorded = store.record_job(&job, Some(75), 123).unwrap().unwrap();
    let app = recorded.application.unwrap();
    assert_eq!(app.status, Status::InStage(Stage::Found));
    assert_eq!(app.match_pct, 75);
    assert_eq!(app.updated_at, 123);
    assert_eq!(store.list().unwrap(), vec![app.clone()]);
    let link: (i64, i64, f64, String) = store
        .conn
        .query_row(
            "SELECT application_id, found_at, salary_max, salary_currency FROM jobs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(link, (app.id, 123, 200.0, "IDR".into()));
    assert_eq!(store.record_job(&job, Some(100), 456).unwrap(), None);
    job.external_id = "2".into();
    assert!(store
        .record_job(&job, None, 456)
        .unwrap()
        .unwrap()
        .application
        .is_none());
    assert_eq!(store.record_job(&job, Some(100), 789).unwrap(), None);
    job.source = crate::Source::Lever;
    assert!(store.record_job(&job, None, 456).unwrap().is_some());
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn record_job_rolls_back_on_application_failure() {
    let store = Store::open_in_memory().unwrap();
    store.conn.execute_batch("CREATE TRIGGER fail_app BEFORE INSERT ON applications BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    assert!(store.record_job(&posting(), Some(50), 1).is_err());
    store.conn.execute_batch("DROP TRIGGER fail_app;").unwrap();
    assert!(store.record_job(&posting(), Some(50), 2).unwrap().is_some());
}

#[test]
fn rematch_rolls_back_rules_and_applications_on_failure() {
    let store = Store::open_in_memory().unwrap();
    let app = store
        .record_job(&posting(), Some(100), 1)
        .unwrap()
        .unwrap()
        .application
        .unwrap();
    let before = store.list().unwrap();
    store.conn.execute_batch("CREATE TRIGGER fail_delete BEFORE DELETE ON applications BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    let rules = Rules {
        roles: vec!["No match".into()],
        ..Rules::default()
    };
    assert!(store.rematch(Some(&rules), 2, |_, _| None).is_err());
    assert_eq!(store.rules().unwrap(), Rules::default());
    assert_eq!(store.list().unwrap(), before);
    let linked: i64 = store
        .conn
        .query_row("SELECT application_id FROM jobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(linked, app.id);
}

#[test]
fn old_database_gets_discovery_tables() {
    let dir = TempDir::new("old-discovery");
    let path = dir.0.join("store.db");
    let store = Store::open(&path).unwrap();
    store.insert(&new_app(), 1).unwrap();
    store
        .conn
        .execute_batch("DROP TABLE jobs; DROP TABLE rules; DROP TABLE watch_list;")
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.list().unwrap().len(), 1);
    assert_eq!(store.rules().unwrap(), crate::Rules::default());
    assert!(store.watch_list().unwrap().is_empty());
    assert!(store.record_job(&posting(), None, 2).unwrap().is_some());
}

#[test]
fn old_schema_migrates_priority_and_job_metadata_without_losing_rows() {
    let dir = TempDir::new("old-priority");
    let path = dir.0.join("store.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch("INSERT INTO applications(company,role,status_json,match_pct,updated_at) VALUES ('Old','Engineer','stage:Found',80,1);
        INSERT INTO jobs(source,external_id,company,title,location,url,remote,found_at,application_id) VALUES ('lever','old','Old','Engineer','Remote','https://example.com',1,1,1);
        INSERT INTO rules VALUES ('amount',0,'20800000'),('currency',0,'IDR');").unwrap();
    drop(conn);
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.list().unwrap()[0].priority, 0);
        assert_eq!(
            store.rules().unwrap().min_salary.unwrap().amount,
            20800000.0
        );
        assert_eq!(store.rules().unwrap().min_salary_abroad, None);
        let metadata: (bool, String) = store
            .conn
            .query_row(
                "SELECT relocation,salary_interval FROM jobs WHERE external_id='old'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(metadata, (false, "per-year-salary".into()));
        let legacy: (String, bool) = store.conn.query_row("SELECT work_mode, user_touched FROM jobs JOIN applications ON applications.id=jobs.application_id WHERE external_id='old'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(legacy, ("any".into(), true));
        let report = store.rematch(None, 3, |_, _| None).unwrap();
        assert_eq!(report.kept_acted, 1);
        assert_eq!(report.removed, 0);
    }
    let store = Store::open(&path).unwrap();
    let mut job = posting();
    job.relocation = true;
    store.record_job(&job, Some(100), 2).unwrap();
    let metadata: (bool, String) = store
        .conn
        .query_row(
            "SELECT relocation,salary_interval FROM jobs WHERE external_id='1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(metadata, (true, "per-month-salary".into()));
}

#[test]
fn priority_jobs_sort_first_with_existing_recency_tiebreakers() {
    let store = Store::open_in_memory().unwrap();
    store
        .set_rules(&Rules {
            prefer_remote: true,
            prefer_relocation: true,
            ..Rules::default()
        })
        .unwrap();
    let mut job = posting();
    let remote = store
        .record_job(&job, Some(100), 1)
        .unwrap()
        .unwrap()
        .application
        .unwrap();
    assert_eq!(remote.priority, 1);
    job.external_id = "2".into();
    job.remote = false;
    job.relocation = true;
    let relocation = store
        .record_job(&job, Some(100), 1)
        .unwrap()
        .unwrap()
        .application
        .unwrap();
    assert_eq!(relocation.priority, 2);
    job.external_id = "3".into();
    job.remote = true;
    let both = store
        .record_job(&job, Some(100), 2)
        .unwrap()
        .unwrap()
        .application
        .unwrap();
    assert_eq!(both.priority, 3);
    job.external_id = "4".into();
    assert!(store
        .record_job(&job, None, 100)
        .unwrap()
        .unwrap()
        .application
        .is_none());
    store.set_rules(&Rules::default()).unwrap();
    job.external_id = "5".into();
    let ordinary = store
        .record_job(&job, Some(100), 100)
        .unwrap()
        .unwrap()
        .application
        .unwrap();
    assert_eq!(ordinary.priority, 0);
    assert_eq!(
        store
            .list()
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>(),
        [both.id, relocation.id, remote.id, ordinary.id]
    );
    store
        .set_status(remote.id, &Status::InStage(Stage::Matched), 200)
        .unwrap();
    assert_eq!(store.list().unwrap()[0].id, remote.id);
    assert_eq!(store.list().unwrap()[0].priority, 1);
}

fn new_app() -> NewApplication {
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
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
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
fn concurrent_connections_wait_for_writer() {
    let dir = TempDir::new("concurrent");
    let path = dir.0.join("store.sqlite3");
    let store = Store::open(&path).unwrap();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let other = Store::open(&path).unwrap();
        ready_tx.send(()).unwrap();
        go_rx.recv().unwrap();
        other.set_setting("worker", "done").unwrap();
    });
    ready_rx.recv().unwrap();
    let tx = store.conn.unchecked_transaction().unwrap();
    tx.execute("INSERT INTO settings VALUES ('ui', 'done')", [])
        .unwrap();
    go_tx.send(()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    tx.commit().unwrap();
    writer.join().unwrap();
    assert_eq!(store.setting("worker").unwrap().as_deref(), Some("done"));
    assert_eq!(store.setting("ui").unwrap().as_deref(), Some("done"));
    assert_eq!(store.setting("missing").unwrap(), None);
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
fn list_skips_invalid_rows_and_keeps_valid_rows_in_order() {
    for (column, value) in [
        ("status_json", "unknown"),
        ("status_json", "stage:Unknown"),
        ("status_json", "needs:Ready|missing-prompt"),
        ("match_pct", "not a number"),
    ] {
        let store = Store::open_in_memory().unwrap();
        let old = store.insert(&new_app(), 100).unwrap();
        let bad = store.insert(&new_app(), 200).unwrap();
        let newer = store.insert(&new_app(), 300).unwrap();
        store
            .conn
            .execute(
                &format!("UPDATE applications SET {column} = ?1 WHERE id = ?2"),
                params![value, bad.id],
            )
            .unwrap();

        assert_eq!(store.list().unwrap(), vec![newer, old], "{column}: {value}");
    }
}

#[test]
fn list_with_only_invalid_rows_is_empty() {
    let store = Store::open_in_memory().unwrap();
    store.insert(&new_app(), 100).unwrap();
    store
        .conn
        .execute("UPDATE applications SET status_json = 'unknown'", [])
        .unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn list_propagates_query_errors() {
    let store = Store::open_in_memory().unwrap();
    store.conn.execute("DROP TABLE applications", []).unwrap();
    assert!(matches!(store.list(), Err(StoreError::Sql(_))));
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
    assert_eq!(store.answer_count().unwrap(), 0);
    assert_eq!(store.answer("salary").unwrap(), None);
    store.save_answer("salary", "18.000.000").unwrap();
    assert_eq!(
        store.answer("salary").unwrap(),
        Some("18.000.000".to_string())
    );
    store.save_answer("salary", "20.000.000").unwrap();
    assert_eq!(store.answer_count().unwrap(), 1);
    assert_eq!(
        store.answer("salary").unwrap(),
        Some("20.000.000".to_string())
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

fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn private_dir_is_created_0700() {
    let dir = TempDir::new("private");
    let nested = dir.0.join("ningyo").join("deeper");
    ensure_private_dir(&nested, false).unwrap();
    assert_eq!(mode(&nested), 0o700);
    assert_eq!(mode(&dir.0.join("ningyo")), 0o700);
}

#[test]
fn existing_dir_is_tightened_only_when_asked() {
    let dir = TempDir::new("tighten");
    let (own, strict) = (dir.0.join("ningyo"), dir.0.join("x").join("strict"));
    std::fs::create_dir_all(&own).unwrap();
    std::fs::create_dir_all(&strict).unwrap();
    set_mode(&own, 0o755);
    set_mode(&strict, 0o500);
    for d in [&own, &strict] {
        ensure_private_dir(d, true).unwrap();
    }
    // Group/other bits go; an already stricter mode is kept.
    assert_eq!((mode(&own), mode(&strict)), (0o700, 0o500));
    set_mode(&strict, 0o700);
}

#[test]
fn existing_dir_not_tightened_when_not_default() {
    let dir = TempDir::new("keep");
    let own = dir.0.join("ningyo");
    std::fs::create_dir_all(&own).unwrap();
    set_mode(&own, 0o755);
    ensure_private_dir(&own, false).unwrap();
    assert_eq!(mode(&own), 0o755);
}

#[test]
fn symlinked_dir_is_not_tightened() {
    let dir = TempDir::new("symlink");
    let (real, link) = (dir.0.join("real"), dir.0.join("ningyo"));
    std::fs::create_dir_all(&real).unwrap();
    set_mode(&real, 0o755);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    ensure_private_dir(&link, true).unwrap();
    assert_eq!(mode(&real), 0o755);
}

#[test]
fn db_file_is_0600() {
    let dir = TempDir::new("dbmode");
    let path = dir.0.join("store.db");
    open_or_reset(&path, 1, false)
        .unwrap()
        .insert(&new_app(), 1)
        .unwrap();
    assert_eq!(mode(&path), 0o600);
}

// Called directly: SQLite itself deletes most stale sidecars during the failed open, so
// `open_or_reset` alone rarely meets any; this pins what happens to those that do survive.
#[test]
fn corrupt_sidecars_move_with_the_file() {
    let dir = TempDir::new("sidecars");
    let path = dir.0.join("store.db");
    std::fs::write(&path, b"garbage").unwrap();
    for ext in ["-journal", "-wal", "-shm"] {
        std::fs::write(dir.0.join(format!("store.db{ext}")), ext.as_bytes()).unwrap();
    }
    std::fs::write(dir.0.join("store.db-wal.corrupt-5"), b"older").unwrap();
    let moved = move_aside(&path, 5).unwrap();
    assert_eq!(moved, dir.0.join("store.db.corrupt-5-1"));
    // The older -wal evidence forces the whole set onto the next suffix.
    assert_eq!(
        std::fs::read(dir.0.join("store.db-wal.corrupt-5")).unwrap(),
        b"older"
    );
    assert_eq!(std::fs::read(&moved).unwrap(), b"garbage");
    for ext in ["-journal", "-wal", "-shm"] {
        assert_eq!(
            std::fs::read(dir.0.join(format!("store.db{ext}.corrupt-5-1"))).unwrap(),
            ext.as_bytes()
        );
        assert!(
            !dir.0.join(format!("store.db{ext}")).exists(),
            "{ext} must not stay behind"
        );
    }
}

#[test]
fn too_many_corrupt_copies_is_an_error() {
    let dir = TempDir::new("toomany");
    let path = dir.0.join("store.db");
    std::fs::write(&path, b"garbage").unwrap();
    std::fs::write(dir.0.join("store.db.corrupt-5"), b"").unwrap();
    for n in 1..MAX_CORRUPT_COPIES {
        std::fs::write(dir.0.join(format!("store.db.corrupt-5-{n}")), b"").unwrap();
    }
    assert!(matches!(move_aside(&path, 5), Err(StoreError::Sql(m)) if m.contains("too many")));
    assert_eq!(std::fs::read(&path).unwrap(), b"garbage");
}
