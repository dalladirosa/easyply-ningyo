use super::*;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn today() -> NaiveDate {
    day(2026, 11, 26)
}

fn usd(annual: u32) -> Option<Compensation> {
    Some(Compensation { annual, currency: "USD".into(), detail: None })
}

/// Types `s` into the focused field one key at a time.
fn type_in(form: &mut Form, s: &str) {
    for c in s.chars() {
        let c = c.to_string();
        form.key(&c, Some(&c), false, false, today());
    }
}

fn filled() -> Form {
    let mut f = Form::new(today());
    type_in(&mut f, "Figma");
    f.key("tab", None, false, false, today());
    type_in(&mut f, "Senior Product Designer");
    f
}

#[test]
fn dates_parse_in_common_forms_and_never_in_the_future() {
    for s in ["Nov 23, 2026", "nov 23 2026", "November 23, 2026", "2026-11-23", "11/23/2026", "23 Nov 2026", "Nov 23"] {
        assert_eq!(parse_date(s, today()), Some(day(2026, 11, 23)), "{s}");
    }
    assert_eq!(parse_date("today", today()), Some(today()));
    assert_eq!(parse_date("Yesterday", today()), Some(day(2026, 11, 25)));
    // A month and day still ahead this year means last year.
    assert_eq!(parse_date("Dec 30", today()), Some(day(2025, 12, 30)));
    assert_eq!(parse_date("Nov 27, 2026", today()), None);
    assert_eq!(parse_date("someday", today()), None);
    assert_eq!(format_date(day(2026, 11, 3)), "Nov 3, 2026");
}

#[test]
fn annual_pay_keeps_default_usd_and_rejects_ambiguous_amounts() {
    let mut f = filled();
    f.focus(Field::AnnualPay);
    for (text, expected) in [("85,000", 85_000), ("190k/yr", 190_000), ("1.2m", 1_200_000), ("500", 500)] {
        f.annual_pay = f.annual_pay.with_text("");
        f.paste(text);
        assert_eq!(f.request(today()).unwrap().compensation, usd(expected), "{text}");
    }
    for text in ["190k Remote", "1,5m", "0", "190k/mo", "4294967296"] {
        f.annual_pay = f.annual_pay.with_text("");
        f.paste(text);
        assert_eq!(f.request(today()), Err(vec![Field::AnnualPay]), "{text}");
    }
}

#[test]
fn custom_currency_is_normalized_and_invalid_codes_can_be_corrected() {
    let mut f = filled();
    f.focus(Field::AnnualPay);
    f.paste("125k");
    f.focus(Field::Currency);
    f.paste("SEKX");
    assert_eq!(f.request(today()), Err(vec![Field::Currency]));
    f.currency = f.currency.with_text("");
    f.paste(" sek ");
    assert_eq!(f.request(today()).unwrap().compensation, Some(Compensation {
        annual: 125_000,
        currency: "SEK".into(),
        detail: None,
    }));
}

#[test]
fn arrangement_can_be_saved_without_pay_and_cleared_without_losing_the_location() {
    let mut f = filled();
    f.select_currency("IDR");
    f.select_work_arrangement(WorkArrangement::Remote);
    let req = f.request(today()).unwrap();
    assert_eq!(req.compensation, None);
    assert_eq!(req.location.as_deref(), Some("Remote"));

    f.focus(Field::Location);
    f.paste(" Jakarta ");
    f.select_work_arrangement(WorkArrangement::Unspecified);
    assert_eq!(f.request(today()).unwrap().location.as_deref(), Some("Jakarta"));

    f.focus(Field::Location);
    f.location = f.location.with_text(&"é".repeat(200));
    f.select_work_arrangement(WorkArrangement::OnSite);
    assert_eq!(f.request(today()), Err(vec![Field::Location]));
}

#[test]
fn save_needs_company_role_and_a_real_date_and_link() {
    let mut f = Form::new(today());
    assert_eq!(f.request(today()), Err(vec![Field::Company, Field::Role]));

    let mut f2 = filled();
    f2.focus(Field::Date);
    f2.date = f2.date.with_text("Dec 1, 2026");
    f2.focus(Field::Url);
    type_in(&mut f2, "not a link");
    assert_eq!(f2.request(today()), Err(vec![Field::Date, Field::Url]));

    // Editing a field clears its error.
    f.invalid = vec![Field::Company, Field::Role];
    type_in(&mut f, "F");
    assert_eq!(f.invalid, vec![Field::Role]);
}

#[test]
fn request_carries_the_typed_application() {
    let mut f = filled();
    f.select_stage(Stage::Interview);
    f.focus(Field::AnnualPay);
    type_in(&mut f, "1.2m");
    f.select_currency("IDR");
    f.focus(Field::Location);
    type_in(&mut f, "Jakarta");
    f.select_work_arrangement(WorkArrangement::Hybrid);
    f.focus(Field::Url);
    type_in(&mut f, "figma.com/careers/sr-product-designer");
    f.focus(Field::Note);
    type_in(&mut f, " Referred by Maya ");
    let req = f.request(today()).unwrap();
    assert_eq!(req, LogApplicationRequest {
        company: "Figma".into(),
        role: "Senior Product Designer".into(),
        status: ApplicationStatus::Interview,
        applied_on: today(),
        location: Some("Jakarta · Hybrid".into()),
        compensation: Some(Compensation { annual: 1_200_000, currency: "IDR".into(), detail: None }),
        url: Some("https://figma.com/careers/sr-product-designer".into()),
        note: Some("Referred by Maya".into()),
    });
}

#[test]
fn keys_move_between_fields_stages_and_days() {
    let mut f = Form::new(today());
    f.key("tab", None, false, true, today());
    assert_eq!(f.focus, Field::Note, "⇧Tab from the first field wraps to the last");
    f.focus(Field::Stage);
    f.key("right", None, false, false, today());
    f.key("right", None, false, false, today());
    assert_eq!(f.stage, Stage::Interview);
    // Typing on the pills doesn't land anywhere.
    f.key("x", Some("x"), false, false, today());
    assert_eq!(f.request(today()).unwrap_err(), vec![Field::Company, Field::Role]);
    assert_eq!(f.key("enter", None, false, false, today()), Action::Submit);

    f.focus(Field::Date);
    f.key("down", None, false, false, today());
    assert_eq!(f.date.text, "Nov 25, 2026");
    f.key("up", None, false, false, today());
    f.key("up", None, false, false, today());
    assert_eq!(f.date.text, "Nov 26, 2026", "↑ stops at today");
    assert_eq!(f.key("escape", None, false, false, today()), Action::Cancel);
    assert_eq!(f.key("v", Some("v"), true, false, today()), Action::Paste);
}

#[test]
fn keyboard_can_choose_currency_and_work_arrangement() {
    let mut f = filled();
    f.focus(Field::AnnualPay);
    type_in(&mut f, "90k");
    f.key("tab", None, false, false, today());
    f.key("down", None, false, false, today());
    f.key("tab", None, false, false, today());
    for _ in 0..3 {
        f.key("right", None, false, false, today());
    }
    let req = f.request(today()).unwrap();
    assert_eq!(req.compensation.unwrap().currency, "IDR");
    assert_eq!(req.location.as_deref(), Some("On-site"));
    assert_eq!(f.key("enter", None, false, false, today()), Action::Submit);
}

#[test]
fn nudge_reads_the_daily_goal_after_saving() {
    assert_eq!(goal_nudge(2, 3, true), "Daily goal: 2 → 3 (hits today's target)");
    assert_eq!(goal_nudge(0, 3, true), "Daily goal: 0 → 1 of 3");
    assert_eq!(goal_nudge(3, 3, true), "Daily goal: 3 → 4 (past today's target)");
    assert_eq!(goal_nudge(2, 3, false), "Backdated, so today stays at 2 of 3");
}

#[test]
fn demo_log_counts_toward_funnel_momentum_and_activity() {
    let mut snap = crate::demo::snapshot();
    let before = snap.clone();
    let mut f = filled();
    f.focus(Field::AnnualPay);
    f.paste("85,000");
    f.select_currency("EUR");
    f.select_work_arrangement(WorkArrangement::Remote);
    let mut req = f.request(today()).unwrap();
    req.applied_on = today() - chrono::Days::new(2);
    let id = Uuid::new_v4();
    apply_logged(&mut snap, &req, id, chrono::Utc::now(), today());

    let (p, q) = (&before.pipeline, &snap.pipeline);
    assert_eq!((q.applied, q.sent), (p.applied + 1, p.sent + 1));
    let n = q.momentum.len();
    assert_eq!(q.momentum[n - 3], p.momentum[n - 3] + 1);
    assert_eq!(q.momentum[n - 1], p.momentum[n - 1]);
    assert_eq!(snap.applications[0].id, id);
    assert_eq!(snap.applications[0].column, BoardColumn::of(ApplicationStatus::Submitted));
    assert_eq!(snap.applications[0].location.as_deref(), Some("Remote"));
    assert_eq!(snap.applications[0].compensation, Some(Compensation {
        annual: 85_000,
        currency: "EUR".into(),
        detail: None,
    }));
    assert_eq!(snap.activity[0].message, "Logged Figma · Senior Product Designer");
    assert_eq!(snap.latest.as_ref().map(|a| a.application_id), Some(Some(id)));
}
