use ningyo_core::Store;
use serde_json::{json, Value};
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "claude-sonnet-4-5";

pub trait Model {
    fn complete(&self, system: &str, user: &str) -> Result<String, String>;
    fn name(&self) -> String;
}

pub struct Claude {
    key: String,
    model: String,
    agent: ureq::Agent,
}

impl Claude {
    pub fn new(key: String, model: String) -> Self {
        Self {
            key,
            model,
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(15))
                .timeout(Duration::from_secs(120))
                .build(),
        }
    }

    pub fn from_store(store: &Store, key: String) -> Result<Self, String> {
        let model = std::env::var("NINGYO_MODEL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or(store
                .setting("tailor_model")
                .map_err(|e| e.to_string())?
                .filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| DEFAULT_MODEL.into());
        Ok(Self::new(key, model))
    }
}

impl Model for Claude {
    fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        self.complete_at("https://api.anthropic.com/v1/messages", system, user)
    }

    fn name(&self) -> String {
        self.model.clone()
    }
}

impl Claude {
    fn complete_at(&self, url: &str, system: &str, user: &str) -> Result<String, String> {
        let response = self
            .agent
            .post(url)
            .set("x-api-key", &self.key)
            .set("anthropic-version", "2023-06-01")
            .send_json(json!({
                "model": self.model, "max_tokens": 16384,
                "system": system,
                "messages": [{"role": "user", "content": user}]
            }))
            .map_err(|error| match error {
                ureq::Error::Status(status, _) => format!("Anthropic HTTP {status}"),
                ureq::Error::Transport(_) => "Anthropic transport failure".into(),
            })?;
        let body: Value = response
            .into_json()
            .map_err(|_| "invalid Anthropic response JSON")?;
        if body["stop_reason"] == "max_tokens" {
            return Err("Anthropic reply exceeded max_tokens".into());
        }
        let text = body["content"]
            .as_array()
            .ok_or("missing Anthropic content")?
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        if text.trim().is_empty() {
            Err("empty Anthropic reply".into())
        } else {
            Ok(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    #[test]
    fn sends_messages_headers_and_no_tools() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let (head, body) = loop {
                let mut chunk = [0; 4096];
                let n = socket.read(&mut chunk).unwrap();
                assert!(n > 0);
                request.extend_from_slice(&chunk[..n]);
                if let Some(end) = request.windows(4).position(|s| s == b"\r\n\r\n") {
                    let head = String::from_utf8(request[..end].to_vec()).unwrap();
                    let length: usize = head
                        .lines()
                        .find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|n| n.trim().parse().unwrap())
                        })
                        .unwrap();
                    if request.len() >= end + 4 + length {
                        break (head, request[end + 4..end + 4 + length].to_vec());
                    }
                }
            };
            let response = r#"{"stop_reason":"end_turn","content":[{"type":"text","text":"{}"}]}"#;
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
            (head, body)
        });
        let client = Claude::new("test-key".into(), DEFAULT_MODEL.into());
        assert_eq!(
            client
                .complete_at(&format!("http://{address}/v1/messages"), "system", "user")
                .unwrap(),
            "{}"
        );
        let (headers, body) = server.join().unwrap();
        let headers = headers.to_lowercase();
        assert!(headers.contains("post /v1/messages"));
        assert!(headers.contains("x-api-key: test-key"));
        assert!(headers.contains("anthropic-version: 2023-06-01"));
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert_eq!(body["max_tokens"], 16384);
        assert_eq!(body["system"], "system");
        assert_eq!(body["messages"][0]["content"], "user");
        assert!(body.get("tools").is_none());
    }
}
