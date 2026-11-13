//! Store tests that touch files and folders: permissions and corrupt copies.

use super::tests::{new_app, TempDir};
use super::*;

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
fn list_skips_undecodable_rows() {
    let store = Store::open_in_memory().unwrap();
    let a = store.insert(&new_app(), 1).unwrap();
    let b = store.insert(&new_app(), 2).unwrap();
    store
        .conn
        .execute(
            "UPDATE applications SET status_json = 'garbage' WHERE id = ?1",
            [b.id],
        )
        .unwrap();
    let apps = store.list().unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].id, a.id);
}

#[test]
fn new_db_file_is_0600() {
    let dir = TempDir::new("newdb");
    let path = dir.0.join("fresh.db");
    open_or_reset(&path, 1, false).unwrap();
    assert_eq!(mode(&path), 0o600);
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
