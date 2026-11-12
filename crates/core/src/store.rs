use crate::model::{Application, NewApplication, Question, Stage, Status};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    Corrupt,
    NotFound(i64),
    Sql(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Corrupt => f.write_str("store file is corrupt"),
            StoreError::NotFound(id) => write!(f, "application {id} not found"),
            StoreError::Sql(msg) => write!(f, "store error: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        match &e {
            rusqlite::Error::SqliteFailure(f, _)
                if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) =>
            {
                StoreError::Corrupt
            }
            _ => StoreError::Sql(e.to_string()),
        }
    }
}

const ALL_STAGES: [Stage; 9] = [
    Stage::Found,
    Stage::Matched,
    Stage::Tailoring,
    Stage::Ready,
    Stage::Submitted,
    Stage::Waiting,
    Stage::Interview,
    Stage::Rejected,
    Stage::Skipped,
];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS applications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    company TEXT NOT NULL,
    role TEXT NOT NULL,
    status_json TEXT NOT NULL,
    match_pct INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    submitted_at INTEGER,
    acknowledged INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS answers (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

const COLUMNS: &str =
    "id, company, role, status_json, match_pct, updated_at, submitted_at, acknowledged";

// Tagged string, not serde: `stage:<label>` or `needs:<resume label>|<key>|<prompt>`
// where `\` and `|` inside key/prompt are backslash-escaped.
fn encode_status(status: &Status) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('|', "\\|");
    match status {
        Status::InStage(s) => format!("stage:{}", s.label()),
        Status::NeedsYou { resume_at, question } => {
            format!("needs:{}|{}|{}", resume_at.label(), esc(&question.key), esc(&question.prompt))
        }
    }
}

fn stage_from_label(label: &str) -> Result<Stage, String> {
    ALL_STAGES
        .into_iter()
        .find(|s| s.label() == label)
        .ok_or_else(|| format!("unknown stage label {label:?}"))
}

fn split_unescaped(s: &str) -> Result<Vec<String>, String> {
    let (mut parts, mut cur) = (Vec::new(), String::new());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => cur.push(chars.next().ok_or("dangling escape in status")?),
            '|' => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    Ok(parts)
}

fn decode_status(s: &str) -> Result<Status, String> {
    if let Some(label) = s.strip_prefix("stage:") {
        return stage_from_label(label).map(Status::InStage);
    }
    let rest = s.strip_prefix("needs:").ok_or_else(|| format!("unknown status {s:?}"))?;
    match <[String; 3]>::try_from(split_unescaped(rest)?) {
        Ok([label, key, prompt]) => Ok(Status::NeedsYou {
            resume_at: stage_from_label(&label)?,
            question: Question { key, prompt },
        }),
        Err(_) => Err(format!("malformed needs status {s:?}")),
    }
}

fn read_application(row: &Row) -> rusqlite::Result<Application> {
    let raw: String = row.get(3)?;
    let status = decode_status(&raw).map_err(|msg| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, msg.into())
    })?;
    Ok(Application {
        id: row.get(0)?,
        company: row.get(1)?,
        role: row.get(2)?,
        status,
        match_pct: row.get(4)?,
        updated_at: row.get(5)?,
        submitted_at: row.get(6)?,
        acknowledged: row.get::<_, i64>(7)? != 0,
    })
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        Store::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Store, StoreError> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store, StoreError> {
        conn.execute_batch(SCHEMA)?;
        Ok(Store { conn })
    }

    pub fn insert(&self, new: &NewApplication, now: i64) -> Result<Application, StoreError> {
        let status = Status::InStage(Stage::Found);
        self.conn.execute(
            "INSERT INTO applications (company, role, status_json, match_pct, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![new.company, new.role, encode_status(&status), new.match_pct, now],
        )?;
        Ok(Application {
            id: self.conn.last_insert_rowid(),
            company: new.company.clone(),
            role: new.role.clone(),
            status,
            match_pct: new.match_pct,
            updated_at: now,
            submitted_at: None,
            acknowledged: false,
        })
    }

    pub fn list(&self) -> Result<Vec<Application>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM applications ORDER BY updated_at DESC, id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], read_application)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_status(&self, id: i64, status: &Status, now: i64) -> Result<Application, StoreError> {
        let is_submitted = *status == Status::InStage(Stage::Submitted);
        let changed = self.conn.execute(
            "UPDATE applications SET status_json = ?1, updated_at = ?2,
             submitted_at = CASE WHEN ?3 THEN COALESCE(submitted_at, ?2) ELSE submitted_at END
             WHERE id = ?4",
            params![encode_status(status), now, is_submitted, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(id));
        }
        let sql = format!("SELECT {COLUMNS} FROM applications WHERE id = ?1");
        Ok(self.conn.query_row(&sql, [id], read_application)?)
    }

    pub fn acknowledge(&self, id: i64) -> Result<(), StoreError> {
        match self.conn.execute("UPDATE applications SET acknowledged = 1 WHERE id = ?1", [id])? {
            0 => Err(StoreError::NotFound(id)),
            _ => Ok(()),
        }
    }

    pub fn save_answer(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO answers (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn answer(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM answers WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_running(&self, running: bool) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES ('running', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [if running { "1" } else { "0" }],
        )?;
        Ok(())
    }

    pub fn is_running(&self) -> Result<bool, StoreError> {
        let value: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = 'running'", [], |r| r.get(0))
            .optional()?;
        Ok(value.as_deref() != Some("0"))
    }
}

/// `PRAGMA quick_check` answers `ok` for a healthy file and one row per problem otherwise.
fn check_verdict(first_row: &str) -> Result<(), StoreError> {
    if first_row == "ok" { Ok(()) } else { Err(StoreError::Corrupt) }
}

/// First free `<name>.corrupt-<now>`, then `-1`, `-2`, ... so earlier evidence is never overwritten.
fn corrupt_target(path: &Path, now: i64) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let free = |suffix: String| path.with_file_name(format!("{name}.corrupt-{now}{suffix}"));
    (0..).map(|n| free(if n == 0 { String::new() } else { format!("-{n}") })).find(|p| !p.exists()).unwrap_or_else(|| free(String::new()))
}

/// Opens the store, creating missing parent directories. A file that is not a database or
/// fails `PRAGMA quick_check` is renamed aside (bytes kept) and replaced with a fresh store.
pub fn open_or_reset(path: &Path, now: i64) -> Result<Store, StoreError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Sql(format!("cannot create {}: {e}", dir.display())))?;
    }
    let opened = Store::open(path).and_then(|store| {
        let first: String = store.conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        check_verdict(&first).map(|()| store)
    });
    match opened {
        Err(StoreError::Corrupt) => {
            let moved = corrupt_target(path, now);
            std::fs::rename(path, &moved)
                .map_err(|e| StoreError::Sql(format!("cannot move corrupt store aside: {e}")))?;
            eprintln!(
                "warning: store at {} is corrupt; moved to {} and starting fresh",
                path.display(),
                moved.display()
            );
            Store::open(path)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::sample_applications;
    use std::path::PathBuf;

    fn new_app() -> NewApplication {
        NewApplication { company: "Kopi Studio".into(), role: "Designer".into(), match_pct: 90 }
    }

    fn salary_q() -> Question {
        Question { key: "salary".into(), prompt: "Expected salary?".into() }
    }

    /// Unique temp dir, removed on drop (also when a test panics).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir()
                .join(format!("ningyo-{name}-{}-{nanos}", std::process::id()));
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
        store.set_status(old.id, &Status::InStage(Stage::Matched), 300).unwrap();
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
        let status = Status::NeedsYou { resume_at: Stage::Tailoring, question: salary_q() };
        let returned = store.set_status(app.id, &status, 200).unwrap();
        assert_eq!(returned.status, status);
        assert_eq!(returned.updated_at, 200);
        assert_eq!(store.list().unwrap()[0].status, status);
    }

    #[test]
    fn status_encoding_round_trips_awkward_text() {
        let store = Store::open_in_memory().unwrap();
        let app = store.insert(&new_app(), 100).unwrap();
        for text in ["a|b", "\\", "\\|", "||", "x\\", "say \"hi\"\n'it's'", "|\\|\\\\|", "", "needs:a|b"] {
            let question = Question { key: text.into(), prompt: text.into() };
            let status = Status::NeedsYou { resume_at: Stage::Ready, question };
            store.set_status(app.id, &status, 200).unwrap();
            assert_eq!(store.list().unwrap()[0].status, status, "text {text:?}");
        }
    }

    #[test]
    fn submitted_at_set_once() {
        let store = Store::open_in_memory().unwrap();
        let app = store.insert(&new_app(), 100).unwrap();
        let submitted = store.set_status(app.id, &Status::InStage(Stage::Submitted), 200).unwrap();
        assert_eq!(submitted.submitted_at, Some(200));
        let waiting = store.set_status(app.id, &Status::InStage(Stage::Waiting), 300).unwrap();
        assert_eq!(waiting.submitted_at, Some(200));
        assert_eq!(waiting.updated_at, 300);
        let again = store.set_status(app.id, &Status::InStage(Stage::Submitted), 400).unwrap();
        assert_eq!(again.submitted_at, Some(200));
    }

    #[test]
    fn set_status_unknown_id_is_not_found() {
        let store = Store::open_in_memory().unwrap();
        let err = store.set_status(42, &Status::InStage(Stage::Matched), 1).unwrap_err();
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
        assert_eq!(store.answer("salary").unwrap(), Some("18.000.000".to_string()));
        store.save_answer("salary", "20.000.000").unwrap();
        assert_eq!(store.answer("salary").unwrap(), Some("20.000.000".to_string()));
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

        let store = open_or_reset(&path, 1234).unwrap();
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
        let store = open_or_reset(&path, 5).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn open_or_reset_creates_parent_dir() {
        let dir = TempDir::new("parent");
        let path = dir.0.join("a").join("b").join("store.db");
        let store = open_or_reset(&path, 1).unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(path.exists());
    }

    #[test]
    fn rename_target_collision_keeps_both_files() {
        let dir = TempDir::new("collide");
        let path = dir.0.join("store.db");
        for round in 0..3u8 {
            std::fs::write(&path, [b'x', round].repeat(300)).unwrap();
            open_or_reset(&path, 77).unwrap();
        }
        for (suffix, round) in [("", 0u8), ("-1", 1), ("-2", 2)] {
            let moved = dir.0.join(format!("store.db.corrupt-77{suffix}"));
            assert!(std::fs::read(&moved).unwrap() == [b'x', round].repeat(300), "{suffix}");
        }
    }

    #[test]
    fn quick_check_failure_is_corrupt() {
        let dir = TempDir::new("quick");
        let path = dir.0.join("store.db");
        let store = Store::open(&path).unwrap();
        for i in 0..300 {
            store.insert(&NewApplication { company: format!("Co {i}"), role: "x".repeat(80), match_pct: 1 }, i).unwrap();
        }
        drop(store);
        // Valid header and schema page, damaged table pages: only quick_check can notice.
        let mut bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() > 4096 * 4);
        bytes[4096 * 2..4096 * 4].fill(0xFF);
        std::fs::write(&path, &bytes).unwrap();
        assert!(Store::open(&path).is_ok(), "plain open does not notice the damage");

        let store = open_or_reset(&path, 9).unwrap();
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
}
