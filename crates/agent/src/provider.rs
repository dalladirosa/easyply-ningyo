//! The model-client interface and a scripted fake for tests.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

/// One structured-output completion: text (and optionally a PDF) in, JSON out.
#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub system: String,
    pub user: String,
    pub pdf: Option<Vec<u8>>,
    pub schema_name: &'static str,
    pub schema: serde_json::Value,
    pub timeout: Duration,
}

pub trait Provider: Send + Sync {
    /// Returns the assistant message content, expected to be JSON.
    fn complete(&self, req: &ChatRequest) -> Result<String, ProviderError>;
}

/// Carries only kinds and status codes: never a body, URL or key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderError {
    Network,
    Timeout,
    Unauthorized,
    NoAccess,
    RateLimited,
    Server(u16),
    Http(u16),
    BadResponse,
    PdfUnsupported,
}

impl ProviderError {
    pub fn user_message(&self) -> &'static str {
        match self {
            ProviderError::Network => "Could not reach the provider. Check your internet connection.",
            ProviderError::Timeout => "The provider took too long to answer. Try again.",
            ProviderError::Unauthorized => {
                "The key was not accepted. Check it on the Connection page."
            }
            ProviderError::NoAccess => "Your Command Code plan does not include API access (403).",
            ProviderError::RateLimited => "The provider is busy (rate limit). Wait a minute and try again.",
            ProviderError::Server(_) => "The provider had a server error. Try again later.",
            ProviderError::Http(_) => "The provider rejected the request.",
            ProviderError::BadResponse => "The provider sent an answer I could not read.",
            ProviderError::PdfUnsupported => {
                "This model does not accept PDF files. Paste the CV text instead, or pick another model."
            }
        }
    }
}

/// Replays scripted responses in order and records every request.
pub struct FakeProvider {
    state: Mutex<FakeState>,
}

struct FakeState {
    responses: VecDeque<Result<String, ProviderError>>,
    requests: Vec<ChatRequest>,
}

impl FakeProvider {
    pub fn new(responses: Vec<Result<String, ProviderError>>) -> FakeProvider {
        FakeProvider {
            state: Mutex::new(FakeState {
                responses: responses.into(),
                requests: Vec::new(),
            }),
        }
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Provider for FakeProvider {
    /// Once the script runs out, every call answers `BadResponse`.
    fn complete(&self, req: &ChatRequest) -> Result<String, ProviderError> {
        let mut state = self.lock();
        state.requests.push(req.clone());
        state
            .responses
            .pop_front()
            .unwrap_or(Err(ProviderError::BadResponse))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(user: &str) -> ChatRequest {
        ChatRequest {
            system: "sys".into(),
            user: user.into(),
            pdf: None,
            schema_name: "s",
            schema: serde_json::json!({"type": "object"}),
            timeout: Duration::from_secs(1),
        }
    }

    #[test]
    fn fake_provider_replays_in_order() {
        let fake = FakeProvider::new(vec![
            Ok("{\"a\":1}".into()),
            Err(ProviderError::RateLimited),
        ]);
        assert_eq!(fake.complete(&request("one")), Ok("{\"a\":1}".into()));
        assert_eq!(
            fake.complete(&request("two")),
            Err(ProviderError::RateLimited)
        );
        assert_eq!(
            fake.complete(&request("three")),
            Err(ProviderError::BadResponse)
        );
        let users: Vec<String> = fake.requests().into_iter().map(|r| r.user).collect();
        assert_eq!(users, ["one", "two", "three"]);
    }
}
