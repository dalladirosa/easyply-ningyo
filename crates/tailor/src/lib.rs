mod generate;
mod import;
mod model;
mod pdf;
mod requirements;

pub use generate::{generate, Generated};
pub use import::import_cv;
pub use model::{Claude, Model, DEFAULT_MODEL};
pub use pdf::{render_pdf, section_title};
pub use requirements::offline_requirements;

use ningyo_core::store::TailoredRecord;
use ningyo_core::{ensure_private_dir, Application, Stage, Status, Store};
use std::path::Path;

#[derive(Debug, Default)]
pub struct PassReport {
    pub completed: Vec<i64>,
    pub errors: Vec<(i64, String)>,
    pub capped: bool,
}

pub fn fallback_key(app_id: i64) -> String {
    format!("tailor_failure:{app_id}")
}

pub fn daily_cap(store: &Store) -> Result<u32, String> {
    store
        .setting("tailor_daily_cap")
        .map_err(|e| e.to_string())?
        .map(|s| {
            s.parse::<u32>()
                .map_err(|_| "tailor_daily_cap must be a nonnegative integer".into())
        })
        .unwrap_or(Ok(17))
}

pub fn run_pass(
    store: &Store,
    model: Option<&dyn Model>,
    out_dir: &Path,
    now: i64,
    daily_cap: u32,
) -> Result<PassReport, String> {
    let mut report = PassReport::default();
    let Some(profile) = store.profile().map_err(|e| e.to_string())? else {
        return Ok(report);
    };
    if !store.is_running().map_err(|e| e.to_string())? {
        return Ok(report);
    }
    // A deterministic UTC day is shared by the CLI and worker, independent of host timezone.
    let mut count = store
        .tailored_count_on_day(now, 0)
        .map_err(|e| e.to_string())?;
    for app in store.list().map_err(|e| e.to_string())? {
        if !matches!(app.status, Status::InStage(Stage::Found | Stage::Matched))
            || store.tailored(app.id).map_err(|e| e.to_string())?.is_some()
        {
            continue;
        }
        if !store.is_running().map_err(|e| e.to_string())? {
            break;
        }
        if count >= daily_cap {
            report.capped = true;
            break;
        }
        ensure_private_dir(out_dir, false).map_err(|e| e.to_string())?;
        match process(store, model, out_dir, now, &app, &profile.cv) {
            Ok(()) => {
                report.completed.push(app.id);
                count += 1;
            }
            Err(error) => {
                if store
                    .list()
                    .map_err(|e| e.to_string())?
                    .iter()
                    .any(|a| a.id == app.id && a.status == Status::InStage(Stage::Tailoring))
                {
                    store
                        .set_status(app.id, &app.status, now)
                        .map_err(|e| e.to_string())?;
                }
                report.errors.push((app.id, error));
            }
        }
    }
    Ok(report)
}

fn slug(text: &str) -> String {
    let slug: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    slug.trim_matches('-').to_owned()
}

fn process(
    store: &Store,
    model: Option<&dyn Model>,
    out_dir: &Path,
    now: i64,
    app: &Application,
    profile: &ningyo_core::cv::Cv,
) -> Result<(), String> {
    let mut status = app.status.clone();
    if status == Status::InStage(Stage::Found) {
        status = status.advance().map_err(|e| e.to_string())?;
        store
            .set_status(app.id, &status, now)
            .map_err(|e| e.to_string())?;
    }
    status = status.advance().map_err(|e| e.to_string())?;
    store
        .set_status(app.id, &status, now)
        .map_err(|e| e.to_string())?;
    let job = store
        .job_for_application(app.id)
        .map_err(|e| e.to_string())?;
    let posting = job
        .and_then(|(_, text)| text)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| app.role.clone());
    let generated = generate(profile, &posting, model);
    if !store.is_running().map_err(|e| e.to_string())? {
        return Err("tailoring paused before save".into());
    }
    if !store
        .list()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|a| a.id == app.id && a.status == status)
    {
        return Err("application changed while tailoring".into());
    }
    let path = out_dir.join(format!(
        "{}-{}-{}.pdf",
        app.id,
        slug(&app.company),
        slug(&app.role)
    ));
    render_pdf(profile, &generated.cv, &path)?;
    store
        .set_setting(
            &fallback_key(app.id),
            generated.fallback_reason.as_deref().unwrap_or(""),
        )
        .map_err(|e| e.to_string())?;
    store
        .save_tailored(&TailoredRecord {
            application_id: app.id,
            requirements: generated.requirements,
            cv: generated.cv,
            engine: generated.engine,
            pdf_path: path.to_string_lossy().into_owned(),
            created_at: now,
        })
        .map_err(|e| e.to_string())?;
    status = status.advance().map_err(|e| e.to_string())?;
    store
        .set_status(app.id, &status, now)
        .map_err(|e| e.to_string())?;
    Ok(())
}
