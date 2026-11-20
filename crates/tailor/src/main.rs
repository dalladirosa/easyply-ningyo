use clap::{Parser, Subcommand};
use ningyo_core::open_or_reset;
use ningyo_core::store::Profile;
use ningyo_tailor::{daily_cap, fallback_key, import_cv, run_pass, section_title, Claude, Model};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "ningyo-tailor")]
struct Cli {
    #[arg(long, env = "NINGYO_DB", global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Import {
        file: PathBuf,
    },
    Run {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Show {
        app_id: i64,
    },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("ningyo-tailor: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let db = cli
        .db
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("--db or NINGYO_DB is required and must not be empty")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs() as i64;
    let store = open_or_reset(&db, now, false).map_err(|e| e.to_string())?;
    match cli.command {
        Command::Import { file } => {
            let (cv, source_name) = import_cv(&file)?;
            let profile = Profile {
                cv,
                source_name,
                imported_at: now,
            };
            store.set_profile(&profile).map_err(|e| e.to_string())?;
            println!(
                "Imported {}: {} sections, {} bullets ({})",
                profile.cv.name,
                profile.cv.sections.len(),
                profile
                    .cv
                    .sections
                    .iter()
                    .flat_map(|s| &s.entries)
                    .map(|e| e.bullets.len())
                    .sum::<usize>(),
                profile.source_name
            );
        }
        Command::Run { out } => {
            let out = out.unwrap_or_else(|| {
                db.parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join("cvs")
            });
            let key = std::env::var("ANTHROPIC_API_KEY")
                .ok()
                .filter(|key| !key.trim().is_empty());
            let model = key.map(|key| Claude::from_store(&store, key)).transpose()?;
            println!(
                "Engine: {}",
                model
                    .as_ref()
                    .map(|m| format!("claude:{}", m.name()))
                    .unwrap_or_else(|| "offline".into())
            );
            let report = run_pass(
                &store,
                model.as_ref().map(|m| m as &dyn Model),
                &out,
                now,
                daily_cap(&store)?,
            )?;
            for id in &report.completed {
                let record = store
                    .tailored(*id)
                    .map_err(|e| e.to_string())?
                    .ok_or("missing saved tailored CV")?;
                println!("Ready {id}: {} ({})", record.pdf_path, record.engine);
                if let Some(reason) = store
                    .setting(&fallback_key(*id))
                    .map_err(|e| e.to_string())?
                    .filter(|s| !s.is_empty())
                {
                    println!("  Claude failed; offline fallback: {reason}");
                }
            }
            println!(
                "Total: {} tailored, {} errors{}",
                report.completed.len(),
                report.errors.len(),
                if report.capped {
                    ", daily cap reached"
                } else {
                    ""
                }
            );
            for (id, error) in &report.errors {
                eprintln!("Application {id}: {error}");
            }
            if !report.errors.is_empty() {
                return Err("tailoring completed with errors".into());
            }
        }
        Command::Show { app_id } => {
            let record = store
                .tailored(app_id)
                .map_err(|e| e.to_string())?
                .ok_or("no tailored CV for application")?;
            let profile = store
                .profile()
                .map_err(|e| e.to_string())?
                .ok_or("no imported profile")?;
            println!(
                "Application {app_id} — {}\nPDF: {}\n{}\n{}",
                record.engine, record.pdf_path, profile.cv.name, profile.cv.headline
            );
            for contact in &profile.cv.contact {
                println!("{contact}");
            }
            let line = |line: &ningyo_core::tailor::TailoredLine| -> Result<(), String> {
                let original = profile
                    .cv
                    .bullet(line.source)
                    .ok_or("profile changed: saved source no longer exists")?;
                println!(
                    "{} {}",
                    if original == line.text {
                        "-"
                    } else {
                        "[changed]"
                    },
                    line.text
                );
                Ok(())
            };
            if let Some(summary) = &record.cv.summary {
                line(summary)?;
            }
            for section in &record.cv.sections {
                let source = profile
                    .cv
                    .sections
                    .get(section.source)
                    .ok_or("profile changed: section missing")?;
                println!("\n{}", section_title(&source.title, record.cv.language));
                for entry in &section.entries {
                    println!(
                        "{}",
                        source
                            .entries
                            .get(entry.source)
                            .ok_or("profile changed: entry missing")?
                            .heading
                    );
                    for bullet in &entry.bullets {
                        line(bullet)?;
                    }
                }
            }
            for gap in &record.cv.gaps {
                println!("Gap: {gap}");
            }
            if let Some(reason) = store
                .setting(&fallback_key(app_id))
                .map_err(|e| e.to_string())?
                .filter(|s| !s.is_empty())
            {
                println!("Claude failed; offline fallback: {reason}");
            }
        }
    }
    Ok(())
}
