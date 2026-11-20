use ningyo_core::{Rules, Salary, SalaryInterval, Source, Store, Watch, WorkMode};
use ningyo_discovery::{
    feed_url, has_relocation, in_indonesia, match_job, parse_postings, run_pass, Fetch,
};
use std::cell::Cell;

const GH: &str = include_str!("fixtures/greenhouse.json");
const LEVER: &str = include_str!("fixtures/lever.json");

#[test]
fn descriptions_are_plain_and_duplicates_fill_only_missing_text() {
    use ningyo_discovery::parse_postings_with_text;
    const DESCRIPTION: &str = include_str!("fixtures/greenhouse-description.json");
    struct DescriptionFetch;
    impl Fetch for DescriptionFetch {
        fn get(&self, url: &str) -> Result<String, String> {
            Ok(if url.contains("greenhouse") {
                DESCRIPTION
            } else {
                LEVER
            }
            .into())
        }
    }
    let gh = parse_postings_with_text(&watch(Source::Greenhouse), DESCRIPTION).unwrap();
    assert_eq!(
        gh[0].1,
        "About the role Support hotels & partners. Use SQL <daily>"
    );
    assert!(gh[1].1.is_empty());
    let encoded = DESCRIPTION.replace("<h2>About the role</h2><p>Support hotels &amp; partners.</p><ul><li>Use SQL &lt;daily&gt;</li></ul><script>ignore()</script>", "&lt;p&gt;Rust &amp;amp; SQL&lt;/p&gt;");
    assert_eq!(
        parse_postings_with_text(&watch(Source::Greenhouse), &encoded).unwrap()[0].1,
        "Rust & SQL"
    );
    let lever = parse_postings_with_text(&watch(Source::Lever), LEVER).unwrap();
    assert_eq!(lever[0].1, "Join our team.\nSupport customers & partners.\nBuild lasting relationships.\nEqual opportunity employer.\nRequirements Know SQL & analytics");
    let store = Store::open_in_memory().unwrap();
    store.add_watch(&watch(Source::Greenhouse)).unwrap();
    store.add_watch(&watch(Source::Lever)).unwrap();
    let old = store.record_job(&gh[0].0, Some(100), 1).unwrap().unwrap();
    let fetch = DescriptionFetch;
    run_pass(&store, &fetch, 2).unwrap();
    assert_eq!(store.job_text(old.id).unwrap(), Some(gh[0].1.clone()));
    assert_eq!(
        store
            .job_for_application(old.application.unwrap().id)
            .unwrap()
            .unwrap()
            .1,
        Some(gh[0].1.clone())
    );
    let lever_id = store
        .job_id(Source::Lever, &lever[0].0.external_id)
        .unwrap()
        .unwrap();
    assert_eq!(store.job_text(lever_id).unwrap(), Some(lever[0].1.clone()));
    store.set_job_text(old.id, "Keep existing text").unwrap();
    run_pass(&store, &fetch, 3).unwrap();
    assert_eq!(
        store.job_text(old.id).unwrap().as_deref(),
        Some("Keep existing text")
    );
    store.set_job_text(old.id, "  ").unwrap();
    run_pass(&store, &fetch, 4).unwrap();
    assert_eq!(store.job_text(old.id).unwrap(), Some(gh[0].1.clone()));
    assert!(parse_postings_with_text(&watch(Source::Lever), "bad").is_err());
}

#[test]
fn rematching_adds_removes_restores_and_refreshes_without_fetching() {
    use ningyo_discovery::{rematch, save_rules};
    let store = Store::open_in_memory().unwrap();
    store.set_running(false).unwrap();
    let mut job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    job.remote = true;
    job.relocation = true;
    job.mode = WorkMode::Hybrid;
    job.salary_min = Some(6000.0);
    job.salary_max = Some(8000.0);
    job.salary_interval = SalaryInterval::Month;
    store.record_job(&job, None, 1).unwrap();
    let mut rules = Rules {
        min_salary_abroad: Some(Salary {
            amount: 60000.0,
            currency: "USD".into(),
        }),
        prefer_remote: true,
        prefer_relocation: true,
        mode: WorkMode::Hybrid,
        ..Rules::default()
    };
    assert_eq!(save_rules(&store, &rules, 2).unwrap().added, 1);
    let app = store.list().unwrap().remove(0);
    assert_eq!(app.priority, 3);
    assert_eq!(app.match_pct, 100);
    assert_eq!(
        app.status,
        ningyo_core::Status::InStage(ningyo_core::Stage::Found)
    );
    rules.prefer_remote = false;
    rules.prefer_relocation = false;
    rules.locations = vec!["Atlantis".into()];
    assert_eq!(save_rules(&store, &rules, 3).unwrap().removed, 1);
    assert!(store.list().unwrap().is_empty());
    rules.locations.clear();
    assert_eq!(save_rules(&store, &rules, 4).unwrap().added, 1);
    let restored = store.list().unwrap().remove(0);
    assert_eq!(restored.priority, 0);
    rules.min_salary_abroad.as_mut().unwrap().currency = "EUR".into();
    save_rules(&store, &rules, 5).unwrap();
    let refreshed = store.list().unwrap().remove(0);
    assert_eq!(refreshed.match_pct, 50);
    assert_eq!(refreshed.updated_at, restored.updated_at);
    rules.prefer_remote = true;
    save_rules(&store, &rules, 5).unwrap();
    let reprioritized = store.list().unwrap().remove(0);
    assert_eq!(reprioritized.id, refreshed.id);
    assert_eq!(reprioritized.priority, 1);
    assert_eq!(reprioritized.updated_at, refreshed.updated_at);
    rules.mode = WorkMode::Onsite;
    assert_eq!(save_rules(&store, &rules, 6).unwrap().removed, 1);
    rules.mode = WorkMode::Hybrid;
    rules.min_salary_abroad.as_mut().unwrap().currency = "USD".into();
    rules.min_salary_abroad.as_mut().unwrap().amount = 100000.0;
    assert_eq!(save_rules(&store, &rules, 7).unwrap().added, 0);
    rules.min_salary_abroad.as_mut().unwrap().amount = 60000.0;
    assert_eq!(save_rules(&store, &rules, 8).unwrap().added, 1);
    rules.skipped_companies = vec![job.company];
    assert_eq!(save_rules(&store, &rules, 9).unwrap().removed, 1);
    rules.skipped_companies.clear();
    assert_eq!(save_rules(&store, &rules, 10).unwrap().added, 1);
    assert_eq!(rematch(&store, 11).unwrap(), Default::default());
}

#[test]
fn rematching_preserves_user_actions_and_unlinked_applications() {
    use ningyo_core::{NewApplication, Stage, Status};
    use ningyo_discovery::save_rules;
    let store = Store::open_in_memory().unwrap();
    let manual = store
        .insert(
            &NewApplication {
                company: "Manual".into(),
                role: "Role".into(),
                match_pct: 88,
            },
            1,
        )
        .unwrap();
    let mut job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    let mut protected = Vec::new();
    for n in 0..3 {
        job.external_id = n.to_string();
        let app = store
            .record_job(&job, Some(100), 2)
            .unwrap()
            .unwrap()
            .application
            .unwrap();
        if n == 0 {
            store
                .set_status(app.id, &Status::InStage(Stage::Matched), 2)
                .unwrap();
        } else if n == 1 {
            store
                .set_status(app.id, &Status::InStage(Stage::Matched), 2)
                .unwrap();
            store
                .set_status(app.id, &Status::InStage(Stage::Found), 2)
                .unwrap();
        } else {
            store.acknowledge(app.id).unwrap();
        }
        protected.push(
            store
                .list()
                .unwrap()
                .into_iter()
                .find(|a| a.id == app.id)
                .unwrap(),
        );
    }
    let rules = Rules {
        skipped_companies: vec![job.company],
        ..Rules::default()
    };
    let report = save_rules(&store, &rules, 3).unwrap();
    assert_eq!(report.kept_acted, 3);
    assert_eq!(report.removed, 0);
    let apps = store.list().unwrap();
    assert!(apps.contains(&manual));
    for before in protected {
        let after = apps.iter().find(|a| a.id == before.id).unwrap();
        assert_eq!(after.status, before.status);
        assert_eq!(after.updated_at, before.updated_at);
        assert_eq!(after.acknowledged, before.acknowledged);
    }
    assert_eq!(save_rules(&store, &Rules::default(), 4).unwrap().added, 0);
    assert_eq!(apps.len(), 4);
}

#[test]
fn rematching_empty_store_is_empty() {
    assert_eq!(
        ningyo_discovery::rematch(&Store::open_in_memory().unwrap(), 1).unwrap(),
        Default::default()
    );
}

fn watch(source: Source) -> Watch {
    Watch {
        source,
        token: "demo".into(),
        name: "Demo".into(),
    }
}

#[test]
fn parses_live_shapes_and_structured_salary() {
    let jobs = parse_postings(&watch(Source::Greenhouse), GH).unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].external_id, "8365363");
    assert_eq!(jobs[0].mode, WorkMode::Hybrid);
    assert!(!jobs[0].remote);
    assert!(jobs[1].remote);
    assert_eq!(jobs[1].mode, WorkMode::Remote);
    assert!(jobs.iter().all(|j| j.salary_min.is_none()));
    let jobs = parse_postings(&watch(Source::Lever), LEVER).unwrap();
    assert_eq!(jobs[0].title, "Customer Success Manager");
    assert_eq!(jobs[0].company, "Demo");
    assert_eq!(jobs[0].salary_min, Some(85000.0));
    assert_eq!(jobs[0].salary_max, Some(175000.0));
    assert_eq!(jobs[0].salary_currency.as_deref(), Some("USD"));
    assert_eq!(jobs[1].mode, WorkMode::Onsite);
    let body = LEVER.replace("hybrid", "remote");
    assert!(parse_postings(&watch(Source::Lever), &body).unwrap()[0].remote);
}

#[test]
fn parsers_handle_empty_optional_and_invalid_data() {
    for (source, empty) in [
        (Source::Greenhouse, r#"{"jobs":[]}"#),
        (Source::Lever, "[]"),
    ] {
        assert!(parse_postings(&watch(source), empty).unwrap().is_empty());
        for invalid in ["not json", "{}", r#"[{"id":1}]"#] {
            assert!(parse_postings(&watch(source), invalid).is_err());
        }
    }
    let body = r#"[{"id":"1","text":"Role","hostedUrl":"https://example.com","categories":{}}]"#;
    let job = parse_postings(&watch(Source::Lever), body)
        .unwrap()
        .remove(0);
    assert_eq!(job.mode, WorkMode::Any);
    assert_eq!(job.salary_min, None);
    assert_eq!(job.location, "");
}

#[test]
fn matches_roles_company_and_empty_rules() {
    let job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    let mut rules = Rules::default();
    assert_eq!(match_job(&rules, &job).pct, 100);
    assert!(match_job(&rules, &job).matched);
    rules.roles = vec!["dentist".into(), "SUCCESS".into()];
    assert!(match_job(&rules, &job).matched);
    rules.roles = vec!["Engineer".into()];
    assert!(!match_job(&rules, &job).matched);
    rules.roles.clear();
    rules.skipped_companies = vec!["Other".into()];
    assert!(match_job(&rules, &job).matched);
    rules.skipped_companies.push("dEmO".into());
    let result = match_job(&rules, &job);
    assert!(!result.matched);
    assert!(result.reasons.iter().any(|s| s.contains("company")));
}

#[test]
fn matches_location_and_each_work_mode() {
    let jobs = parse_postings(&watch(Source::Greenhouse), GH).unwrap();
    let mut rules = Rules {
        locations: vec!["spain".into()],
        ..Rules::default()
    };
    assert!(match_job(&rules, &jobs[0]).matched);
    rules.locations = vec!["Tokyo".into()];
    assert!(!match_job(&rules, &jobs[0]).matched);
    assert!(match_job(&rules, &jobs[1]).matched);
    for mode in [
        WorkMode::Any,
        WorkMode::Remote,
        WorkMode::Hybrid,
        WorkMode::Onsite,
    ] {
        rules.mode = mode;
        assert_eq!(
            match_job(&rules, &jobs[1]).matched,
            matches!(mode, WorkMode::Any | WorkMode::Remote)
        );
    }
    rules.locations.clear();
    rules.mode = WorkMode::Hybrid;
    assert!(match_job(&rules, &jobs[0]).matched);
    let onsite = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(1);
    rules.mode = WorkMode::Onsite;
    assert!(match_job(&rules, &onsite).matched);
    let mut unknown = onsite;
    unknown.mode = WorkMode::Any;
    for mode in [WorkMode::Onsite, WorkMode::Hybrid, WorkMode::Remote] {
        rules.mode = mode;
        let result = match_job(&rules, &unknown);
        assert!(result.matched);
        assert_eq!(result.pct, 0);
        assert_eq!(result.reasons, vec!["work mode: unknown"]);
    }
}

#[test]
fn salary_unknown_currency_and_percentage() {
    let mut job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    let mut rules = Rules {
        roles: vec!["Manager".into()],
        min_salary_abroad: Some(Salary {
            amount: 85000.0,
            currency: "usd".into(),
        }),
        ..Rules::default()
    };
    assert_eq!(match_job(&rules, &job).pct, 100);
    rules.min_salary_abroad.as_mut().unwrap().amount = 85001.0;
    assert!(!match_job(&rules, &job).matched);
    assert_eq!(match_job(&rules, &job).pct, 50);
    rules.min_salary_abroad.as_mut().unwrap().currency = "IDR".into();
    assert!(match_job(&rules, &job).matched);
    assert_eq!(match_job(&rules, &job).pct, 50);
    job.salary_min = None;
    job.salary_max = None;
    job.salary_currency = None;
    assert!(match_job(&rules, &job).matched);
    assert_eq!(match_job(&rules, &job).pct, 50);
}

#[test]
fn relocation_detection_and_feed_description_fields() {
    for text in [
        "Relocation support",
        "relocation assistance",
        "RELOCATION PACKAGE",
        "help you relocate",
        "&lt;p&gt;Relocation&lt;/p&gt;",
    ] {
        assert!(has_relocation(text));
    }
    for text in ["", "visa sponsorship", "remote work"] {
        assert!(!has_relocation(text));
    }
    for field in [
        "descriptionPlain",
        "additionalPlain",
        "openingPlain",
        "descriptionBodyPlain",
    ] {
        let body = format!(
            r#"[{{"id":"1","text":"Engineer","hostedUrl":"https://example.com","categories":{{}},"{field}":"Relocation support"}}]"#
        );
        assert!(parse_postings(&watch(Source::Lever), &body).unwrap()[0].relocation);
    }
    let body = r#"[{"id":"1","text":"Engineer","hostedUrl":"https://example.com","categories":{},"lists":[{"text":"Benefits","content":"Relocation assistance"}]}]"#;
    assert!(parse_postings(&watch(Source::Lever), body).unwrap()[0].relocation);
    let body = GH.replace(
        "\"title\":",
        "\"content\":\"&lt;p&gt;Help you relocate&lt;/p&gt;\",\"title\":",
    );
    assert!(parse_postings(&watch(Source::Greenhouse), &body).unwrap()[0].relocation);
    assert!(!parse_postings(&watch(Source::Greenhouse), GH).unwrap()[0].relocation);
}

#[test]
fn indonesia_detection_uses_location_or_idr() {
    let mut job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    for location in [
        "Indonesia",
        "Jakarta",
        "Bandung",
        "Surabaya",
        "Yogyakarta",
        "Bali",
        "Denpasar",
        "Medan",
        "Semarang",
        "Tangerang",
        "Bekasi",
        "Depok",
    ] {
        job.location = format!("Remote - {}", location.to_uppercase());
        assert!(in_indonesia(&job), "{location}");
    }
    for location in ["Remote", "", "Singapore", "New York"] {
        job.location = location.into();
        assert!(!in_indonesia(&job));
    }
    job.salary_currency = Some("idr".into());
    assert!(in_indonesia(&job));
}

#[test]
fn salary_periods_and_regional_minima() {
    let mut job = parse_postings(&watch(Source::Lever), LEVER)
        .unwrap()
        .remove(0);
    let rules = Rules {
        min_salary: Some(Salary {
            amount: 20_800_000.0,
            currency: "IDR".into(),
        }),
        min_salary_abroad: Some(Salary {
            amount: 100_000.0,
            currency: "USD".into(),
        }),
        ..Rules::default()
    };
    job.location = "Remote".into();
    for (interval, threshold) in [
        (SalaryInterval::Year, 100_000.0),
        (SalaryInterval::Month, 100_000.0 / 12.0),
        (SalaryInterval::Hour, 100_000.0 / 2080.0),
        (SalaryInterval::Day, 100_000.0 / 260.0),
        (SalaryInterval::Week, 100_000.0 / 52.0),
    ] {
        job.salary_interval = interval;
        job.salary_min = Some(threshold + 0.01);
        assert!(match_job(&rules, &job).matched, "{interval:?}");
        job.salary_min = Some(threshold - 0.01);
        assert!(!match_job(&rules, &job).matched, "{interval:?}");
    }
    job.salary_currency = Some("IDR".into());
    for (interval, amount) in [
        (SalaryInterval::Month, 20_800_000.0),
        (SalaryInterval::Year, 249_600_000.0),
        (SalaryInterval::Hour, 120_000.0),
    ] {
        job.salary_interval = interval;
        job.salary_min = Some(amount);
        assert!(match_job(&rules, &job).matched);
        job.salary_min = Some(amount - 1.0);
        assert!(!match_job(&rules, &job).matched);
    }
    job.salary_currency = Some("EUR".into());
    job.location = "Jakarta".into();
    assert_eq!(match_job(&rules, &job).reasons, ["salary: unknown"]);
    job.salary_currency = Some("IDR".into());
    job.salary_interval = SalaryInterval::Month;
    job.salary_min = None;
    job.salary_max = Some(20_800_000.0);
    assert!(match_job(&rules, &job).matched);
    job.salary_max = None;
    assert_eq!(match_job(&rules, &job).pct, 0);
    assert!(
        match_job(
            &Rules {
                min_salary_abroad: rules.min_salary_abroad.clone(),
                ..Rules::default()
            },
            &job
        )
        .matched
    );
    job.location = "Remote".into();
    job.salary_currency = Some("USD".into());
    assert_eq!(
        match_job(
            &Rules {
                min_salary: rules.min_salary.clone(),
                ..Rules::default()
            },
            &job
        )
        .pct,
        100
    );
}

#[test]
fn lever_salary_interval_parses_and_defaults_to_year() {
    for (value, expected) in [
        ("per-month-salary", SalaryInterval::Month),
        ("per-year-salary", SalaryInterval::Year),
        ("per-hour-wage", SalaryInterval::Hour),
        ("per-day-wage", SalaryInterval::Day),
        ("per-week-wage", SalaryInterval::Week),
        ("unknown", SalaryInterval::Year),
    ] {
        let body = format!(
            r#"[{{"id":"1","text":"Engineer","hostedUrl":"https://example.com","categories":{{}},"salaryRange":{{"min":10,"currency":"USD","interval":"{value}"}}}}]"#
        );
        assert_eq!(
            parse_postings(&watch(Source::Lever), &body).unwrap()[0].salary_interval,
            expected
        );
    }
    assert_eq!(
        parse_postings(&watch(Source::Lever), LEVER).unwrap()[0].salary_interval,
        SalaryInterval::Year
    );
}

struct FakeFetch {
    calls: Cell<usize>,
}
impl Fetch for FakeFetch {
    fn get(&self, url: &str) -> Result<String, String> {
        self.calls.set(self.calls.get() + 1);
        if url.contains("broken") {
            Err("network failure".into())
        } else if url.contains("malformed") {
            Ok("not JSON".into())
        } else if url.contains("greenhouse") {
            Ok(GH.into())
        } else {
            Ok(LEVER.into())
        }
    }
}

#[test]
fn pass_persists_matches_deduplicates_and_continues_after_errors() {
    let store = Store::open_in_memory().unwrap();
    for source in [Source::Greenhouse, Source::Lever] {
        store.add_watch(&watch(source)).unwrap();
    }
    for token in ["broken", "malformed"] {
        store
            .add_watch(&Watch {
                token: token.into(),
                ..watch(Source::Greenhouse)
            })
            .unwrap();
    }
    store
        .set_rules(&Rules {
            roles: vec!["Manager".into()],
            ..Rules::default()
        })
        .unwrap();
    let fetch = FakeFetch {
        calls: Cell::new(0),
    };
    let report = run_pass(&store, &fetch, 123).unwrap();
    assert_eq!((report.fetched, report.new, report.matched), (4, 4, 2));
    assert_eq!(
        report
            .companies
            .iter()
            .filter(|c| !c.errors.is_empty())
            .count(),
        2
    );
    assert_eq!(store.list().unwrap().len(), 2);
    assert!(store
        .list()
        .unwrap()
        .iter()
        .all(|a| a.updated_at == 123 && a.match_pct == 100));
    let report = run_pass(&store, &fetch, 456).unwrap();
    assert_eq!((report.fetched, report.new, report.matched), (4, 0, 0));
    store.set_running(false).unwrap();
    let before = fetch.calls.get();
    let report = run_pass(&store, &fetch, 789).unwrap();
    assert_eq!(report.fetched, 0);
    assert!(report.companies.is_empty());
    assert_eq!(fetch.calls.get(), before);
}

#[test]
fn empty_watch_list_and_invalid_token_do_not_fetch() {
    let store = Store::open_in_memory().unwrap();
    let fetch = FakeFetch {
        calls: Cell::new(0),
    };
    assert_eq!(run_pass(&store, &fetch, 1).unwrap().new, 0);
    let bad = Watch {
        token: "../escape".into(),
        ..watch(Source::Lever)
    };
    assert!(feed_url(&bad).is_err());
    store.add_watch(&bad).unwrap();
    assert_eq!(
        run_pass(&store, &fetch, 1).unwrap().companies[0]
            .errors
            .len(),
        1
    );
    assert_eq!(fetch.calls.get(), 0);
}
