use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const SERVICE: &str = "ningyo";
const ACCOUNT: &str = "anthropic";
const NOT_FOUND: i32 = -25300;

pub fn env_key() -> Option<String> {
    std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
}

pub fn key() -> Result<Option<String>, String> {
    if let Some(key) = env_key() {
        return Ok(Some(key));
    }
    match get_generic_password(SERVICE, ACCOUNT) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(|s| (!s.trim().is_empty()).then_some(s))
            .map_err(|_| "Saved key is not valid text".into()),
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(_) => Err("Could not read the Claude key from Keychain".into()),
    }
}

pub fn save(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Enter a key before saving".into());
    }
    set_generic_password(SERVICE, ACCOUNT, key.as_bytes())
        .map_err(|_| "Could not save the Claude key to Keychain".into())
}

pub fn remove() -> Result<(), String> {
    match delete_generic_password(SERVICE, ACCOUNT) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == NOT_FOUND => Ok(()),
        Err(_) => Err("Could not remove the Claude key from Keychain".into()),
    }
}
