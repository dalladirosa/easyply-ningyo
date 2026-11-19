//! Connection logic: building the provider and the Test connection checks. No UI here.

use career_agent::openai::OpenAiCompatible;
use career_agent::provider::{ChatRequest, Provider, ProviderError};
use career_agent::secret::{key_from_env, keychain, Secret, SecretError};
use career_core::Settings;
use std::time::Duration;

/// A tiny one-page PDF whose only text is `PROBE_TOKEN`: the model can only say it by reading the PDF.
const PROBE_PDF: &[u8] = include_bytes!("../../../agent/tests/fixtures/probe.pdf");
const PROBE_TOKEN: &str = "PIPPROBE7Q";
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
pub enum ConnectionError {
    NoKey,
    BadUrl,
    Keychain(SecretError),
}

impl std::fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectionError::NoKey => {
                f.write_str("No key yet. Paste one or use the Command Code login.")
            }
            ConnectionError::BadUrl => f.write_str("The API address must start with https://"),
            ConnectionError::Keychain(e) => write!(f, "{e}"),
        }
    }
}

/// Only `https://` carries a key; plain http is allowed for this machine (tests and dev).
pub fn valid_base_url(s: &str) -> bool {
    let s = s.trim();
    // '@' would let `http://localhost:1@evil.example` pass the prefix check with another host.
    if s.contains(['@', ' ', '\t']) {
        return false;
    }
    if let Some(rest) = s.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with(['/', ':']);
    }
    ["http://127.0.0.1", "http://localhost"].iter().any(|p| {
        s.strip_prefix(p)
            .is_some_and(|r| r.is_empty() || r.starts_with([':', '/']))
    })
}

/// The pure part of `make_provider`: the Keychain key wins, then the environment.
pub fn provider_from(
    settings: &Settings,
    stored: Result<Option<Secret>, SecretError>,
    env: Option<Secret>,
) -> Result<OpenAiCompatible, ConnectionError> {
    if !valid_base_url(&settings.provider_base_url) {
        return Err(ConnectionError::BadUrl);
    }
    let key = match stored {
        Ok(Some(k)) => k,
        Ok(None) => env.ok_or(ConnectionError::NoKey)?,
        Err(e) => env.ok_or(ConnectionError::Keychain(e))?,
    };
    Ok(OpenAiCompatible::new(
        settings.provider_base_url.clone(),
        settings.provider_model.clone(),
        key,
    ))
}

/// Touches the Keychain: call it from a background job, never the main thread.
pub fn make_provider(settings: &Settings) -> Result<OpenAiCompatible, ConnectionError> {
    // An env-supplied key wins outright - skip the keychain read so demo sessions
    // never pop a macOS prompt.
    let keychain_result = if key_from_env().is_some() || std::env::var("CAREER_ISLAND_DEMO").is_ok() {
        Ok(None)
    } else {
        keychain::load()
    };
    provider_from(settings, keychain_result, key_from_env())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestReport {
    /// The model is listed and answered a structured request.
    pub connected: bool,
    /// `None` when the PDF check did not run or could not tell (for example a network error).
    pub pdf_capable: Option<bool>,
    pub message: String,
    /// Completion requests that actually went out.
    pub completion_sends: u32,
}

fn probe(user: &str, pdf: Option<Vec<u8>>) -> ChatRequest {
    ChatRequest {
        system: "You are a connection check. Answer with JSON only.".into(),
        user: user.into(),
        pdf,
        schema_name: "ci_probe",
        schema: serde_json::json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"],
            "additionalProperties": false
        }),
        timeout: PROBE_TIMEOUT,
    }
}

fn answer_text(raw: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    v["text"].as_str().map(str::to_owned)
}

fn failed(message: impl Into<String>) -> TestReport {
    TestReport {
        connected: false,
        pdf_capable: None,
        message: message.into(),
        completion_sends: 0,
    }
}

/// Checks that `model` is listed, answers a schema-only request, and (only then) reads a PDF.
pub fn test_connection(p: &dyn Provider, models: Vec<String>, model: &str) -> TestReport {
    let before = p.completion_sends();
    let report = run_probes(p, models, model);
    let sends = p.completion_sends().saturating_sub(before);
    let message = match sends {
        0 => report.message,
        n => format!("{} ({n} calls)", report.message),
    };
    TestReport {
        message,
        completion_sends: sends,
        ..report
    }
}

fn run_probes(p: &dyn Provider, models: Vec<String>, model: &str) -> TestReport {
    if !models.iter().any(|m| m == model) {
        return failed(format!("The provider does not list the model \"{model}\"."));
    }
    let text = probe("Put the word ok in the text field.", None);
    match p.complete(&text).map(|raw| answer_text(&raw)) {
        Err(e) => return failed(e.user_message()),
        Ok(None) => {
            return failed("The model answered, but not in the structured format Career Island needs.")
        }
        Ok(Some(_)) => {}
    }
    let pdf = probe(
        "Copy the text written in the attached PDF into the text field.",
        Some(PROBE_PDF.to_vec()),
    );
    let (pdf_capable, tail) = match p.complete(&pdf) {
        Ok(raw)
            if answer_text(&raw)
                .is_some_and(|t| t.to_lowercase().contains(&PROBE_TOKEN.to_lowercase())) =>
        {
            (Some(true), "it can read PDFs")
        }
        Ok(_) | Err(ProviderError::PdfUnsupported) => (
            Some(false),
            "it cannot read PDFs, so Career Island will use pasted text",
        ),
        Err(_) => (None, "I could not check PDF support"),
    };
    TestReport {
        connected: true,
        pdf_capable,
        message: format!("Connected: {tail}."),
        completion_sends: 0,
    }
}

/// The whole Test connection run, for a background job: list the models, then the probes.
/// Makes real calls; only the pure `test_connection` is unit-tested.
pub fn run_test(settings: &Settings) -> TestReport {
    // No retries: every send is counted and paid for.
    let provider = match make_provider(settings) {
        Ok(p) => p.without_retry(),
        Err(e) => return failed(e.to_string()),
    };
    match provider.list_models() {
        Ok(models) => test_connection(&provider, models, &settings.provider_model),
        Err(e) => failed(e.user_message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_agent::provider::FakeProvider;

    fn models() -> Vec<String> {
        vec!["a".into(), "glm".into()]
    }

    fn ok(text: &str) -> Result<String, ProviderError> {
        Ok(format!(r#"{{"text":"{text}"}}"#))
    }

    #[test]
    fn make_provider_without_key_is_not_connected() {
        let s = Settings::default();
        assert_eq!(
            provider_from(&s, Ok(None), None).err(),
            Some(ConnectionError::NoKey)
        );
        assert!(provider_from(&s, Ok(None), Secret::new("k".into())).is_ok());
        assert!(provider_from(&s, Ok(Some(Secret::new("k".into()).unwrap())), None).is_ok());
        assert_eq!(
            provider_from(&s, Err(SecretError::Keychain(-1)), None).err(),
            Some(ConnectionError::Keychain(SecretError::Keychain(-1)))
        );
    }

    #[test]
    fn make_provider_refuses_a_plain_http_address() {
        let s = Settings {
            provider_base_url: "http://example.com/v1".into(),
            ..Settings::default()
        };
        let key = Secret::new("k".into());
        assert_eq!(
            provider_from(&s, Ok(None), key).err(),
            Some(ConnectionError::BadUrl)
        );
    }

    #[test]
    fn base_url_must_be_https_or_this_machine() {
        for good in [
            "https://api.commandcode.ai/provider/v1",
            "http://127.0.0.1:8080/v1",
            "http://localhost",
            "http://localhost/v1",
        ] {
            assert!(valid_base_url(good), "{good}");
        }
        for bad in [
            "",
            "https://",
            "http://api.commandcode.ai",
            "ftp://x",
            "http://localhost.evil.example",
            "http://localhost:1@evil.example",
            "https://a b",
            "api.commandcode.ai",
        ] {
            assert!(!valid_base_url(bad), "{bad}");
        }
    }

    #[test]
    fn test_connection_reports_pdf_support() {
        let fake = FakeProvider::new(vec![ok("ok"), ok("PIPPROBE7Q")]);
        let r = test_connection(&fake, models(), "glm");
        assert_eq!((r.connected, r.pdf_capable), (true, Some(true)));
        assert_eq!(r.message, "Connected: it can read PDFs. (2 calls)");
        assert_eq!(r.completion_sends, 2);
        let reqs = fake.requests();
        assert!(reqs[0].pdf.is_none());
        assert!(reqs[1]
            .pdf
            .as_deref()
            .is_some_and(|b| b.starts_with(b"%PDF")));
    }

    #[test]
    fn test_connection_without_pdf_support() {
        let fake = FakeProvider::new(vec![ok("ok"), Err(ProviderError::PdfUnsupported)]);
        let r = test_connection(&fake, models(), "glm");
        assert_eq!((r.connected, r.pdf_capable), (true, Some(false)));
        let fake = FakeProvider::new(vec![ok("ok"), ok("something else")]);
        assert_eq!(
            test_connection(&fake, models(), "glm").pdf_capable,
            Some(false)
        );
        let fake = FakeProvider::new(vec![ok("ok"), Err(ProviderError::Network)]);
        assert_eq!(test_connection(&fake, models(), "glm").pdf_capable, None);
    }

    #[test]
    fn failed_text_probe_skips_the_pdf_probe() {
        let fake = FakeProvider::new(vec![Err(ProviderError::Unauthorized), ok("PIPPROBE7Q")]);
        let r = test_connection(&fake, models(), "glm");
        assert_eq!((r.connected, r.pdf_capable), (false, None));
        assert_eq!(
            r.message,
            format!("{} (1 calls)", ProviderError::Unauthorized.user_message())
        );
        assert_eq!(fake.requests().len(), 1);
        let fake = FakeProvider::new(vec![Ok("not json".into())]);
        assert!(!test_connection(&fake, models(), "glm").connected);
        assert_eq!(fake.requests().len(), 1);
    }

    #[test]
    fn test_connection_counts_sends() {
        let fake = FakeProvider::new(vec![Err(ProviderError::Network), ok("ok")]);
        let r = test_connection(&fake, models(), "glm");
        assert_eq!(r.completion_sends, 1);
        assert!(r.message.ends_with("(1 calls)"), "{}", r.message);
        let fake = FakeProvider::new(vec![]);
        let r = test_connection(&fake, models(), "nope");
        assert_eq!(
            (r.completion_sends, r.message.contains("calls")),
            (0, false)
        );
    }

    #[test]
    fn probe_token_appears_only_inside_the_pdf() {
        let fake = FakeProvider::new(vec![ok("ok"), ok("PIPPROBE7Q")]);
        test_connection(&fake, models(), "glm");
        let token = PROBE_TOKEN.to_lowercase();
        for req in fake.requests() {
            let text = format!(
                "{} {} {} {}",
                req.system, req.user, req.schema_name, req.schema
            );
            assert!(!text.to_lowercase().contains(&token), "{text}");
        }
        assert!(PROBE_PDF
            .windows(PROBE_TOKEN.len())
            .any(|w| w == PROBE_TOKEN.as_bytes()));
        let fake = FakeProvider::new(vec![ok("ok"), ok("Hello Bay")]);
        assert_eq!(
            test_connection(&fake, models(), "glm").pdf_capable,
            Some(false)
        );
    }

    #[test]
    fn missing_model_is_reported() {
        let fake = FakeProvider::new(vec![ok("ok")]);
        let r = test_connection(&fake, models(), "nope");
        assert!(!r.connected);
        assert!(r.message.contains("nope"));
        assert!(fake.requests().is_empty());
    }
}
