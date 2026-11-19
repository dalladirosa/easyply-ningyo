//! Who the island talks to and how it proves it. M2.7: the API token lives in
//! the login keychain (or `CAREER_ISLAND_TOKEN` for dev); M2.8 writes it during
//! onboarding. Resolution is cheap; `sync` re-resolves every retry.

use career_core::Settings;

/// A usable API session: base URL + bearer token.
#[derive(Clone, Debug)]
pub struct Session {
    pub api_url: String,
    pub token: String,
}

/// Where the token came from, in priority order.
#[allow(dead_code)] // M2.8 onboarding surfaces the source in its debug UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSource {
    /// `CAREER_ISLAND_TOKEN` (dev, tests).
    Env,
    /// Login keychain, service `career-island` / account `api-token`.
    Keychain,
    /// `~/.career-island/token` — escape hatch when keychain is unavailable.
    File,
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


/// Persist the token where `resolve` will find it. Keychain first; falls back
/// to the file with 0600 permissions when keychain write fails.
#[allow(dead_code)] // M2.8 onboarding calls this after sign-in.
pub fn store_token(token: &str, home: Option<&std::path::Path>) -> Result<(), String> {
    match keychain_save(token) {
        Ok(()) => Ok(()),
        Err(e) => {
            eprintln!("session: keychain save failed ({e}); using token file");
            file_save(token, home)
        }
    }
}

/// Remove every stored token (sign-out).
#[allow(dead_code)] // M2.8 onboarding.
pub fn clear(home: Option<&std::path::Path>) {
    keychain_delete();
    if let Some(p) = token_file(home) {
        let _ = std::fs::remove_file(p);
    }
}

fn keychain_load() -> Option<String> {
    security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|t| !t.is_empty())
}

fn keychain_save(token: &str) -> Result<(), String> {
    security_framework::passwords::set_generic_password(
        KEYCHAIN_SERVICE,
        KEYCHAIN_ACCOUNT,
        token.as_bytes(),
    )
    .map_err(|e| format!("keychain: {e}"))
}

fn keychain_delete() {
    let _ = security_framework::passwords::delete_generic_password(
        KEYCHAIN_SERVICE,
        KEYCHAIN_ACCOUNT,
    );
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

fn file_save(token: &str, home: Option<&std::path::Path>) -> Result<(), String> {
    let path = token_file(home).ok_or("no HOME for token file")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, token).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}
