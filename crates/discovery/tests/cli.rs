use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ningyo-discover"))
        .env_remove("NINGYO_DB")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_requires_explicit_nonempty_database() {
    let output = cli(&["rules", "show"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--db or NINGYO_DB is required"));
    assert!(!cli(&["--db", "", "run"]).status.success());
}

#[test]
fn rules_set_rematches_existing_postings() {
    use ningyo_core::{Source, Store, Watch};
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "ningyo-rematch-cli-{}-{nonce}.sqlite3",
        std::process::id()
    ));
    {
        let store = Store::open(&path).unwrap();
        store.set_running(false).unwrap();
        let jobs = ningyo_discovery::parse_postings(
            &Watch {
                source: Source::Lever,
                token: "demo".into(),
                name: "Demo".into(),
            },
            include_str!("fixtures/lever.json"),
        )
        .unwrap();
        for job in jobs {
            store.record_job(&job, None, 1).unwrap();
        }
    }
    for (amount, expected) in [("60000", 2), ("300000", 0), ("60000", 2)] {
        let output = cli(&[
            "--db",
            path.to_str().unwrap(),
            "rules",
            "set",
            "--min-salary-abroad",
            amount,
            "--abroad-currency",
            "USD",
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(Store::open(&path).unwrap().list().unwrap().len(), expected);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn cli_validates_salary_and_modes() {
    for args in [
        vec!["rules", "set", "--min-salary", "10"],
        vec!["rules", "set", "--currency", "IDR"],
        vec!["rules", "set", "--min-salary", "NaN", "--currency", "IDR"],
        vec!["rules", "set", "--mode", "invalid"],
        vec!["rules", "set", "--min-salary-abroad", "10"],
        vec!["rules", "set", "--abroad-currency", "USD"],
        vec![
            "rules",
            "set",
            "--min-salary-abroad",
            "NaN",
            "--abroad-currency",
            "USD",
        ],
    ] {
        assert!(!cli(&args).status.success());
    }
}

#[test]
fn cli_round_trips_rules_and_watch_list() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("ningyo-cli-{}-{nonce}.sqlite3", std::process::id()));
    let db = path.to_str().unwrap();
    let run = |args: &[&str]| {
        let mut all = vec!["--db", db];
        all.extend_from_slice(args);
        let output = cli(&all);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(run(&["run"]).contains("0 fetched, 0 new, 0 matched"));
    run(&[
        "rules",
        "set",
        "--role",
        "engineer",
        "--role",
        "designer",
        "--location",
        "Jakarta",
        "--mode",
        "remote",
        "--min-salary",
        "15000000",
        "--currency",
        "IDR",
        "--min-salary-abroad",
        "100000",
        "--abroad-currency",
        "USD",
        "--prefer-remote",
        "--prefer-relocation",
        "--skip",
        "Skip",
    ]);
    let rules = run(&["rules", "show"]);
    for value in [
        "engineer", "designer", "Jakarta", "Remote", "15000000", "IDR", "Skip",
    ] {
        assert!(rules.contains(value));
    }
    assert!(rules.contains("100000"));
    assert!(rules.contains("USD"));
    assert!(rules.contains("prefer_remote: true"));
    assert!(rules.contains("prefer_relocation: true"));
    run(&["watch", "add", "greenhouse", "demo", "--name", "Demo"]);
    assert!(run(&["watch", "list"]).contains("greenhouse demo Demo"));
    run(&["watch", "remove", "greenhouse", "demo"]);
    assert!(run(&["watch", "list"]).is_empty());
    run(&["rules", "set"]);
    assert!(!run(&["rules", "show"]).contains("engineer"));
    let output = Command::new(env!("CARGO_BIN_EXE_ningyo-discover"))
        .env("NINGYO_DB", db)
        .args(["rules", "show"])
        .output()
        .unwrap();
    assert!(output.status.success());
    std::fs::remove_file(path).unwrap();
}
