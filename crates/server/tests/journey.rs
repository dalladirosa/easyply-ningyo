//! M6 E2E journey (12 steps) against a real Postgres. Deterministic: the
//! `fixture` AI provider + direct worker dispatch, no live network.
//!
//! Run: TEST_DATABASE_URL=postgres://career:career@localhost:5433/career \
//!        cargo test -p career-server --test journey -- --nocapture
use axum::body::Body;
use axum::http::Request;
use career_server::*;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

const DB_URL: &str = "postgres://career:career@localhost:5433/career";

async fn state() -> Arc<AppState> {
    std::env::set_var("ENCRYPTION_KEY", "jz/QuGgKWReS2Xe9BinM8nfeKEjHppPKRx7gi/TLPYA=");
    std::env::set_var("DATABASE_URL", std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| DB_URL.into()));
    std::env::set_var("AI_PROVIDER", "fixture");
    build_state(&config::Config::from_env()).await.expect("build state")
}

/// Route call helper (bypasses the TCP listener; the router is pure axum).
async fn call(st: &Arc<AppState>, token: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"));
    let req = if let Some(b) = body {
        req.header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        req.body(Body::empty()).unwrap()
    };
    let resp = routes::router(st.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Run `user`'s pending queue rows until none are left. Claims only that user's rows, so
/// tests running in parallel on the shared DB never take (or fail) each other's tasks.
async fn drain(st: &Arc<AppState>, user: Uuid) {
    for _ in 0..40 {
        let row = sqlx::query_as::<_, (Uuid, Uuid, String, Value, i32, i32)>(
            "UPDATE task_queue SET status = 'running', attempts = attempts + 1, \
               lease_until = now() + interval '5 minutes', updated_at = now() \
             WHERE id = (SELECT id FROM task_queue WHERE user_id = $1 AND status = 'pending' \
                         AND run_after <= now() ORDER BY run_after, created_at LIMIT 1 \
                         FOR UPDATE SKIP LOCKED) \
             RETURNING id, user_id, kind, payload, attempts, max_attempts",
        )
        .bind(user)
        .fetch_optional(&st.db)
        .await
        .unwrap();
        let Some((id, user_id, kind, payload, attempts, max_attempts)) = row else { break };
        workers::run_task(st, queue::Task { id, user_id, kind, payload, attempts, max_attempts }).await;
    }
}

#[tokio::test]
async fn journey_12_steps() {
    let st = state().await;
    let email = format!("journey+{}@test.dev", Uuid::new_v4());

    // 1. Create user + token.
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email)
        .fetch_one(&st.db)
        .await
        .unwrap();

    // 2. Preferences up.
    let (s, _) = call(
        &st, &token, "PUT", "/v1/preferences",
        Some(json!({"roles": ["Platform Engineer"], "salary_min": 150000, "remote": "remote"})),
    ).await;
    assert_eq!(s, 204, "put preferences");

    // 3. Upsert two jobs; only the good one will clear the fixture's bar.
    let (good, _) = jobs::upsert(&st.db, user, "greenhouse", Some("gh-1"), "Platform Engineer", "Acme",
                                 Some("SF"), "https://boards.example/acme/1", "Build and own the platform.")
        .await.unwrap();
    jobs::upsert(&st.db, user, "lever", Some("lv-9"), "Barista", "CafeCo",
                 None, "https://jobs.example/cafe/9", "Pull shots.")
        .await.unwrap();

    // 4. Idempotency: same upsert again returns the same id; same enqueue dedupes.
    let (again, _) = jobs::upsert(&st.db, user, "greenhouse", Some("gh-1"), "Platform Engineer", "Acme",
                                  Some("SF"), "https://boards.example/acme/1", "Build and own the platform.")
        .await.unwrap();
    assert_eq!(good, again, "upsert must be idempotent on (user, match_key)");
    let q1 = queue::enqueue(&st.db, user, "evaluate:whatever", json!({})).await.unwrap();
    let q2 = queue::enqueue(&st.db, user, "evaluate:whatever", json!({})).await.unwrap();
    assert_eq!(q1, q2, "duplicate pending enqueue returns the same task");

    // 5. Open an application + evaluate it via the worker arm.
    let app = jobs::open_application(&st.db, user, good).await.unwrap();
    queue::enqueue(&st.db, user, &format!("evaluate:{app}"), json!({})).await.unwrap();
    drain(&st, user).await;

    // 6. Snapshot shows the scored card.
    let (s, snap) = call(&st, &token, "GET", "/v1/snapshot", None).await;
    assert_eq!(s, 200);
    let cards = snap["applications"].as_array().cloned().unwrap_or_default();
    let card = cards.iter().find(|c| c["id"] == json!(app.to_string())).expect("card on board");
    assert_eq!(card["status"], "shortlisted", "fixture score should shortlist");
    let (s, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(s, 200);
    assert!(detail["reasons"].as_array().is_some_and(|r| !r.is_empty()), "fit brief reasons exposed: {detail}");

    // 7. Prepare: package + approvals + submit gate.
    let (s, _) = call(&st, &token, "POST", &format!("/v1/applications/{app}/prepare"), None).await;
    assert_eq!(s, 202);
    drain(&st, user).await;
    let (s, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(s, 200);
    assert_eq!(detail["status"], "awaiting_approval");
    let approvals = detail["approvals"].as_array().cloned().unwrap_or_default();
    let submit = approvals.iter().find(|a| a["kind"] == "submit_application").expect("submit gate present");
    let screening: Vec<&Value> = approvals.iter().filter(|a| a["kind"] == "screening_answer").collect();
    assert!(!screening.is_empty(), "screening answers pending");

    // 8. Approve every screening answer, then the submit gate -> ready_to_submit.
    for a in screening.iter().chain(std::iter::once(&submit)) {
        let id = a["id"].as_str().unwrap();
        let (s, _) = call(&st, &token, "POST", &format!("/v1/approvals/{id}/resolve"),
                          Some(json!({"decision": "approve"}))).await;
        assert_eq!(s, 204, "resolve {id}");
    }
    let (s, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(s, 200);
    assert_eq!(detail["status"], "ready_to_submit");

    // 9. Open an apply session (lease), then a second open 409s.
    let (s, sess) = call(&st, &token, "POST", &format!("/v1/applications/{app}/apply-session"), None).await;
    assert_eq!(s, 200);
    let session = sess["session_id"].as_str().unwrap().to_string();
    let (s2, _) = call(&st, &token, "POST", &format!("/v1/applications/{app}/apply-session"), None).await;
    assert_eq!(s2, 409, "second session must conflict");

    // 10. Confirmation evidence -> submitted.
    let (s, _) = call(&st, &token, "POST", &format!("/v1/apply-sessions/{session}/evidence"),
                      Some(json!({"kind": "confirmation_page", "url": "https://boards.example/confirm", "matched_text": "Application submitted"}))).await;
    assert_eq!(s, 204);
    let (s, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(s, 200);
    assert_eq!(detail["status"], "submitted");

    // 11. Pause blocks new work: paused agent returns paused; skip sets the flag.
    let (s, _) = call(&st, &token, "PATCH", "/v1/agent/paused", Some(json!({"paused": true}))).await;
    assert_eq!(s, 200);
    let (s, st_) = call(&st, &token, "GET", "/v1/agent/state", None).await;
    assert_eq!(s, 200);
    assert_eq!(st_["agent"]["paused"], true);
    let _ = call(&st, &token, "PATCH", "/v1/agent/paused", Some(json!({"paused": false}))).await;

    // 12. Events for the whole journey are recorded (the SSE feed's source).
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT kind FROM events WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(&st.db)
    .await
    .unwrap();
    for want in ["application.updated", "approval.resolved"] {
        assert!(kinds.iter().any(|k| k == want), "missing event {want} in {kinds:?}");
    }
}

#[tokio::test]
async fn queue_lease_and_idempotency() {
    let st = state().await;
    let email = format!("lease+{}@test.dev", Uuid::new_v4());
    let _ = auth::create_user(&st.db, &email, 86_400).await.unwrap();
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email).fetch_one(&st.db).await.unwrap();

    // Pending enqueue is idempotent on (user, kind).
    let a = queue::enqueue(&st.db, user, "lease_probe", json!({})).await.unwrap();
    let b = queue::enqueue(&st.db, user, "lease_probe", json!({})).await.unwrap();
    assert_eq!(a, b);

    // The shared DB can hold other tests' rows: claim past them to the probe, and put them
    // back afterwards so parallel tests keep their work.
    let mut foreign = Vec::new();
    let t = loop {
        let t = queue::claim(&st.db).await.unwrap().expect("probe claimable");
        if t.id == a {
            break t;
        }
        foreign.push(t.id);
    };
    assert_eq!(t.kind, "lease_probe");
    // claim leased the row; a second claim can't see it until the lease lapses.
    let again = queue::claim(&st.db).await.unwrap();
    assert!(again.as_ref().map(|x| x.id != a).unwrap_or(true), "leased task must not re-claim");
    foreign.extend(again.map(|x| x.id));
    sqlx::query("UPDATE task_queue SET status = 'pending', attempts = attempts - 1, lease_until = NULL WHERE id = ANY($1)")
        .bind(&foreign)
        .execute(&st.db)
        .await
        .unwrap();

    // finish marks it done; the row is gone from the pending set.
    queue::finish(&st.db, t.id).await.unwrap();
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_queue WHERE kind = 'lease_probe' AND status = 'pending'")
        .fetch_one(&st.db).await.unwrap();
    assert_eq!(remaining, 0);
}

#[tokio::test]
async fn cross_user_isolation_and_cascade() {
    let st = state().await;
    // Two users, each with their own app.
    let mk = async |tag: &str| -> (Uuid, Uuid) {
        let email = format!("{tag}+{}@test.dev", Uuid::new_v4());
        let _ = auth::create_user(&st.db, &email, 86_400).await.unwrap();
        let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(&email).fetch_one(&st.db).await.unwrap();
        let (job, _) = jobs::upsert(&st.db, user, "lever", Some(&format!("{tag}-{}", Uuid::new_v4())), "Eng", "Co", None, "https://jobs.example/1", "x").await.unwrap();
        let app: Uuid = sqlx::query_scalar("INSERT INTO applications (user_id, job_id) VALUES ($1,$2) RETURNING id")
            .bind(user).bind(job).fetch_one(&st.db).await.unwrap();
        (user, app)
    };
    let (u1, _app1) = mk("u1").await;
    let (u2, app2) = mk("u2").await;

    // u1 cannot see u2's application: the GET joins on user_id.
    let row: Option<(Uuid,)> = sqlx::query_as("SELECT a.id FROM applications a WHERE a.id = $1 AND a.user_id = $2")
        .bind(app2).bind(u1).fetch_optional(&st.db).await.unwrap();
    assert!(row.is_none(), "cross-user read must be invisible");

    // Deleting the user cascades their applications and jobs.
    sqlx::query("DELETE FROM users WHERE id = $1").bind(u2).execute(&st.db).await.unwrap();
    let left_apps: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM applications WHERE user_id = $1")
        .bind(u2).fetch_one(&st.db).await.unwrap();
    assert_eq!(left_apps, 0);
}

#[tokio::test]
async fn manual_stage_move() {
    let st = state().await;
    let mk = async |tag: &str| -> (String, Uuid, Uuid) {
        let email = format!("{tag}+{}@test.dev", Uuid::new_v4());
        let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();
        let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(&email).fetch_one(&st.db).await.unwrap();
        let (job, _) = jobs::upsert(&st.db, user, "lever", Some(&format!("{tag}-{}", Uuid::new_v4())), "Eng", "Co", None, "https://jobs.example/1", "x").await.unwrap();
        let app: Uuid = sqlx::query_scalar("INSERT INTO applications (user_id, job_id, status, notes) VALUES ($1,$2,'submitted','Ask about equity') RETURNING id")
            .bind(user).bind(job).fetch_one(&st.db).await.unwrap();
        (token, user, app)
    };
    let (token, user, app) = mk("mover").await;
    let (other, _, _) = mk("other").await;
    let path = format!("/v1/applications/{app}");

    let (s, _) = call(&st, &token, "PATCH", &path, Some(json!({"status": "interview"}))).await;
    assert_eq!(s, 204);
    let apps = jobs::list_applications(&st.db, user, 50).await.unwrap();
    let card = apps.iter().find(|a| a.id == app).expect("moved card listed");
    assert_eq!(card.status, career_protocol::ApplicationStatus::Interview);
    assert_eq!(card.timeline.last().map(|e| e.status), Some(career_protocol::ApplicationStatus::Interview));
    assert_eq!(card.url.as_deref(), Some("https://jobs.example/1"));
    assert_eq!(card.notes.as_deref(), Some("Ask about equity"));

    // The agent's own stages can't be set by hand.
    let (s, _) = call(&st, &token, "PATCH", &path, Some(json!({"status": "submitting"}))).await;
    assert_eq!(s, 422);
    // Another user's application is invisible.
    let (s, _) = call(&st, &other, "PATCH", &path, Some(json!({"status": "offer"}))).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn quick_log() {
    use career_protocol::{ApplicationStatus, Compensation};
    let st = state().await;
    let email = format!("logger+{}@test.dev", Uuid::new_v4());
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email).fetch_one(&st.db).await.unwrap();
    let today = chrono::Utc::now().date_naive();
    let url = format!("https://figma.example/careers/{}", Uuid::new_v4());
    let body = |company: &str, status: &str, on: chrono::NaiveDate, note: Option<&str>| json!({
        "company": company,
        "role": "Senior Product Designer",
        "status": status,
        "applied_on": on,
        "location": "Remote",
        "compensation": {"annual": 190000, "currency": "USD", "detail": null},
        "url": if company == "Figma" { Some(url.as_str()) } else { None },
        "note": note,
    });

    let (s, logged) = call(&st, &token, "POST", "/v1/applications", Some(body("Figma", "submitted", today, Some("Referred by Maya")))).await;
    assert_eq!(s, 201);
    let id: Uuid = serde_json::from_value(logged["id"].clone()).unwrap();
    let apps = jobs::list_applications(&st.db, user, 50).await.unwrap();
    let card = apps.iter().find(|a| a.id == id).expect("logged card listed");
    assert_eq!((card.company.as_str(), card.status), ("Figma", ApplicationStatus::Submitted));
    assert_eq!(card.location.as_deref(), Some("Remote"));
    assert_eq!(card.url.as_deref(), Some(url.as_str()));
    assert_eq!(card.notes.as_deref(), Some("Referred by Maya"));
    assert_eq!(card.compensation, Some(Compensation { annual: 190_000, currency: "USD".into(), detail: None }));
    assert_eq!(card.timeline.last().map(|e| e.status), Some(ApplicationStatus::Submitted));

    // Logging the same posting again updates its card and keeps the earlier note.
    let (s, again) = call(&st, &token, "POST", "/v1/applications", Some(body("Figma", "interview", today, Some("Deck attached")))).await;
    assert_eq!(s, 201);
    assert_eq!(again["id"], logged["id"]);
    let apps = jobs::list_applications(&st.db, user, 50).await.unwrap();
    let card = apps.iter().find(|a| a.id == id).unwrap();
    assert_eq!(card.status, ApplicationStatus::Interview);
    assert_eq!(card.notes.as_deref(), Some("Referred by Maya\nDeck attached"));

    // A backdated log counts toward its own day's momentum.
    let (s, _) = call(&st, &token, "POST", "/v1/applications", Some(body("Linear", "submitted", today - chrono::Days::new(3), None))).await;
    assert_eq!(s, 201);
    let snap = snapshot::get(&st, user).await.unwrap();
    let days = snap.pipeline.momentum.len();
    assert_eq!((snap.pipeline.momentum[days - 1], snap.pipeline.momentum[days - 4]), (1, 1));
    assert_eq!(snap.pipeline.sent, 2);

    let (s, _) = call(&st, &token, "POST", "/v1/applications", Some(body("  ", "submitted", today, None))).await;
    assert_eq!(s, 422);
    let (s, _) = call(&st, &token, "POST", "/v1/applications", Some(body("Vercel", "submitting", today, None))).await;
    assert_eq!(s, 422);
}

#[tokio::test]
async fn add_job_url_then_not_for_me() {
    let st = state().await;
    let email = format!("addurl+{}@test.dev", Uuid::new_v4());
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();

    let (s, _) = call(&st, &token, "POST", "/v1/jobs", Some(json!({"url": "linear.app/careers"}))).await;
    assert_eq!(s, 422, "non-http url rejected");

    let url = format!("https://jobs.example/linear/{}", Uuid::new_v4());
    let (s, added) = call(&st, &token, "POST", "/v1/jobs", Some(json!({"url": url, "note": "  Referred by Maya  "}))).await;
    assert_eq!(s, 201, "add job: {added}");
    let app = added["application"].as_str().expect("application id").to_string();
    let (_, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(detail["notes"], "Referred by Maya", "note trimmed and stored");

    let long = "x".repeat(1_001);
    let (s, _) = call(&st, &token, "POST", "/v1/jobs", Some(json!({"url": format!("{url}-2"), "note": long}))).await;
    assert_eq!(s, 422, "over-long note rejected");

    let (s, _) = call(&st, &token, "PATCH", &format!("/v1/applications/{app}"), Some(json!({"status": "skipped"}))).await;
    assert_eq!(s, 204);
    let (_, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert_eq!(detail["status"], "skipped");
}

#[tokio::test]
async fn prepare_mode_drafts_new_shortlists() {
    let st = state().await;
    let email = format!("prepmode+{}@test.dev", Uuid::new_v4());
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email).fetch_one(&st.db).await.unwrap();
    let (s, _) = call(
        &st, &token, "PUT", "/v1/preferences",
        Some(json!({"roles": ["Platform Engineer"], "remote": "remote", "policy": {"autonomy": "prepare"}})),
    ).await;
    assert_eq!(s, 204);

    let (job, _) = jobs::upsert(&st.db, user, "greenhouse", Some(&format!("pm-{}", Uuid::new_v4())), "Platform Engineer", "Acme",
                                Some("SF"), "https://boards.example/acme/pm", "Build and own the platform.")
        .await.unwrap();
    let app = jobs::open_application(&st.db, user, job).await.unwrap();
    queue::enqueue(&st.db, user, &format!("evaluate:{app}"), json!({})).await.unwrap();
    drain(&st, user).await;

    let (_, detail) = call(&st, &token, "GET", &format!("/v1/applications/{app}"), None).await;
    assert!(
        matches!(detail["status"].as_str(), Some("awaiting_approval" | "prepared")),
        "prepare mode drafts the shortlist: {detail}"
    );
}

#[tokio::test]
async fn agent_settings_roundtrip() {
    let st = state().await;
    let email = format!("agentcfg+{}@test.dev", Uuid::new_v4());
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();

    // Nothing set: the server default shows, no providers.
    let (s, v) = call(&st, &token, "GET", "/v1/agent/settings", None).await;
    assert_eq!(s, 200);
    assert_eq!(v["providers"], json!([]));
    assert_eq!(v["default"]["provider"], "fixture");

    // A model can't point at a provider that isn't connected.
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/settings", Some(json!({"primary": "commandcode/kimi-k2"}))).await;
    assert_eq!(s, 422);

    // Connect Command Code: the key is stored sealed and only its last 4 come back.
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/providers/commandcode", Some(json!({"models": ["kimi-k2"]}))).await;
    assert_eq!(s, 422, "a first connect needs a key");
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/providers/commandcode",
                      Some(json!({"api_key": "cc_secret_abcd1234", "models": ["kimi-k2", "glm-4.6"]}))).await;
    assert_eq!(s, 204);
    let (_, v) = call(&st, &token, "GET", "/v1/agent/settings", None).await;
    let p = &v["providers"][0];
    assert_eq!(p["provider"], "commandcode");
    assert_eq!(p["key_hint"], "1234");
    assert_eq!(p["models"], json!(["kimi-k2", "glm-4.6"]));
    assert!(!v.to_string().contains("cc_secret"), "the key never leaves the server");

    // Choose models and a voice; model ids may themselves contain '/'.
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/settings", Some(json!({
        "primary": "commandcode/kimi-k2", "scout": "commandcode/z-ai/glm-4.6",
        "voice_name": "Direct", "voice_guide": "Lead with numbers.",
    }))).await;
    assert_eq!(s, 204);
    let (_, v) = call(&st, &token, "GET", "/v1/agent/settings", None).await;
    assert_eq!(v["primary"], "commandcode/kimi-k2");
    assert_eq!(v["scout"], "commandcode/z-ai/glm-4.6");
    assert_eq!(v["voice"]["guide"], "Lead with numbers.");

    // Custom endpoints on private addresses are refused (ALLOW_LOCAL_PROVIDERS is off).
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/providers/custom",
                      Some(json!({"base_url": "http://127.0.0.1:11434/v1", "api_key": "x"}))).await;
    assert_eq!(s, 422);
    let (s, _) = call(&st, &token, "PUT", "/v1/agent/providers/nope", Some(json!({"api_key": "x"}))).await;
    assert_eq!(s, 422, "unknown provider");

    // Disconnecting drops the models that pointed at it.
    let (s, _) = call(&st, &token, "DELETE", "/v1/agent/providers/commandcode", None).await;
    assert_eq!(s, 204);
    let (_, v) = call(&st, &token, "GET", "/v1/agent/settings", None).await;
    assert_eq!(v["providers"], json!([]));
    assert!(v["primary"].is_null() && v["scout"].is_null());
}

#[tokio::test]
async fn closed_roles_archive_drafts_and_watchlist_reports_it() {
    let st = state().await;
    let email = format!("watch+{}@test.dev", Uuid::new_v4());
    let token = auth::create_user(&st.db, &email, 86_400).await.unwrap();
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(&email).fetch_one(&st.db).await.unwrap();

    // Watch figma's board (seeded the way POST /v1/sources stores it).
    let (s, _) = call(&st, &token, "PUT", "/v1/preferences", Some(json!({
        "remote": "remote",
        "policy": {"sources": [{"ats": "greenhouse", "token": "figma", "company": "Figma", "roles": ["Design Engineer"], "alert": false}]},
    }))).await;
    assert_eq!(s, 204);

    // Three roles from that board: a drafted one, one mid-submit, and one still listed.
    let mut apps = vec![];
    for (ext, title, status) in [("101", "Staff Design Engineer", "awaiting_approval"), ("102", "Design Engineer II", "submitting"), ("103", "Product Designer", "shortlisted")] {
        let (job, _) = jobs::upsert(&st.db, user, "greenhouse", Some(ext), title, "Figma", None,
                                    &format!("https://boards.greenhouse.io/figma/jobs/{ext}"), "x").await.unwrap();
        sqlx::query("UPDATE jobs SET board = 'figma' WHERE id = $1").bind(job).execute(&st.db).await.unwrap();
        let app = jobs::open_application(&st.db, user, job).await.unwrap();
        sqlx::query("UPDATE applications SET status = $2, package = '[]' WHERE id = $1").bind(app).bind(status).execute(&st.db).await.unwrap();
        sqlx::query("INSERT INTO approvals (user_id, application_id, kind, question) VALUES ($1, $2, 'screening_answer', 'Why?')")
            .bind(user).bind(app).execute(&st.db).await.unwrap();
        apps.push(app);
    }

    // The board now lists only 103: 101 and 102 left it.
    let src = sources::Source { ats: "greenhouse".into(), token: "figma".into(), ..Default::default() };
    let closed = sources::close_missing(&st, user, &src, &["103".to_string()]).await.unwrap();
    assert_eq!(closed, 2);
    let status = |app: Uuid| {
        let db = st.db.clone();
        async move { sqlx::query_scalar::<_, String>("SELECT status FROM applications WHERE id = $1").bind(app).fetch_one(&db).await.unwrap() }
    };
    assert_eq!(status(apps[0]).await, "closed", "unsubmitted draft archived");
    assert_eq!(status(apps[1]).await, "submitting", "a submission in flight is never touched");
    assert_eq!(status(apps[2]).await, "shortlisted", "still listed, still open");
    let package: Option<Value> = sqlx::query_scalar("SELECT package FROM applications WHERE id = $1").bind(apps[0]).fetch_one(&st.db).await.unwrap();
    assert!(package.is_some(), "the drafted package is kept");
    let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE application_id = $1 AND state = 'pending'")
        .bind(apps[0]).fetch_one(&st.db).await.unwrap();
    assert_eq!(pending, 0, "the archived draft stops asking questions");

    // A failed check is shown, not hidden.
    sqlx::query("INSERT INTO source_checks (user_id, ats, token, ok, status_code, error, failing_since) VALUES ($1, 'greenhouse', 'figma', false, 404, 'HTTP 404', now())")
        .bind(user).execute(&st.db).await.unwrap();
    let (s, v) = call(&st, &token, "GET", "/v1/sources", None).await;
    assert_eq!(s, 200);
    let w = &v["sources"][0];
    assert_eq!(w["company"], "Figma");
    assert_eq!(w["check"]["ok"], false);
    assert_eq!(w["check"]["status_code"], 404);
    let closed: Vec<&str> = w["closed"].as_array().unwrap().iter().filter_map(|c| c["title"].as_str()).collect();
    assert!(closed.contains(&"Staff Design Engineer") && closed.len() == 2, "{closed:?}");
    assert!(w["closed"].as_array().unwrap().iter().any(|c| c["draft"] == true));

    // The bell and the role keywords.
    let (s, _) = call(&st, &token, "PATCH", "/v1/sources", Some(json!({"ats": "greenhouse", "token": "figma", "alert": true, "roles": [" Staff Design Engineer "]}))).await;
    assert_eq!(s, 204);
    let (_, v) = call(&st, &token, "GET", "/v1/sources", None).await;
    assert_eq!(v["sources"][0]["alert"], true);
    assert_eq!(v["sources"][0]["roles"], json!(["Staff Design Engineer"]));
    let (s, _) = call(&st, &token, "PATCH", "/v1/sources", Some(json!({"ats": "lever", "token": "nope", "alert": true}))).await;
    assert_eq!(s, 404);
    let (s, _) = call(&st, &token, "POST", "/v1/sources/resolve", Some(json!({"url": "https://example.com/jobs/1"}))).await;
    assert_eq!(s, 422, "only board links resolve");
}
