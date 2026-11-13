use std::time::Duration;

use serde_json::{json, Value};

use super::OpenAiCompatible;
use crate::provider::{ChatRequest, Provider, ProviderError};
use crate::secret::Secret;
use crate::test_server::{hang, refused, serve, TestServer};

const MODEL: &str = "glm-test-model";

fn client(url: &str) -> OpenAiCompatible {
    let key = Secret::new("test-key".into()).unwrap();
    OpenAiCompatible::new(url.into(), MODEL.into(), key).with_retry_delay(Duration::from_millis(10))
}

fn request(pdf: Option<Vec<u8>>) -> ChatRequest {
    ChatRequest {
        system: "Extract facts.".into(),
        user: "Some CV text".into(),
        pdf,
        schema_name: "facts",
        schema: json!({"type": "object", "properties": {"marker_field": {"type": "string"}}}),
        timeout: Duration::from_secs(5),
    }
}

fn ok(content: &str) -> (u16, String) {
    let body = json!({"choices": [{"message": {"role": "assistant", "content": content}}]});
    (200, body.to_string())
}

fn status(code: u16) -> (u16, String) {
    (code, "{\"error\":{\"message\":\"nope\"}}".into())
}

fn body(raw: &str) -> Value {
    let (_, body) = raw.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(body).unwrap()
}

fn assert_no_key(e: ProviderError) {
    assert!(!format!("{e:?} {}", e.user_message()).contains("test-key"));
}

/// Runs one call against canned responses; returns the result and requests seen.
fn run(
    responses: Vec<(u16, String)>,
    pdf: Option<Vec<u8>>,
) -> (Result<String, ProviderError>, TestServer) {
    let server = serve(responses);
    let result = client(&server.url).complete(&request(pdf));
    (result, server)
}

#[test]
fn sends_bearer_and_schema_and_returns_content() {
    let (result, server) = run(vec![ok("{\"x\":1}")], None);
    assert_eq!(result, Ok("{\"x\":1}".into()));
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    let raw = &seen[0];
    assert!(raw.starts_with("POST /v1/chat/completions "));
    assert!(raw
        .to_lowercase()
        .contains("authorization: bearer test-key"));
    let sent = body(raw);
    assert_eq!(sent["model"], MODEL);
    assert_eq!(sent["temperature"], 0);
    let format = &sent["response_format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["json_schema"]["name"], "facts");
    assert_eq!(format["json_schema"]["strict"], true);
    assert_eq!(format["json_schema"]["schema"], request(None).schema);
    assert_eq!(
        sent["messages"][0],
        json!({"role": "system", "content": "Extract facts."})
    );
    assert_eq!(
        sent["messages"][1],
        json!({"role": "user", "content": "Some CV text"})
    );
}

#[test]
fn status_codes_map_to_errors() {
    let cases = [
        (vec![status(401)], Err(ProviderError::Unauthorized), 1),
        (vec![status(403)], Err(ProviderError::NoAccess), 1),
        (
            vec![status(429), status(429)],
            Err(ProviderError::RateLimited),
            2,
        ),
        (vec![status(500), ok("{}")], Ok("{}".to_string()), 2),
        (
            vec![status(502), status(503)],
            Err(ProviderError::Server(503)),
            2,
        ),
        (
            vec![status(404), ok("{}")],
            Err(ProviderError::Http(404)),
            1,
        ),
    ];
    for (responses, expected, count) in cases {
        let (result, server) = run(responses, None);
        assert_eq!(result, expected);
        assert_eq!(server.requests().len(), count, "{expected:?}");
        if let Err(e) = result {
            assert_no_key(e);
        }
    }
}

#[test]
fn timeout_is_reported() {
    let req = ChatRequest {
        timeout: Duration::from_millis(300),
        ..request(None)
    };
    let e = client(&hang()).complete(&req).unwrap_err();
    assert_eq!(e, ProviderError::Timeout);
    assert_no_key(e);
}

#[test]
fn connection_refused_is_network() {
    let e = client(&refused()).complete(&request(None)).unwrap_err();
    assert_eq!(e, ProviderError::Network);
    assert_no_key(e);
}

#[test]
fn errors_never_contain_the_key() {
    let all = [
        ProviderError::Network,
        ProviderError::Timeout,
        ProviderError::Unauthorized,
        ProviderError::NoAccess,
        ProviderError::RateLimited,
        ProviderError::Server(500),
        ProviderError::Http(400),
        ProviderError::BadResponse,
        ProviderError::PdfUnsupported,
    ];
    all.into_iter().for_each(assert_no_key);
    let (result, _) = run(vec![(200, "not json".into())], None);
    assert_eq!(result, Err(ProviderError::BadResponse));
}

#[test]
fn pdf_is_sent_as_file_part() {
    let (result, server) = run(vec![ok("{}")], Some(b"%PDF-1.4".to_vec()));
    assert_eq!(result, Ok("{}".into()));
    let sent = body(&server.requests()[0]);
    let parts = &sent["messages"][1]["content"];
    assert_eq!(parts[0], json!({"type": "text", "text": "Some CV text"}));
    assert_eq!(
        parts[1],
        json!({"type": "file", "file": {
            "filename": "cv.pdf",
            "file_data": "data:application/pdf;base64,JVBERi0xLjQ="
        }})
    );
}

#[test]
fn pdf_400_maps_to_pdf_unsupported() {
    let server = serve(vec![ok("{}"), status(400)]);
    let c = client(&server.url);
    assert_eq!(c.complete(&request(None)), Ok("{}".into()));
    let e = c.complete(&request(Some(b"%PDF".to_vec()))).unwrap_err();
    assert_eq!(e, ProviderError::PdfUnsupported);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn pdf_400_before_any_success_is_http_400() {
    let (result, server) = run(vec![status(400), ok("{}")], Some(b"%PDF".to_vec()));
    assert_eq!(result, Err(ProviderError::Http(400)));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn schema_400_falls_back_to_json_object() {
    let server = serve(vec![status(400), ok("{\"a\":1}"), ok("{\"b\":2}")]);
    let c = client(&server.url);
    assert_eq!(c.complete(&request(None)), Ok("{\"a\":1}".into()));
    assert_eq!(c.complete(&request(None)), Ok("{\"b\":2}".into()));
    let seen: Vec<Value> = server.requests().iter().map(|r| body(r)).collect();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0]["response_format"]["type"], "json_schema");
    for later in &seen[1..] {
        assert_eq!(later["response_format"], json!({"type": "json_object"}));
        let system = later["messages"][0]["content"].as_str().unwrap();
        assert!(system.starts_with("Extract facts."));
        assert!(system.contains("marker_field"));
    }
}

#[test]
fn json_mode_400_is_http_400() {
    let server = serve(vec![status(400), status(400)]);
    let result = client(&server.url).complete(&request(None));
    assert_eq!(result, Err(ProviderError::Http(400)));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn list_models_returns_ids() {
    let models = json!({"object": "list", "data": [{"id": "m-1"}, {"id": "m-2"}]});
    let server = serve(vec![(200, models.to_string())]);
    assert_eq!(
        client(&server.url).list_models(),
        Ok(vec!["m-1".into(), "m-2".into()])
    );
    let raw = &server.requests()[0];
    assert!(raw.starts_with("GET /v1/models "));
    assert!(raw
        .to_lowercase()
        .contains("authorization: bearer test-key"));
}

#[test]
fn without_retry_makes_one_request_on_a_server_error() {
    let server = serve(vec![status(500), ok("{}")]);
    let c = client(&server.url).without_retry();
    assert_eq!(c.complete(&request(None)), Err(ProviderError::Server(500)));
    assert_eq!(server.requests().len(), 1);
    assert_eq!(c.completion_sends(), 1);
}
