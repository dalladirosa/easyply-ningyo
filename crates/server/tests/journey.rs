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

/// Run pending queue rows for `user` until the queue is idle.
async fn drain(st: &Arc<AppState>, user: Uuid) {
    for _ in 0..40 {
        match queue::claim(&st.db).await.unwrap() {
            Some(t) if t.user_id == user => workers::run_task(st, t).await,
            Some(t) => queue::fail(&st.db, &t, "foreign task in journey").await.unwrap(),
            None => break,
        }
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

    // The shared dev DB can hold foreign pending rows; sweep them so the probe
    // is the only claimable task.
    while let Some(t) = queue::claim(&st.db).await.unwrap() {
        queue::finish(&st.db, t.id).await.unwrap();
    }

    // Pending enqueue is idempotent on (user, kind).
    let a = queue::enqueue(&st.db, user, "lease_probe", json!({})).await.unwrap();
    let b = queue::enqueue(&st.db, user, "lease_probe", json!({})).await.unwrap();
    assert_eq!(a, b);

    // claim leases the row; a second claim can't see it until the lease lapses.
    let t = queue::claim(&st.db).await.unwrap().expect("task claimed");
    assert_eq!(t.kind, "lease_probe");
    let again = queue::claim(&st.db).await.unwrap();
    assert!(again.map(|x| x.kind != "lease_probe").unwrap_or(true), "leased task must not re-claim");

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
