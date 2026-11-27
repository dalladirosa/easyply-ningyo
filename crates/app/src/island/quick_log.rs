//! Quick Log: the hover card's "Log Application" form (pen.dev "Quick Log Popover"), for an
//! application the user sent on their own. Pure form state, parsing and the demo-mode
//! snapshot update; `quick_log_view` paints it.

use crate::l10n::{tr, Key};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use career_protocol::{
    ActivityItem, ApplicationStatus, ApplicationSummary, BoardColumn, Compensation,
    IslandSnapshot, LogApplicationRequest, StageEvent, Timestamp,
};
use chrono::NaiveDate;
use uuid::Uuid;

/// Company, role and location; the server accepts up to 200 chars.
const SHORT_TEXT: usize = 200;
/// Job URL and note; the server accepts up to 2000 chars.
const LONG_TEXT: usize = 2000;

/// The form's inputs in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Company,
    Role,
    Stage,
    Date,
    Location,
    AnnualPay,
    Currency,
    WorkArrangement,
    Url,
    Note,
}

impl Field {
    const ORDER: [Field; 10] = [
        Field::Company,
        Field::Role,
        Field::Stage,
        Field::Date,
        Field::Location,
        Field::AnnualPay,
        Field::Currency,
        Field::WorkArrangement,
        Field::Url,
        Field::Note,
    ];

    /// The field `delta` steps away in Tab order, wrapping at both ends.
    fn step(self, delta: isize) -> Field {
        let n = Self::ORDER.len() as isize;
        let at = Self::ORDER.iter().position(|f| *f == self).unwrap_or(0) as isize;
        Self::ORDER[(at + delta).rem_euclid(n) as usize]
    }
}

/// The stage pills; each maps onto the funnel stage the hover card counts it under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Applied,
    Screen,
    Interview,
    Offer,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Applied, Stage::Screen, Stage::Interview, Stage::Offer];

    pub fn status(self) -> ApplicationStatus {
        match self {
            Stage::Applied => ApplicationStatus::Submitted,
            Stage::Screen => ApplicationStatus::Assessment,
            Stage::Interview => ApplicationStatus::Interview,
            Stage::Offer => ApplicationStatus::Offer,
        }
    }

    pub fn label(self) -> &'static str {
        tr(match self {
            Stage::Applied => Key::StageApplied,
            Stage::Screen => Key::StageScreen,
            Stage::Interview => Key::StageInterview,
            Stage::Offer => Key::StageOffer,
        })
    }

    /// `delta` pills along, stopping at the ends.
    fn step(self, delta: isize) -> Stage {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as isize;
        Self::ALL[(at + delta).clamp(0, Self::ALL.len() as isize - 1) as usize]
    }
}

pub const DEFAULT_CURRENCY: &str = "USD";
pub const CURRENCY_PRESETS: [&str; 8] = [DEFAULT_CURRENCY, "IDR", "SGD", "EUR", "GBP", "AUD", "CAD", "JPY"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkArrangement {
    #[default]
    Unspecified,
    Remote,
    Hybrid,
    OnSite,
}

impl WorkArrangement {
    pub const ALL: [Self; 4] = [Self::Unspecified, Self::Remote, Self::Hybrid, Self::OnSite];

    pub fn label(self) -> &'static str {
        tr(match self {
            Self::Unspecified => Key::WorkUnspecified,
            Self::Remote => Key::WorkRemote,
            Self::Hybrid => Key::WorkHybrid,
            Self::OnSite => Key::WorkOnSite,
        })
    }

    /// The protocol stores work mode and place in the same location string.
    fn location_tag(self) -> Option<&'static str> {
        match self {
            Self::Unspecified => None,
            Self::Remote => Some("Remote"),
            Self::Hybrid => Some("Hybrid"),
            Self::OnSite => Some("On-site"),
        }
    }

    fn step(self, delta: isize) -> Self {
        let at = Self::ALL.iter().position(|&mode| mode == self).unwrap_or(0) as isize;
        Self::ALL[(at + delta).clamp(0, Self::ALL.len() as isize - 1) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveState {
    Editing,
    /// Sent to the server; the form waits for its answer.
    Saving,
    /// The server refused or was unreachable; the draft is kept.
    Failed,
}

/// What a key press asks of the view beyond editing the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Submit,
    Cancel,
    /// ⌘V: the view reads the clipboard and calls `paste`.
    Paste,
}

#[derive(Clone, Debug)]
pub struct Form {
    pub company: TextEdit,
    pub role: TextEdit,
    pub stage: Stage,
    pub date: TextEdit,
    pub location: TextEdit,
    pub annual_pay: TextEdit,
    pub currency: TextEdit,
    pub work_arrangement: WorkArrangement,
    pub url: TextEdit,
    pub note: TextEdit,
    pub focus: Field,
    pub save: SaveState,
    /// Fields the last Save found missing or malformed; each clears when edited.
    pub invalid: Vec<Field>,
}

impl Form {
    /// Empty, dated `today`, the caret in Company.
    pub fn new(today: NaiveDate) -> Form {
        let short = TextEdit::new(false, SHORT_TEXT);
        let long = TextEdit::new(false, LONG_TEXT);
        Form {
            company: short.clone(),
            role: short.clone(),
            stage: Stage::Applied,
            date: short.with_text(&format_date(today)),
            location: short.clone(),
            annual_pay: short,
            currency: TextEdit::new(false, 16),
            work_arrangement: WorkArrangement::default(),
            url: long.clone(),
            note: long,
            focus: Field::Company,
            save: SaveState::Editing,
            invalid: Vec::new(),
        }
    }

    /// The text behind `field`; `None` for choice-only fields.
    pub fn edit(&self, field: Field) -> Option<&TextEdit> {
        match field {
            Field::Company => Some(&self.company),
            Field::Role => Some(&self.role),
            Field::Stage | Field::WorkArrangement => None,
            Field::Date => Some(&self.date),
            Field::Location => Some(&self.location),
            Field::AnnualPay => Some(&self.annual_pay),
            Field::Currency => Some(&self.currency),
            Field::Url => Some(&self.url),
            Field::Note => Some(&self.note),
        }
    }

    fn edit_mut(&mut self, field: Field) -> Option<&mut TextEdit> {
        match field {
            Field::Company => Some(&mut self.company),
            Field::Role => Some(&mut self.role),
            Field::Stage | Field::WorkArrangement => None,
            Field::Date => Some(&mut self.date),
            Field::Location => Some(&mut self.location),
            Field::AnnualPay => Some(&mut self.annual_pay),
            Field::Currency => Some(&mut self.currency),
            Field::Url => Some(&mut self.url),
            Field::Note => Some(&mut self.note),
        }
    }

    pub fn focus(&mut self, field: Field) {
        self.focus = field;
    }

    pub fn select_stage(&mut self, stage: Stage) {
        self.stage = stage;
        self.focus = Field::Stage;
        self.touched(Field::Stage);
    }

    pub fn currency_code(&self) -> Option<&str> {
        let code = self.currency.text.trim();
        if code.is_empty() {
            Some(DEFAULT_CURRENCY)
        } else {
            (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())).then_some(code)
        }
    }

    pub fn select_currency(&mut self, code: &str) {
        self.currency = self.currency.with_text(code);
        self.focus = Field::Currency;
        self.touched(Field::Currency);
    }

    pub fn select_work_arrangement(&mut self, arrangement: WorkArrangement) {
        self.work_arrangement = arrangement;
        self.focus = Field::WorkArrangement;
        self.touched(Field::Location);
    }

    /// Editing a field clears its error and the failed-save notice.
    fn touched(&mut self, field: Field) {
        self.invalid.retain(|f| *f != field);
        if self.save == SaveState::Failed {
            self.save = SaveState::Editing;
        }
    }

    /// Tab moves focus, ←/→ pick a stage or work arrangement, and ↑/↓ step the date or
    /// currency. Other keys edit the focused text. `cmd` is ⌘ or ctrl.
    pub fn key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        cmd: bool,
        shift: bool,
        today: NaiveDate,
    ) -> Action {
        match (key, self.focus) {
            ("tab", _) => {
                self.focus = self.focus.step(if shift { -1 } else { 1 });
                return Action::None;
            }
            ("left" | "right", Field::Stage) => {
                self.stage = self.stage.step(if key == "left" { -1 } else { 1 });
                self.touched(Field::Stage);
                return Action::None;
            }
            ("left" | "right", Field::WorkArrangement) => {
                self.select_work_arrangement(self.work_arrangement.step(if key == "left" { -1 } else { 1 }));
                return Action::None;
            }
            ("enter", Field::Stage | Field::WorkArrangement) => return Action::Submit,
            ("escape", Field::Stage | Field::WorkArrangement) => return Action::Cancel,
            (_, Field::Stage | Field::WorkArrangement) => return Action::None,
            ("up" | "down", Field::Currency) => {
                let at = self.currency_code()
                    .and_then(|code| CURRENCY_PRESETS.iter().position(|preset| preset.eq_ignore_ascii_case(code)));
                let next = match at {
                    Some(at) if key == "up" => at.saturating_sub(1),
                    Some(at) => (at + 1).min(CURRENCY_PRESETS.len() - 1),
                    None => 0,
                };
                self.select_currency(CURRENCY_PRESETS[next]);
                return Action::None;
            }
            ("up" | "down", Field::Date) => {
                let from = parse_date(&self.date.text, today).unwrap_or(today);
                let to = if key == "up" { from.succ_opt() } else { from.pred_opt() };
                let to = to.unwrap_or(from).min(today);
                self.date = self.date.with_text(&format_date(to));
                self.touched(Field::Date);
                return Action::None;
            }
            _ => {}
        }
        let field = self.focus;
        let Some(edit) = self.edit_mut(field) else {
            return Action::None;
        };
        match apply_key(edit, key, key_char, cmd) {
            KeyOutcome::Changed(next) => {
                *edit = next;
                self.touched(field);
                Action::None
            }
            KeyOutcome::Submit => Action::Submit,
            KeyOutcome::Cancel => Action::Cancel,
            KeyOutcome::Paste => Action::Paste,
            KeyOutcome::Ignore => Action::None,
        }
    }

    /// Clipboard text into the focused field.
    pub fn paste(&mut self, text: &str) {
        let field = self.focus;
        if let Some(edit) = self.edit_mut(field) {
            *edit = edit.paste(text);
            self.touched(field);
        }
    }

    /// The request Save sends, or the fields that need correcting first.
    pub fn request(&self, today: NaiveDate) -> Result<LogApplicationRequest, Vec<Field>> {
        let text = |e: &TextEdit| e.text.trim().to_string();
        let optional = |e: &TextEdit| Some(text(e)).filter(|s| !s.is_empty());
        let mut invalid = Vec::new();
        let (company, role) = (text(&self.company), text(&self.role));
        if company.is_empty() {
            invalid.push(Field::Company);
        }
        if role.is_empty() {
            invalid.push(Field::Role);
        }
        let applied_on = parse_date(&self.date.text, today);
        if applied_on.is_none() {
            invalid.push(Field::Date);
        }
        let place = self.location.text.trim();
        let mode = self.work_arrangement.location_tag();
        // The combined protocol field must fit the server's 200-character limit.
        if !place.is_empty()
            && place.chars().count() + mode.map_or(0, |tag| 3 + tag.len()) > SHORT_TEXT
        {
            invalid.push(Field::Location);
        }
        let pay = self.annual_pay.text.trim();
        let annual = parse_annual_pay(pay);
        if !pay.is_empty() && annual.is_none() {
            invalid.push(Field::AnnualPay);
        }
        let currency = self.currency_code();
        if currency.is_none() {
            invalid.push(Field::Currency);
        }
        let url = optional(&self.url).map(|u| normalize_url(&u));
        if matches!(url, Some(None)) {
            invalid.push(Field::Url);
        }
        let (Some(applied_on), Some(currency), true) = (applied_on, currency, invalid.is_empty()) else {
            return Err(invalid);
        };
        let location = match (place, mode) {
            ("", mode) => mode.map(str::to_owned),
            (place, None) => Some(place.to_owned()),
            (place, Some(mode)) => Some(format!("{place} · {mode}")),
        };
        Ok(LogApplicationRequest {
            company,
            role,
            status: self.stage.status(),
            applied_on,
            location,
            compensation: annual.map(|annual| Compensation {
                annual,
                currency: currency.to_ascii_uppercase(),
                detail: None,
            }),
            url: url.flatten(),
            note: optional(&self.note),
        })
    }
}

/// "Nov 23, 2026".
pub fn format_date(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}

/// A typed day that isn't in the future: "Nov 23, 2026", "23 Nov 2026", "2026-11-23",
/// "11/23/2026", "today", "yesterday", or a month and day without a year (the latest such
/// day up to `today`).
pub fn parse_date(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    let s = s.trim().trim_end_matches('.');
    let lower = s.to_lowercase();
    let day = match lower.as_str() {
        "today" => Some(today),
        "yesterday" => today.pred_opt(),
        _ => {
            const FULL: [&str; 8] = [
                "%b %d, %Y", "%b %d %Y", "%B %d, %Y", "%B %d %Y", "%Y-%m-%d", "%m/%d/%Y",
                "%d %b %Y", "%d %B %Y",
            ];
            const NO_YEAR: [&str; 4] = ["%b %d %Y", "%B %d %Y", "%d %b %Y", "%d %B %Y"];
            let full = FULL.iter().find_map(|f| NaiveDate::parse_from_str(s, f).ok());
            full.or_else(|| {
                use chrono::Datelike;
                let in_year = |y: i32| {
                    let s = format!("{} {y}", s.trim_end_matches(','));
                    NO_YEAR.iter().find_map(|f| NaiveDate::parse_from_str(&s, f).ok())
                };
                in_year(today.year())
                    .filter(|d| *d <= today)
                    .or_else(|| in_year(today.year() - 1))
            })
        }
    };
    day.filter(|d| *d <= today)
}

/// The link as sent: a scheme is added when missing ("figma.com/careers" →
/// "https://figma.com/careers"). `None` when it can't be a web address.
fn normalize_url(s: &str) -> Option<String> {
    if s.contains(char::is_whitespace) {
        return None;
    }
    let lower = s.to_lowercase();
    let (scheme, rest) = match lower.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, lower.as_str()),
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let ok = matches!(scheme, None | Some("http" | "https"))
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.');
    ok.then(|| match scheme {
        Some(_) => s.to_string(),
        None => format!("https://{s}"),
    })
}

/// A positive annual amount, with optional grouping commas, k/m shorthand, or an annual
/// suffix. Currency belongs in its own field, not in this amount.
fn parse_annual_pay(s: &str) -> Option<u32> {
    let s = match s.split_once('/') {
        Some((n, per)) if ["y", "yr", "year"].iter().any(|suffix| per.eq_ignore_ascii_case(suffix)) => n,
        Some(_) => return None,
        None => s,
    };
    let (digits, scale) = match s.char_indices().last()? {
        (i, 'k' | 'K') => (&s[..i], 1_000.0),
        (i, 'm' | 'M') => (&s[..i], 1_000_000.0),
        _ => (s, 1.0),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.') {
        return None;
    }
    let value: f64 = if digits.contains(',') {
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let mut groups = whole.split(',');
        let first = groups.next()?;
        if !(1..=3).contains(&first.len())
            || groups.any(|group| group.len() != 3 || !group.bytes().all(|b| b.is_ascii_digit()))
            || fraction.contains(',')
        {
            return None;
        }
        digits.replace(',', "").parse().ok()?
    } else {
        digits.parse().ok()?
    };
    let annual = (value * scale).round();
    (annual >= 1.0 && annual <= f64::from(u32::MAX)).then_some(annual as u32)
}

/// The line under the title: what saving does to today's count against the daily goal.
/// `sent_today` is today's submissions so far; a backdated log doesn't move it.
pub fn goal_nudge(sent_today: u32, daily_goal: u32, applied_today: bool) -> String {
    if !applied_today {
        return format!("{} {sent_today} {} {daily_goal}", tr(Key::Backdated), tr(Key::Of));
    }
    let next = sent_today + 1;
    let tail = match next.cmp(&daily_goal) {
        std::cmp::Ordering::Less => format!("{} {daily_goal}", tr(Key::Of)),
        std::cmp::Ordering::Equal => format!("({})", tr(Key::HitsTarget)),
        std::cmp::Ordering::Greater => format!("({})", tr(Key::PastTarget)),
    };
    format!("{}: {sent_today} → {next} {tail}", tr(Key::DailyGoal))
}

/// Demo mode: what the server would report after the log, applied to the local snapshot —
/// a new card first in the list, its funnel stage and sent count up, the day's momentum
/// cell up, and a "Logged …" line at the top of the activity.
pub fn apply_logged(
    snap: &mut IslandSnapshot,
    req: &LogApplicationRequest,
    id: Uuid,
    now: Timestamp,
    today: NaiveDate,
) {
    let p = &mut snap.pipeline;
    match req.status {
        ApplicationStatus::Submitted | ApplicationStatus::Unconfirmed => p.applied += 1,
        ApplicationStatus::Assessment => p.assessment += 1,
        ApplicationStatus::Interview => p.interview += 1,
        ApplicationStatus::Offer => p.offer += 1,
        _ => {}
    }
    p.sent += 1;
    let len = p.momentum.len();
    if let Some(slot) = usize::try_from((today - req.applied_on).num_days())
        .ok()
        .and_then(|ago| len.checked_sub(ago + 1))
    {
        p.momentum[slot] += 1;
    }
    snap.applications.insert(
        0,
        ApplicationSummary {
            id,
            company: req.company.clone(),
            role: req.role.clone(),
            location: req.location.clone(),
            status: req.status,
            column: BoardColumn::of(req.status),
            score: None,
            updated_at: now,
            stage_label: None,
            url: req.url.clone(),
            compensation: req.compensation.clone(),
            next_step: None,
            notes: req.note.clone(),
            timeline: vec![StageEvent { status: req.status, label: None, at: now }],
        },
    );
    let item = ActivityItem {
        id: snap.activity.iter().map(|a| a.id).max().unwrap_or(0) + 1,
        at: now,
        kind: "application.updated".into(),
        message: format!("Logged {} · {}", req.company, req.role),
        application_id: Some(id),
    };
    snap.latest = Some(item.clone());
    snap.activity.insert(0, item);
}

#[cfg(test)]
mod tests;
