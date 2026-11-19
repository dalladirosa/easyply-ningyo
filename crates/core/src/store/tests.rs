use super::*;
use std::path::PathBuf;

/// Unique temp dir, removed on drop (also when a test panics).
pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(name: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("ci-{name}-{}-{nanos}", std::process::id()));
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
fn answers_round_trip_and_overwrite() {
    let store = Store::open_in_memory().unwrap();
    store.save_answer("salary", "15 jt").unwrap();
    assert_eq!(store.answer("salary").unwrap().as_deref(), Some("15 jt"));
    store.save_answer("salary", "17 jt").unwrap();
    assert_eq!(store.answer("salary").unwrap().as_deref(), Some("17 jt"));
    assert_eq!(store.answer("missing").unwrap(), None);
}

#[test]
fn answers_lists_all_sorted_by_key() {
    let store = Store::open_in_memory().unwrap();
    store.save_answer("b", "2").unwrap();
    store.save_answer("a", "1").unwrap();
    let got = store.answers().unwrap();
    assert_eq!(
        got,
        vec![("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string())]
    );
}

#[test]
fn settings_round_trip_and_clear() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.setting("k").unwrap(), None);
    store.set_setting("k", "v").unwrap();
    assert_eq!(store.setting("k").unwrap().as_deref(), Some("v"));
    store.clear_setting("k").unwrap();
    assert_eq!(store.setting("k").unwrap(), None);
}

#[test]
fn running_defaults_true_and_persists() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.is_running().unwrap());
    store.set_running(false).unwrap();
    assert!(!store.is_running().unwrap());
    store.set_running(true).unwrap();
    assert!(store.is_running().unwrap());
}

#[test]
fn corrupt_file_is_moved_aside() {
    let t = TempDir::new("corrupt");
    let db = t.0.join("db.sqlite3");
    std::fs::write(&db, b"not a database").unwrap();
    let store = open_or_reset(&db, 42, false).unwrap();
    let moved = db.with_file_name("db.sqlite3.corrupt-42");
    assert!(moved.exists());
    // The fresh store works.
    store.set_setting("ok", "1").unwrap();
}

#[test]
fn open_or_reset_keeps_a_healthy_file() {
    let t = TempDir::new("healthy");
    let db = t.0.join("db.sqlite3");
    Store::open(&db).unwrap().set_setting("k", "v").unwrap();
    open_or_reset(&db, 42, false).unwrap();
    assert!(!db.with_file_name("db.sqlite3.corrupt-42").exists());
    let store = Store::open(&db).unwrap();
    assert_eq!(store.setting("k").unwrap().as_deref(), Some("v"));
}

#[test]
fn open_or_reset_creates_parent_dir() {
    let t = TempDir::new("parents");
    let db = t.0.join("deep/nested/db.sqlite3");
    open_or_reset(&db, 42, false).unwrap();
    assert!(db.exists());
}

#[test]
fn rename_target_collision_keeps_both_files() {
    let t = TempDir::new("collision");
    let db = t.0.join("db.sqlite3");
    let target = db.with_file_name("db.sqlite3.corrupt-42");
    std::fs::write(&target, b"earlier evidence").unwrap();
    std::fs::write(&db, b"corrupt").unwrap();
    open_or_reset(&db, 42, false).unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"earlier evidence"
    );
    assert!(db.with_file_name("db.sqlite3.corrupt-42-1").exists());
}

#[test]
fn quick_check_failure_is_corrupt() {
    let t = TempDir::new("badpage");
    let db = t.0.join("db.sqlite3");
    std::fs::write(&db, b"SQLite format 3\0").unwrap();
    let mut f = std::fs::OpenOptions::new().write(true).open(&db).unwrap();
    use std::io::{Seek, SeekFrom, Write};
    f.set_len(4096).unwrap();
    f.seek(SeekFrom::Start(2000)).unwrap();
    f.write_all(&[0xde, 0xad, 0xbe, 0xef]).unwrap();
    drop(f);
    // quick_check on a 4KB truncated/corrupt file fails → moved aside, fresh store opens.
    open_or_reset(&db, 42, false).unwrap();
    assert!(std::fs::read_dir(&t.0).unwrap().any(|e| {
        e.unwrap().file_name().to_string_lossy().contains("corrupt-42")
    }));
}

#[test]
fn not_found_names_no_table() {
    // Deleting a missing key is a no-op, not an error.
    let store = Store::open_in_memory().unwrap();
    store.clear_setting("never-set").unwrap();
}
