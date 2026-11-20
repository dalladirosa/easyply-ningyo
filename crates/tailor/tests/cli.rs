use std::path::Path;
use std::process::{Command, Output};

fn cli(db: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ningyo-tailor"));
    command
        .env_remove("NINGYO_DB")
        .env_remove("ANTHROPIC_API_KEY");
    if let Some(db) = db {
        command.arg("--db").arg(db);
    }
    command.args(args).output().unwrap()
}

#[test]
fn requires_database_and_runs_import_run_show() {
    let missing = cli(None, &["run"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--db or NINGYO_DB is required"));
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cli.sqlite3");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample-cv.md");
    let imported = cli(Some(&db), &["import", sample.to_str().unwrap()]);
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(String::from_utf8_lossy(&imported.stdout).contains("Imported Sari Pratama"));
    let store = ningyo_core::Store::open(&db).unwrap();
    let app = store
        .insert(
            &ningyo_core::NewApplication {
                company: "Contoh".into(),
                role: "Rust SQL Engineer".into(),
                match_pct: 100,
            },
            1,
        )
        .unwrap();
    let run = cli(Some(&db), &["run"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("1 tailored, 0 errors"));
    let saved = store.tailored(app.id).unwrap().unwrap();
    assert!(Path::new(&saved.pdf_path).is_file());
    let show = cli(Some(&db), &["show", &app.id.to_string()]);
    assert!(show.status.success());
    assert!(String::from_utf8_lossy(&show.stdout).contains("Sari Pratama"));
    let mut changed = saved;
    changed.cv.sections[0].entries[0].bullets[0].text =
        "software engineer building reliable services".into();
    store.save_tailored(&changed).unwrap();
    assert!(
        String::from_utf8_lossy(&cli(Some(&db), &["show", &app.id.to_string()]).stdout)
            .contains("[changed]")
    );
    assert!(!cli(Some(&db), &["show", "999"]).status.success());
    assert!(!cli(Some(&db), &["import", "/does/not/exist.txt"])
        .status
        .success());
}
