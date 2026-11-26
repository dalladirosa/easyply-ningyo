//! Career Island: a menu-bar app. The shell pumps events into the pure island controller;
//! the controller decides everything. This file only wires store, tray, and the pump.


mod assets;
mod api;
mod dashboard;
mod db_path;
mod hotkey;
mod hover;
mod instance;
mod island;
mod l10n;
mod migrate;
mod notify;
mod shell;
mod session;
mod sync;
mod text_field;
mod tracker;
mod tray;
mod tray_icon_art;
mod ui;
mod window_focus;

use career_core::{open_or_reset, Settings, Store};
use db_path::{db_path, DbSource};
use gpui::{App, Application};
use std::path::Path;
use std::time::Duration;
use std::rc::Rc;

const TICK: Duration = shell::TICK;

/// Exits before any UI exists if another instance holds the lock next to the database.
fn open_store(path: &Path, source: DbSource) -> (Rc<Store>, instance::InstanceLock) {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    // Only the default app directory may be tightened; a dev override may sit in any directory.
    let tighten = source == DbSource::Default;
    let migrated = tighten && {
        match migrate::run(path, std::env::var_os("HOME").as_deref()) {
            Ok(done) => done,
            Err(e) => {
                eprintln!("career-island: could not copy Ningyo data: {:?}", e.kind());
                false
            }
        }
    };
    let lock = instance::acquire_instance_lock(dir, tighten).unwrap_or_else(|e| {
        eprintln!("career-island: {e} (lock in {}); exiting", dir.display());
        std::process::exit(1);
    });
    let now = dashboard::now_secs();
    let store = open_or_reset(path, now, tighten).unwrap_or_else(|e| {
        eprintln!("cannot open {}: {e}", path.display());
        std::process::exit(1);
    });
    if migrated {
        let _ = store.set_setting("migrated_from_ningyo", &now.to_string());
    }
    (Rc::new(store), lock)
}

/// The snapshot the island renders until the server speaks (M2): demo data when
/// `CAREER_ISLAND_DEMO` isn't `0`, else a sparse real one from local facts.
fn initial_snapshot() -> career_protocol::IslandSnapshot {
    if std::env::var("CAREER_ISLAND_DEMO").as_deref() != Ok("0") {
        demo::snapshot()
    } else {
        demo::empty()
    }
}

fn main() {
    let app = Application::new().with_assets(assets::Assets);

    // Deep links land here and are forwarded into the pump loop.
    let (link_tx, link_rx) = std::sync::mpsc::channel::<String>();
    app.on_open_urls(move |urls| {
        for u in urls {
            let _ = link_tx.send(u);
        }
    });

    app.run(|cx: &mut App| {
            island::register_fonts(cx);
            let (path, source) = db_path();
            let (store, lock) = open_store(&path, source);
            let settings = Settings::load(&store).unwrap_or_default();

            // macOS: hide the dock icon (menu-bar-only app); the activation policy flips back
            // transiently when a dashboard window needs focus.
            #[cfg(target_os = "macos")]
            {
                use objc2::MainThreadMarker;
                use objc2_app_kit::{
                    NSApplication, NSApplicationActivationPolicy,
                };
                let mtm = MainThreadMarker::new().expect("main thread");
                let app = NSApplication::sharedApplication(mtm);
                app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            }

            let signals = Rc::new(dashboard::Signals {
                open_dashboard: std::cell::Cell::new(None),
                key_known: std::cell::Cell::new(None),
                db_path: path.clone(),
            });
            let controller = island::Controller::new(island::ControllerSettings {
                hover_delay: Duration::from_millis(settings.island_hover_delay_ms as u64),
                collapse_grace: Duration::from_millis(settings.island_collapse_grace_ms as u64),
                placement: match settings.island_placement.as_str() {
                    "top-right" => island::geometry::Placement::TopRight,
                    "top-center" => island::geometry::Placement::TopCenter,
                    _ => island::geometry::Placement::Icon,
                },
                show_status_title: settings.island_show_status_title,
                pinned_default: settings.island_pinned,
                goals: island::Goals {
                    daily: settings.island_daily_goal,
                    weekly: settings.island_weekly_goal,
                },
            });
            let mut shell = shell::Shell::new(
                store,
                signals,
                tray::build_tray(island::title::TrayVisual::Idle),
                controller,
                settings.hotkey_enabled,
            );

            // M2.7: background sync keeps the snapshot fresh when a session
            // resolves (token in env/keychain/file). Settings live behind an
            // RwLock so a later server_url change propagates.
            let sync_settings = std::sync::Arc::new(std::sync::RwLock::new(settings.clone()));
            let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
            sync::start(
                shell.input_sender(),
                sync_settings.clone(),
                path.clone(),
                home.clone(),
            );
            shell.attach_session_source(sync_settings, home);

            // First snapshot before the first tick so the tray + panel paint
            // immediately: cached server state when present, else the demo.
            let first = sync::load_cache(&path).unwrap_or_else(initial_snapshot);
            shell.snapshot = Some(first.clone());
            shell.send(island::Input::Snapshot(Box::new(first)));

            cx.spawn(async move |cx| {
                let cx: &mut gpui::AsyncApp = cx;
                let _lock = lock; // held for the process lifetime
                loop {
                    cx.background_executor().timer(TICK).await;
                    while let Ok(url) = link_rx.try_recv() {
                        shell.deep_link(&url);
                    }
                    shell.tick(&*cx);
                }
            })
            .detach();
        });
}

/// The demo fixture the island shows while `CAREER_ISLAND_DEMO` is on.
pub(crate) mod demo {
    use career_protocol::*;
    use uuid::Uuid;

    /// `days` from today at `h:m`, local time.
    fn local(days: i64, h: u32, m: u32) -> Timestamp {
        let day = chrono::Local::now().date_naive() + chrono::Duration::days(days);
        day.and_hms_opt(h, m, 0)
            .and_then(|t| t.and_local_timezone(chrono::Local).single())
            .map(|t| t.with_timezone(&chrono::Utc))
            .unwrap_or_else(chrono::Utc::now)
    }

    /// `day` next week: 7–13 days ahead, so the tracker reads it as "Next Mon".
    fn next_week(day: chrono::Weekday, h: u32, m: u32) -> Timestamp {
        use chrono::Datelike;
        let today = chrono::Local::now().weekday().num_days_from_monday() as i64;
        let ahead = (day.num_days_from_monday() as i64 - today).rem_euclid(7);
        local(ahead + 7, h, m)
    }

    fn step(label: &str, at: Option<Timestamp>) -> Option<NextStep> {
        Some(NextStep { label: label.into(), detail: None, at, due: false })
    }

    /// The tracker design's seven applications.
    #[allow(clippy::too_many_arguments)]
    fn app(
        id: u128,
        company: &str,
        role: &str,
        status: ApplicationStatus,
        stage_label: &str,
        annual: u32,
        next_step: Option<NextStep>,
        days_ago: i64,
    ) -> ApplicationSummary {
        ApplicationSummary {
            id: Uuid::from_u128(id),
            company: company.into(),
            role: role.into(),
            location: Some("Remote".into()),
            status,
            column: BoardColumn::of(status),
            score: Some(88),
            updated_at: chrono::Utc::now() - chrono::Duration::days(days_ago),
            stage_label: Some(stage_label.into()),
            url: Some(format!("https://{}.com/careers", company.to_lowercase())),
            compensation: Some(Compensation { annual, currency: "USD".into(), detail: None }),
            next_step,
            notes: None,
            timeline: vec![],
        }
    }

    fn applications() -> Vec<ApplicationSummary> {
        use ApplicationStatus as S;
        let event = |status, label: &str, days: i64| StageEvent {
            status,
            label: Some(label.into()),
            at: local(-days, 10, 0),
        };
        let linear = ApplicationSummary {
            location: Some("Remote · US/EU".into()),
            compensation: Some(Compensation {
                annual: 195_000,
                currency: "USD".into(),
                detail: Some("0.15% equity · Full benefits".into()),
            }),
            next_step: Some(NextStep {
                label: "Respond".into(),
                detail: Some("Respond to recruiter".into()),
                at: Some(local(3, 17, 0)),
                due: true,
            }),
            notes: Some(
                "Team loved the macOS menu bar craft demo. Ask about start date flexibility."
                    .into(),
            ),
            timeline: vec![
                event(S::Submitted, "Applied", 21),
                event(S::Assessment, "Tech Screen", 15),
                event(S::Interview, "Final Interview", 8),
                event(S::Offer, "Offer Received", 0),
            ],
            ..app(3, "Linear", "Design Engineer", S::Offer, "Offer Ready", 0, None, 0)
        };
        vec![
            linear,
            app(4, "Stripe", "Staff Product Designer", S::Interview, "Final Round", 215_000,
                step("Final round", Some(local(1, 10, 0))), 1),
            app(5, "Notion", "Product Engineer", S::Offer, "Offer Review", 185_000,
                step("Reviewing", None), 1),
            app(1, "Vercel", "Senior Frontend Eng", S::Assessment, "Tech Screen", 190_000,
                step("Tech screen", Some(local(4, 14, 30))), 2),
            app(6, "Datadog", "UI Engineer", S::Interview, "Interview", 180_000,
                step("Interview", Some(local(3, 15, 0))), 2),
            app(2, "Figma", "Sr Product Designer", S::Submitted, "Applied", 190_000,
                step("Just logged", None), 0),
            app(7, "Raycast", "macOS Design Eng", S::Assessment, "Screening", 175_000,
                step("Screening", Some(next_week(chrono::Weekday::Mon, 9, 0))), 3),
        ]
    }

    fn approval(id: u128, company: &str, question: &str, answer: &str) -> ApprovalSummary {
        ApprovalSummary {
            id: Uuid::from_u128(id),
            application_id: Some(Uuid::from_u128(id + 100)),
            company: company.into(),
            role: "Senior Designer".into(),
            question: question.into(),
            proposed_answer: Some(answer.into()),
            answer_source: AnswerSource::VerifiedFact,
            risk: Risk::Low,
            explanation: "Answered from your verified profile.".into(),
            deadline: None,
            allowed_next_action: format!("fill:{id}:q1"),
        }
    }

    pub fn snapshot() -> IslandSnapshot {
        IslandSnapshot {
            seq: 42,
            generated_at: chrono::Utc::now(),
            demo: true,
            agent: AgentSummary {
                state: AgentState::Searching,
                paused: false,
                autonomy: "copilot".into(),
                current: Some("Discovering vercel".into()),
            },
            today: TodayCounts {
                discovered: 7,
                matched: 4,
                prepared: 2,
                submitted_confirmed: 1,
                unconfirmed: 0,
                replies: 2,
                interviews: 1,
                approvals_pending: 2,
            },
            latest: Some(ActivityItem {
                id: 40,
                at: chrono::Utc::now(),
                kind: "application.submitted".into(),
                message: "Vercel — Senior Product Designer submitted".into(),
                application_id: Some(Uuid::from_u128(1)),
            }),
            activity: vec![
                ActivityItem {
                    id: 40,
                    at: chrono::Utc::now() - chrono::Duration::hours(2),
                    kind: "application.offer".into(),
                    message: "Linear sent an offer".into(),
                    application_id: Some(Uuid::from_u128(3)),
                },
                ActivityItem {
                    id: 39,
                    at: chrono::Utc::now() - chrono::Duration::days(1),
                    kind: "application.interview".into(),
                    message: "Stripe moved to Final Round".into(),
                    application_id: Some(Uuid::from_u128(4)),
                },
                ActivityItem {
                    id: 38,
                    at: chrono::Utc::now() - chrono::Duration::days(2),
                    kind: "application.reply".into(),
                    message: "Vercel invited to Tech Screen".into(),
                    application_id: Some(Uuid::from_u128(1)),
                },
            ],
            approvals: vec![
                approval(11, "Vercel", "Expected salary?", "150,000–170,000 IDR"),
                approval(12, "Linear", "Start date?", "Immediately"),
            ],
            applications: applications(),
            pipeline: Pipeline {
                applied: 12,
                assessment: 7,
                interview: 5,
                offer: 2,
                sent: 28,
                responded: 11,
                momentum: vec![
                    1, 0, 2, 3, 1, 0, 0, 2, 1, 4, 2, 1, 0, 2, //
                    3, 2, 0, 1, 2, 1, 0, 1, 2, 3, 4, 2, 3, 2,
                ],
            },
        }
    }

    /// The signed-in-but-quiet snapshot for `CAREER_ISLAND_DEMO=0`.
    pub fn empty() -> IslandSnapshot {
        IslandSnapshot {
            seq: 0,
            generated_at: chrono::Utc::now(),
            demo: false,
            agent: AgentSummary {
                state: AgentState::Idle,
                paused: false,
                autonomy: "copilot".into(),
                current: None,
            },
            today: TodayCounts::default(),
            latest: None,
            activity: vec![],
            approvals: vec![],
            applications: vec![],
            pipeline: Pipeline::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_update_result_is_flattened() {
        fn flatten_update<T, E1: std::fmt::Display, E2: std::fmt::Display>(
            r: Result<Result<T, E2>, E1>,
        ) -> Result<T, String> {
            match r {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) => Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            }
        }
        assert_eq!(flatten_update::<_, &str, &str>(Ok(Ok(7))), Ok(7));
        assert_eq!(
            flatten_update::<(), &str, &str>(Ok(Err("window gone"))),
            Err("window gone".to_string())
        );
    }
}
