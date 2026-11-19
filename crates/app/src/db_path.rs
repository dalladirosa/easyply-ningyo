//! Where the database lives.

use std::ffi::OsString;
use std::path::PathBuf;

/// Where the path came from; it decides directory tightening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbSource {
    /// `CAREER_ISLAND_DB` (dev and tests).
    Override,
    /// `<home>/Library/Application Support/career-island/career-island.sqlite3`.
    Default,
}

/// `CAREER_ISLAND_DB` or the default path. A set-but-empty override is an error (it must not silently
/// fall through to the real database); an empty or relative `HOME` counts as unset, so the
/// database can never land in the current directory.
pub fn resolve_db_path(
    override_db: Option<OsString>,
    home: Option<OsString>,
) -> Result<(PathBuf, DbSource), &'static str> {
    if let Some(path) = override_db {
        if path.is_empty() {
            return Err("CAREER_ISLAND_DB is set but empty; unset it or give a database file path");
        }
        return Ok((PathBuf::from(path), DbSource::Override));
    }
    let home = home.map(PathBuf::from).filter(|h| h.is_absolute());
    home.map(|h| {
        (
            h.join("Library/Application Support/career-island/career-island.sqlite3"),
            DbSource::Default,
        )
    })
    .ok_or("no absolute HOME; set CAREER_ISLAND_DB to choose a database file")
}

/// Reads the environment; prints one line and exits 1 when no usable path exists.
pub fn db_path() -> (PathBuf, DbSource) {
    resolve_db_path(
        std::env::var_os("CAREER_ISLAND_DB"),
        std::env::var_os("HOME"),
    )
    .unwrap_or_else(|why| {
        eprintln!("career-island: {why}");
        std::process::exit(1);
    })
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
    }

    #[test]
    fn home_relative_is_unset() {
        assert!(resolve_db_path(None, os("relative/home")).is_err());
    }

    #[test]
    fn env_override_wins() {
        let (path, source) =
            resolve_db_path(os("/tmp/ci.sqlite3"), os("/home/me")).expect("override");
        assert_eq!(path.to_str().unwrap(), "/tmp/ci.sqlite3");
        assert_eq!(source, DbSource::Override);
    }

    #[test]
    fn empty_override_is_an_error() {
        assert!(resolve_db_path(os(""), os("/home/me")).is_err());
    }

    #[test]
    fn absolute_home_gives_the_application_support_path() {
        let (path, source) = resolve_db_path(None, os("/Users/me")).expect("home");
        assert_eq!(
            path,
            PathBuf::from(
                "/Users/me/Library/Application Support/career-island/career-island.sqlite3"
            )
        );
        assert_eq!(source, DbSource::Default);
    }
}
