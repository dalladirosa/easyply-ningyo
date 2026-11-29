//! Job Hunter's demo fixture: the pen.dev design's matches, rules and sources, shaped like
//! the server's JSON so the page renders it through the same code as live data.

use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};

fn ts(now: DateTime<Utc>, mins: i64) -> String {
    (now - Duration::minutes(mins)).to_rfc3339()
}

/// `(applications, approvals)` as `/v1/applications` and `/v1/approvals` return them.
pub(super) fn lists(now: DateTime<Utc>) -> (Value, Value) {
    let apps = json!({"applications": [
        {"id": "demo-vercel", "company": "Vercel", "role": "Staff Design Engineer", "location": "Remote · $195k–$220k", "status": "awaiting_approval", "score": 96, "updated_at": ts(now, 18)},
        {"id": "demo-anthropic", "company": "Anthropic", "role": "Product Designer, Interfaces", "location": "SF / Hybrid · $210k–$245k", "status": "ready_to_submit", "score": 91, "updated_at": ts(now, 180)},
        {"id": "demo-raycast", "company": "Raycast", "role": "Senior macOS Product Designer", "location": "Remote US/EU · $185k–$210k", "status": "shortlisted", "score": 93, "updated_at": ts(now, 60)},
    ]});
    let approvals = json!({"approvals": [
        {"application_id": "demo-vercel", "kind": "screening_answer"},
        {"application_id": "demo-vercel", "kind": "submit_application"},
    ]});
    (apps, approvals)
}

pub(super) fn skipped() -> Vec<(String, String)> {
    vec![
        ("NovaChain Labs".into(), "Crypto/Web3".into()),
        ("Apex Ads".into(), "No H-1B Sponsor".into()),
    ]
}

/// `/v1/applications/{id}` for a demo match, plus the fields only the design has
/// (`tags`, `gap`, `follow_up`), which live data never carries.
pub(super) fn detail(id: &str, now: DateTime<Utc>) -> Option<Value> {
    let (apps, _) = lists(now);
    let app = apps["applications"].as_array()?.iter().find(|a| a["id"] == id)?.clone();
    let reasons = json!([
        {"title": "Design Systems at Scale", "text": "Matches Acme Corp Figma/React/SwiftUI system adopted by 40 engineers.", "source": "Base CV"},
        {"title": "Design-Engineering Hybrid", "text": "Matches building & shipping WorkCat natively in SwiftUI to 12,000 WAU.", "source": "Story"},
        {"title": "Measurable Product Impact", "text": "Matches Checkout redesign (+18% conversion, -12% mobile drop-off).", "source": "Base CV + Story"},
    ]);
    let fields = [
        ("Basics & Links", Some("Alex Chen · alex@workcat.app · github.com/alex · workcat.app")),
        ("Work Auth & Comp", Some("Requires H-1B transfer · Target $205k · Remote (US)")),
        ("Highlights Attached", Some("Acme Corp (40-eng system, +18% checkout) · WorkCat (12k WAU)")),
        ("Portfolio", Some("workcat.app/case-studies")),
        ("Location", Some("Remote (US)")),
        ("Start Date", Some("4 weeks after offer")),
        ("Notice Period", Some("2 weeks")),
        ("Referral", Some("None")),
        ("UI Detail You're Proud Of", None),
    ];
    let package: Vec<Value> = fields.iter().map(|(l, v)| json!({"label": l, "value": v})).collect();
    let cv = |file: &str| {
        json!({
            "file": file, "proofs": 5,
            "summary": [{"text": "Design engineer who builds design systems and ships them in code", "change": "reworded"}],
            "sections": [
                {"heading": "Experience", "lines": [
                    {"text": "Staff Design Engineer, Acme Corp, 2020 to 2024", "change": "same"},
                    {"text": "Built the Figma, React and SwiftUI design system 40 engineers adopted", "change": "reworded"},
                    {"text": "Redesigned checkout: +18% conversion, -12% mobile drop-off", "change": "moved"},
                ]},
                {"heading": "Skills", "lines": [{"text": "SwiftUI, React, Figma", "change": "same"}]},
            ],
            "gaps": ["Next.js App Router leadership"],
            "removed": [{"text": "Led a team of 12 designers", "reason": "number", "detail": "12"}],
        })
    };
    let (location, url, tags, approvals, package, cv) = match id {
        "demo-vercel" => (
            "Remote (US) · $195k–$220k",
            "https://vercel.com/careers",
            json!(["H-1B Sponsor", "Design Systems"]),
            json!([
                {"id": "demo-q", "kind": "screening_answer", "state": "pending", "question": "What’s one UI detail you’re unreasonably proud of shipping?", "proposed": null},
                {"id": "demo-gate", "kind": "submit_application", "state": "pending", "question": "Submit application"},
            ]),
            json!(package),
            cv("CV_Vercel_StaffDesignEng.pdf"),
        ),
        "demo-anthropic" => (
            "SF / Hybrid · $210k–$245k",
            "https://jobs.lever.co/anthropic",
            json!(["Interfaces"]),
            json!([]),
            json!(package[..7]),
            cv("CV_Anthropic_ProductDesigner.pdf"),
        ),
        _ => ("Remote US/EU · $185k–$210k", "https://raycast.com/careers", json!(["macOS"]), json!([]), Value::Null, Value::Null),
    };
    Some(json!({
        "id": id, "title": app["role"], "company": app["company"], "location": location,
        "url": url, "status": app["status"], "score": app["score"], "updated_at": app["updated_at"],
        "reasons": reasons, "package": package, "approvals": approvals, "tags": tags, "cv": cv,
        "gap": "JD prefers Next.js App Router leadership. Not in your Career Memory — WorkCat highlights your React & SwiftUI systems craft instead.",
        "follow_up": "Quiet nudge scheduled in 7 days if no reply",
    }))
}

pub(super) fn prefs() -> Value {
    json!({
        "salary_min": 185000, "salary_currency": "USD", "visa_needed": true,
        "locations": ["Remote US", "SF"], "remote": "remote",
        "exclusions": ["Crypto / Web3", "Defense", "No H-1B"],
        "policy": {"autonomy": "prepare", "min_score": 88},
    })
}

pub(super) fn sources() -> Value {
    let mut items: Vec<Value> = (0..34).map(|i| json!({"ats": "url", "token": format!("career-page-{i}")})).collect();
    for (ats, n) in [("greenhouse", 2), ("lever", 2), ("ashby", 2), ("wellfound", 2)] {
        items.extend((0..n).map(|i| json!({"ats": ats, "token": format!("{ats}-{i}")})));
    }
    json!({ "sources": items })
}
