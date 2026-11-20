//! Where the database lives, and whether that choice permits dev sample data.

use std::ffi::OsString;
use std::path::PathBuf;

/// Where the path came from; it decides directory tightening and seeding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbSource {
    /// `NINGYO_DB` (dev and tests).
    Override,
    /// `<home>/Library/Application Support/ningyo/ningyo.sqlite3`.
    Default,
}

/// `NINGYO_DB` or the default path. A set-but-empty override is an error (it must not silently
/// fall through to the real database); an empty or relative `HOME` counts as unset, so the
/// database can never land in the current directory.
pub fn resolve_db_path(
    override_db: Option<OsString>,
    home: Option<OsString>,
) -> Result<(PathBuf, DbSource), &'static str> {
    if let Some(path) = override_db {
        if path.is_empty() {
            return Err("NINGYO_DB is set but empty; unset it or give a database file path");
        }
        return Ok((PathBuf::from(path), DbSource::Override));
    }
    let home = home.map(PathBuf::from).filter(|h| h.is_absolute());
    home.map(|h| {
        (
            h.join("Library/Application Support/ningyo/ningyo.sqlite3"),
            DbSource::Default,
        )
    })
    .ok_or("no absolute HOME; set NINGYO_DB to choose a database file")
}

/// Reads the environment; prints one line and exits 1 when no usable path exists.
pub fn db_path() -> (PathBuf, DbSource) {
    resolve_db_path(std::env::var_os("NINGYO_DB"), std::env::var_os("HOME")).unwrap_or_else(|why| {
        eprintln!("ningyo: {why}");
        std::process::exit(1);
    })
}

/// Sample data goes only into an explicit `NINGYO_DB` file, never into the real database.
pub fn seed_allowed(source: DbSource, seed_env: Option<&str>) -> bool {
    source == DbSource::Override && seed_env == Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn home_empty_is_unset() {
        assert!(resolve_db_path(None, os("")).is_err());
        assert!(resolve_db_path(None, None).is_err());
    }

    #[test]
    fn home_relative_is_unset() {
        assert!(resolve_db_path(None, os("home/me")).is_err());
        assert!(resolve_db_path(None, os(".")).is_err());
    }

    #[test]
    fn env_override_wins() {
        let (db, source) = resolve_db_path(os("/x/y.sqlite3"), os("/Users/me")).unwrap();
        assert_eq!(
            (db, source),
            (PathBuf::from("/x/y.sqlite3"), DbSource::Override)
        );
        // The override needs no HOME at all.
        let (db, _) = resolve_db_path(os("/x/y.sqlite3"), None).unwrap();
        assert_eq!(db, PathBuf::from("/x/y.sqlite3"));
    }

    #[test]
    fn empty_override_is_an_error() {
        assert!(resolve_db_path(os(""), None).is_err());
        assert!(resolve_db_path(os(""), os("/Users/me")).is_err());
    }

    #[test]
    fn absolute_home_gives_the_application_support_path() {
        let (db, source) = resolve_db_path(None, os("/Users/me")).unwrap();
        assert_eq!(
            db,
            PathBuf::from("/Users/me/Library/Application Support/ningyo/ningyo.sqlite3")
        );
        assert_eq!(source, DbSource::Default);
    }

    #[test]
    fn seed_refused_for_default_path() {
        assert!(!seed_allowed(DbSource::Default, Some("1")));
        assert!(!seed_allowed(DbSource::Default, None));
    }

    #[test]
    fn seed_needs_override_and_the_flag() {
        assert!(seed_allowed(DbSource::Override, Some("1")));
        assert!(!seed_allowed(DbSource::Override, None));
        assert!(!seed_allowed(DbSource::Override, Some("0")));
    }
}
