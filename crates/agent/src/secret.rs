//! API-key handling: the `Secret` wrapper and where keys come from.

use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// An API key. The only way to read it is `expose`; it never prints.
pub struct Secret(String);

impl Secret {
    pub fn new(s: String) -> Option<Secret> {
        let t = s.trim();
        (!t.is_empty()).then(|| Secret(t.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Never carries file contents or key material, only codes and kinds.
#[derive(Debug, PartialEq, Eq)]
pub enum SecretError {
    Keychain(i32),
    Io(std::io::ErrorKind),
    Format,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::Keychain(code) => write!(f, "Keychain error (status {code})"),
            SecretError::Io(kind) => write!(f, "could not read the key file ({kind})"),
            SecretError::Format => f.write_str("the key file is not in a format I recognise"),
        }
    }
}

impl std::error::Error for SecretError {}

pub fn key_from_env() -> Option<Secret> {
    Secret::new(std::env::var("COMMAND_CODE_API_KEY").ok()?)
}

pub fn auth_json_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".commandcode").join("auth.json")
}

/// Field names follow patlux/pi-commandcode-provider, `src/api-key.ts`
/// `getConfiguredApiKey` (lines 62-78), which reads the same file: a string
/// `apiKey`, or `commandcode` / `command-code` as either a string or an
/// object `{"type": "oauth"|"api", "access"|"key": ...}`. Same precedence.
pub fn read_auth_json(path: &Path) -> Result<Option<Secret>, SecretError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(SecretError::Io(e.kind())),
    };
    let json: Value = serde_json::from_str(&text).map_err(|_| SecretError::Format)?;
    let obj = json.as_object().ok_or(SecretError::Format)?;
    let from_string = |name: &str| obj.get(name).and_then(Value::as_str);
    let from_credential = |name: &str| {
        let cred = obj.get(name)?.as_object()?;
        let field = |f: &str| cred.get(f).and_then(Value::as_str);
        match field("type") {
            Some("oauth") => field("access"),
            Some("api") => field("key"),
            _ => field("access").or_else(|| field("key")),
        }
    };
    let found = [
        from_string("apiKey"),
        from_string("commandcode"),
        from_credential("commandcode"),
        from_string("command-code"),
        from_credential("command-code"),
    ]
    .into_iter()
    .flatten()
    .find_map(|k| Secret::new(k.to_owned()));
    Ok(found)
}

/// macOS login Keychain storage (generic password).
pub mod keychain {
    use super::{Secret, SecretError};
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    const SERVICE: &str = "ningyo";
    const ACCOUNT: &str = "provider-key";
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    pub fn load() -> Result<Option<Secret>, SecretError> {
        load_account(ACCOUNT)
    }

    pub fn save(secret: &Secret) -> Result<(), SecretError> {
        save_account(ACCOUNT, secret)
    }

    pub fn delete() -> Result<(), SecretError> {
        delete_account(ACCOUNT)
    }

    fn load_account(account: &str) -> Result<Option<Secret>, SecretError> {
        match get_generic_password(SERVICE, account) {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok().and_then(Secret::new)),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(e) => Err(SecretError::Keychain(e.code())),
        }
    }

    fn save_account(account: &str, secret: &Secret) -> Result<(), SecretError> {
        set_generic_password(SERVICE, account, secret.expose().as_bytes())
            .map_err(|e| SecretError::Keychain(e.code()))
    }

    fn delete_account(account: &str) -> Result<(), SecretError> {
        match delete_generic_password(SERVICE, account) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(e) => Err(SecretError::Keychain(e.code())),
        }
    }

    /// Touches the real login Keychain: run by hand only (Task 13).
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore]
        fn keychain_round_trip() {
            let account = "provider-key-test";
            let dummy = Secret::new("dummy-not-a-key".into()).unwrap();
            save_account(account, &dummy).unwrap();
            assert_eq!(
                load_account(account).unwrap().unwrap().expose(),
                "dummy-not-a-key"
            );
            delete_account(account).unwrap();
            assert!(load_account(account).unwrap().is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, contents: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("career-agent-{}-{name}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn debug_hides_secret() {
        let s = Secret::new("sk-test-123".into());
        assert!(!format!("{s:?}").contains("sk-test"));
        assert_eq!(format!("{:?}", s.unwrap()), "Secret(***)");
    }

    #[test]
    fn empty_secret_is_none() {
        assert!(Secret::new("  \n".into()).is_none());
        assert_eq!(Secret::new(" k ".into()).unwrap().expose(), "k");
    }

    #[test]
    fn auth_json_reads_key_field() {
        let p = temp_file("flat.json", r#"{"apiKey":"sk-fake-1"}"#);
        assert_eq!(read_auth_json(&p).unwrap().unwrap().expose(), "sk-fake-1");
        let p = temp_file("cli.json", r#"{"command-code":"sk-fake-2"}"#);
        assert_eq!(read_auth_json(&p).unwrap().unwrap().expose(), "sk-fake-2");
        let p = temp_file(
            "api.json",
            r#"{"commandcode":{"type":"api","key":"sk-fake-3"}}"#,
        );
        assert_eq!(read_auth_json(&p).unwrap().unwrap().expose(), "sk-fake-3");
        let p = temp_file("none.json", r#"{"other":"x"}"#);
        assert!(read_auth_json(&p).unwrap().is_none());
    }

    #[test]
    fn auth_json_missing_is_none() {
        let p = std::env::temp_dir().join("career-agent-does-not-exist.json");
        assert!(read_auth_json(&p).unwrap().is_none());
    }

    #[test]
    fn auth_json_garbage_is_format_error_without_contents() {
        let p = temp_file("garbage.json", "sk-garbage-secret {{{");
        let err = read_auth_json(&p).unwrap_err();
        assert_eq!(err, SecretError::Format);
        assert!(!err.to_string().contains("garbage"));
        assert!(!format!("{err:?}").contains("garbage"));
    }
}
