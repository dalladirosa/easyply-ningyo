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
mod tray;
mod tray_icon_art;
mod ui;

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

    fn app(id: u128, company: &str, role: &str, status: ApplicationStatus) -> ApplicationSummary {
        ApplicationSummary {
            id: Uuid::from_u128(id),
            company: company.into(),
            role: role.into(),
            location: Some("Remote".into()),
            status,
            column: BoardColumn::of(status),
            score: Some(88),
            updated_at: chrono::Utc::now(),
        }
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
            applications: vec![
                app(1, "Vercel", "Senior Product Designer", ApplicationStatus::Interview),
                app(2, "Figma", "Product Designer", ApplicationStatus::Assessment),
                app(3, "Linear", "Designer", ApplicationStatus::Submitted),
                app(4, "Stripe", "Staff Designer", ApplicationStatus::Shortlisted),
            ],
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
