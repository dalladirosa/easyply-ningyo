//! Who the island talks to and how it proves it: the API token comes from
//! `CAREER_ISLAND_TOKEN`, the login keychain, or `~/.career-island/token`, put there
//! outside the app. Resolution is cheap; `sync` re-resolves every retry.

use career_core::Settings;

/// A usable API session: base URL + bearer token.
#[derive(Clone, Debug)]
pub struct Session {
    pub api_url: String,
    pub token: String,
}

const KEYCHAIN_SERVICE: &str = "career-island";
const KEYCHAIN_ACCOUNT: &str = "api-token";

/// Resolve a session: token from env → keychain → file; URL from
/// `CAREER_ISLAND_API_URL`, then `settings.server_url`, defaulting to the
/// local dev server.
pub fn resolve(settings: &Settings, home: Option<&std::path::Path>) -> Option<Session> {
    let token = std::env::var("CAREER_ISLAND_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .or_else(|| {
            // Demo sessions never touch the legacy keychain - probing it pops a
            // macOS prompt on unsigned dev binaries.
            if std::env::var("CAREER_ISLAND_DEMO").is_ok() { None } else { keychain_load() }
        })
        .or_else(|| file_load(home))?;
    let api_url = std::env::var("CAREER_ISLAND_API_URL")
        .ok()
        .filter(|u| !u.is_empty())
        .or_else(|| {
            let u = settings.server_url.trim_end_matches('/');
            (!u.is_empty()).then(|| u.to_string())
        })
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    Some(Session { api_url, token })
}

fn keychain_load() -> Option<String> {
    security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|t| !t.is_empty())
}

fn token_file(home: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    home.map(|h| h.join(".career-island").join("token"))
}

fn file_load(home: Option<&std::path::Path>) -> Option<String> {
    std::fs::read_to_string(token_file(home)?)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|t| !t.is_empty())
}
