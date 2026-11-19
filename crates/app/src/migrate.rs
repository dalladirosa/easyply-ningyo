//! One-time copy of Ningyo's data into the Career Island directory.

use career_core::ensure_private_dir;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

/// Directory next to `Library/Application Support` that the old app used.
const LEGACY_DIR: &str = "ningyo";
const LEGACY_DB: &str = "ningyo.sqlite3";
/// SQLite journal files that carry uncommitted data; copied only when present.
const SIDECARS: [&str; 2] = ["-wal", "-shm"];


/// Copies the legacy database into `db_path`'s directory once. Returns `true` when a copy
/// happened. Never overwrites an existing `db_path`, and leaves the legacy files untouched.
/// Errors are the caller's to log; a failed copy must still leave a usable state (the caller
/// opens a fresh store).
pub fn run(db_path: &Path, home: Option<&OsStr>) -> io::Result<bool> {
    let Some(home) = home else {
        return Ok(false);
    };
    let home = PathBuf::from(home);
    if !home.is_absolute() {
        return Ok(false);
    }
    let legacy_dir = home.join("Library/Application Support").join(LEGACY_DIR);
    copy_once(db_path, &legacy_dir)
}

/// The copy, split out for tests: copies `legacy_dir/ningyo.sqlite3` plus any `-wal`/`-shm`
/// sidecars to `db_path` and its siblings. `false` when `db_path` already exists or there is
/// nothing to copy.
fn copy_once(db_path: &Path, legacy_dir: &Path) -> io::Result<bool> {
    let legacy_db = legacy_dir.join(LEGACY_DB);
    if db_path.exists() || !legacy_db.exists() {
        return Ok(false);
    }
    let dir = db_path.parent().unwrap_or_else(|| Path::new("."));
    ensure_private_dir(dir, true)?;
    copy_0600(&legacy_db, db_path)?;
    for suffix in SIDECARS {
        let from = sidecar(&legacy_db, suffix);
        if from.exists() {
            copy_0600(&from, &sidecar(db_path, suffix))?;
        }
    }
    Ok(true)
}

/// `path` with `suffix` appended to the file name (`ningyo.sqlite3` + `-wal`).
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Copies and then forces mode 0600 regardless of the source's permissions.
fn copy_0600(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(name: &str) -> (TempDir, PathBuf, PathBuf) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("ci-migrate-{name}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let legacy = root.join("Library/Application Support").join(LEGACY_DIR);
        std::fs::create_dir_all(&legacy).unwrap();
        let new_dir = root.join("Library/Application Support").join("career-island");
        (TempDir(root), new_dir.join("career-island.sqlite3"), legacy)
    }

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn copies_database_and_sidecars_once() {
        let (_t, new_db, legacy) = dirs("copy");
        std::fs::write(legacy.join(LEGACY_DB), b"db").unwrap();
        std::fs::write(sidecar(&legacy.join(LEGACY_DB), "-wal"), b"wal").unwrap();
        // No -shm: a checkpointed database has none, and it must not be required.

        assert!(copy_once(&new_db, &legacy).unwrap());
        assert_eq!(std::fs::read(&new_db).unwrap(), b"db");
        assert_eq!(std::fs::read(sidecar(&new_db, "-wal")).unwrap(), b"wal");
        assert_eq!(mode(&new_db), 0o600);
        assert_eq!(mode(new_db.parent().unwrap()), 0o700);
        // The old files stay.
        assert_eq!(std::fs::read(legacy.join(LEGACY_DB)).unwrap(), b"db");

        // A second start does not copy again.
        std::fs::write(&new_db, b"newer").unwrap();
        assert!(!copy_once(&new_db, &legacy).unwrap());
        assert_eq!(std::fs::read(&new_db).unwrap(), b"newer");
    }

    #[test]
    fn an_existing_new_database_is_never_overwritten() {
        let (_t, new_db, legacy) = dirs("keep");
        std::fs::create_dir_all(new_db.parent().unwrap()).unwrap();
        std::fs::write(&new_db, b"mine").unwrap();
        std::fs::write(legacy.join(LEGACY_DB), b"db").unwrap();
        assert!(!copy_once(&new_db, &legacy).unwrap());
        assert_eq!(std::fs::read(&new_db).unwrap(), b"mine");
    }

    #[test]
    fn nothing_to_copy_is_a_noop() {
        let (_t, new_db, legacy) = dirs("empty");
        let _ = legacy; // legacy dir exists but holds no database
        assert!(!copy_once(&new_db, &legacy).unwrap());
        assert!(!new_db.exists());
    }
}
