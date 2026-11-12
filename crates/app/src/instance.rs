//! Single-instance guard: an advisory exclusive `flock` on `ningyo.lock` next to the database.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const LOCK_FILE: &str = "ningyo.lock";

#[derive(Debug)]
pub enum LockError {
    AlreadyRunning,
    Io(std::io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::AlreadyRunning => f.write_str("another Ningyo is already running"),
            LockError::Io(e) => write!(f, "cannot take the instance lock: {e}"),
        }
    }
}

/// Holds the lock while alive; the OS also releases it if the process dies.
#[derive(Debug)]
pub struct InstanceLock(#[allow(dead_code)] File);

/// `tighten_existing`: see `ningyo_core::ensure_private_dir`; true only for the default app directory.
pub fn acquire_instance_lock(
    dir: &Path,
    tighten_existing: bool,
) -> Result<InstanceLock, LockError> {
    ningyo_core::ensure_private_dir(dir, tighten_existing).map_err(LockError::Io)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .mode(0o600)
        .write(true)
        .open(dir.join(LOCK_FILE))
        .map_err(LockError::Io)?;
    // SAFETY: `file` owns a valid open descriptor for the whole call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(InstanceLock(file));
    }
    let err = std::io::Error::last_os_error();
    if err.kind() == std::io::ErrorKind::WouldBlock {
        Err(LockError::AlreadyRunning)
    } else {
        Err(LockError::Io(err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ningyo-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_lock_in_same_dir_is_refused() {
        let dir = temp_dir("same");
        let _first = acquire_instance_lock(&dir, false).unwrap();
        assert!(matches!(
            acquire_instance_lock(&dir, false),
            Err(LockError::AlreadyRunning)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_is_released_when_guard_drops() {
        let dir = temp_dir("drop");
        drop(acquire_instance_lock(&dir, false).unwrap());
        assert!(acquire_instance_lock(&dir, false).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_file_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let _lock = acquire_instance_lock(&dir, false).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join(LOCK_FILE)), 0o600);
        assert_eq!(mode(&dir), 0o700);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_dir_is_tightened_only_when_asked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("tighten");
        std::fs::create_dir_all(&dir).unwrap();
        let set = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        let mode = || std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        set(0o755);
        drop(acquire_instance_lock(&dir, false).unwrap());
        assert_eq!(mode(), 0o755);
        drop(acquire_instance_lock(&dir, true).unwrap());
        assert_eq!(mode(), 0o700);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_in_different_dir_is_independent() {
        let (a, b) = (temp_dir("a"), temp_dir("b"));
        let _first = acquire_instance_lock(&a, false).unwrap();
        assert!(acquire_instance_lock(&b, false).is_ok());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }
}
