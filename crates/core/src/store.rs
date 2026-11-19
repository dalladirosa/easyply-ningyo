use rusqlite::{Connection, ErrorCode, OptionalExtension};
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
            StoreError::NotFound(id) => write!(f, "record {id} not found"),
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

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS answers (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS facts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    org TEXT,
    title TEXT,
    dates TEXT,
    parent INTEGER,
    text TEXT NOT NULL,
    source TEXT NOT NULL,
    user_owned INTEGER NOT NULL DEFAULT 0,
    differs INTEGER NOT NULL DEFAULT 0,
    answers TEXT
);
CREATE TABLE IF NOT EXISTS tombstones (key TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS tailorings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL,
    company TEXT NOT NULL,
    role TEXT NOT NULL,
    post TEXT NOT NULL,
    requirements_json TEXT NOT NULL,
    cv_json TEXT NOT NULL,
    removed_json TEXT NOT NULL,
    skipped_json TEXT NOT NULL
);";

/// Stores made before `facts.answers` existed get the column.
fn add_answers_column(conn: &Connection) -> Result<(), StoreError> {
    let has = conn
        .prepare("SELECT 1 FROM pragma_table_info('facts') WHERE name = 'answers'")?
        .exists([])?;
    if !has {
        conn.execute_batch("ALTER TABLE facts ADD COLUMN answers TEXT")?;
    }
    Ok(())
}

pub struct Store {
    pub(crate) conn: Connection,
}

impl Store {
    /// The file is created owner-only (0600), never briefly world-readable.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let restrict_err =
            |e: std::io::Error| StoreError::Sql(format!("cannot restrict {}: {e}", path.display()));
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(path)
            .map_err(restrict_err)?;
        let store = Store::init(Connection::open(path)?)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(restrict_err)?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Store, StoreError> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store, StoreError> {
        conn.execute_batch(SCHEMA)?;
        add_answers_column(&conn)?;
        Ok(Store { conn })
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
            .query_row("SELECT value FROM answers WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Every saved answer as (key, value), sorted by key.
    pub fn answers(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM answers ORDER BY key")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn clear_setting(&self, key: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn set_running(&self, running: bool) -> Result<(), StoreError> {
        self.set_setting("running", if running { "1" } else { "0" })
    }

    pub fn is_running(&self) -> Result<bool, StoreError> {
        Ok(self.setting("running")?.as_deref() != Some("0"))
    }

    /// Whether the legacy profile tables still hold rows (pre-migration check).
    /// Answers count too: they migrate into `told` facts' `answers` field.
    pub fn has_legacy_profile(&self) -> Result<bool, StoreError> {
        let count = |table: &str| -> i64 {
            self.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or(0)
        };
        Ok(count("facts") + count("tombstones") + count("answers") > 0)
    }

    /// Drop the legacy profile tables after a successful upload (M2.9). The
    /// `settings` table stays — it is still the app's config store.
    pub fn drop_legacy_profile(&self) -> Result<(), StoreError> {
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS facts; \
             DROP TABLE IF EXISTS tombstones; \
             DROP TABLE IF EXISTS answers;",
        )?;
        Ok(())
    }
}

/// `PRAGMA quick_check` answers `ok` for a healthy file and one row per problem otherwise.
fn check_verdict(first_row: &str) -> Result<(), StoreError> {
    if first_row == "ok" {
        Ok(())
    } else {
        Err(StoreError::Corrupt)
    }
}

const SIDECARS: [&str; 4] = ["", "-journal", "-wal", "-shm"];
const MAX_CORRUPT_COPIES: u32 = 1000;

/// Creates `path` (and missing parents) with mode 0700. An existing directory is left alone
/// unless `tighten_existing` (the caller vouches it is the app's own default directory); then a
/// group/other-accessible mode becomes 0700. Symlinks and non-directories are never touched.
pub fn ensure_private_dir(path: &Path, tighten_existing: bool) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path),
        Err(e) => Err(e),
        Ok(meta) => {
            if tighten_existing && meta.is_dir() && meta.permissions().mode() & 0o077 != 0 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
    }
}

/// `<file><ext><suffix>` next to `path`.
fn sibling(path: &Path, ext: &str, suffix: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{ext}{suffix}"))
}

/// First `.corrupt-<now>`, `.corrupt-<now>-1`, ... under which neither the file nor any sidecar
/// would overwrite earlier evidence.
fn corrupt_suffix(path: &Path, now: i64) -> Result<String, StoreError> {
    (0..MAX_CORRUPT_COPIES)
        .map(|n| {
            if n == 0 {
                format!(".corrupt-{now}")
            } else {
                format!(".corrupt-{now}-{n}")
            }
        })
        .find(|suffix| {
            SIDECARS
                .iter()
                .all(|ext| !sibling(path, ext, suffix).exists())
        })
        .ok_or_else(|| StoreError::Sql("too many .corrupt files".into()))
}

/// Moves the file and its `-journal`/`-wal`/`-shm` sidecars aside together, so a stale journal
/// can never be replayed into the fresh database. Returns the moved main file.
fn move_aside(path: &Path, now: i64) -> Result<PathBuf, StoreError> {
    let suffix = corrupt_suffix(path, now)?;
    for ext in SIDECARS.iter().rev() {
        let from = sibling(path, ext, "");
        if from.exists() {
            std::fs::rename(&from, sibling(path, ext, &suffix))
                .map_err(|e| StoreError::Sql(format!("cannot move corrupt store aside: {e}")))?;
        }
    }
    Ok(sibling(path, "", &suffix))
}

/// Opens the store, creating missing parent directories (see `ensure_private_dir`). A file that
/// is not a database or fails `PRAGMA quick_check` is renamed aside and replaced by a fresh store.
pub fn open_or_reset(
    path: &Path,
    now: i64,
    tighten_existing_dir: bool,
) -> Result<Store, StoreError> {
    if let Some(dir) = path.parent() {
        ensure_private_dir(dir, tighten_existing_dir)
            .map_err(|e| StoreError::Sql(format!("cannot create {}: {e}", dir.display())))?;
    }
    let opened = Store::open(path).and_then(|store| {
        let first: String = store
            .conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        check_verdict(&first).map(|()| store)
    });
    match opened {
        Err(StoreError::Corrupt) => {
            let moved = move_aside(path, now)?;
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
mod file_tests;
#[cfg(test)]
mod tests;
