//! The tracker window's view-model, derived from an `IslandSnapshot`. Pure: the stage, count
//! and next-step rules are tested here without a window. The funnel, reply rate and momentum
//! come from `snapshot.pipeline` through the hover card's own helpers, so both always agree.

use crate::island::compact::{active, padded_momentum, reply_pct, streak, week_sent};
use crate::island::Goals;
use career_protocol::{ApplicationStatus, IslandSnapshot};
use chrono::{DateTime, Datelike, Local};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Indigo,
    Amber,
    Orange,
    Teal,
    Red,
}

/// Where an application stands, in pipeline order. Several wire statuses share a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Discovered,
    Shortlisted,
    Preparing,
    NeedsYou,
    Attention,
    Applied,
    Screening,
    Interview,
    Offer,
    Rejected,
    Withdrawn,
    Closed,
}

/// The four post-submit stages the progress dots and the timeline walk through.
pub const PIPELINE: [Stage; 4] = [Stage::Applied, Stage::Screening, Stage::Interview, Stage::Offer];

impl Stage {
    pub fn of(status: ApplicationStatus) -> Stage {
        use ApplicationStatus as S;
        match status {
            S::Discovered | S::Evaluated => Stage::Discovered,
            S::Shortlisted => Stage::Shortlisted,
            S::Preparing | S::Prepared => Stage::Preparing,
            S::AwaitingApproval | S::ReadyToSubmit | S::Submitting | S::ManualHandoff => {
                Stage::NeedsYou
            }
            S::Failed | S::NeedsReview => Stage::Attention,
            S::Submitted | S::Unconfirmed => Stage::Applied,
            S::Assessment => Stage::Screening,
            S::Interview => Stage::Interview,
            S::Offer => Stage::Offer,
            S::Rejected => Stage::Rejected,
            S::Withdrawn => Stage::Withdrawn,
            S::Skipped | S::Closed => Stage::Closed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Stage::Discovered => "Discovered",
            Stage::Shortlisted => "Shortlisted",
            Stage::Preparing => "Preparing",
            Stage::NeedsYou => "Needs You",
            Stage::Attention => "Attention",
            Stage::Applied => "Applied",
            Stage::Screening => "Screening",
            Stage::Interview => "Interview",
            Stage::Offer => "Offer",
            Stage::Rejected => "Rejected",
            Stage::Withdrawn => "Withdrawn",
            Stage::Closed => "Closed",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Stage::Discovered | Stage::Shortlisted | Stage::Preparing => Tone::Muted,
            Stage::Rejected | Stage::Withdrawn | Stage::Closed => Tone::Muted,
            Stage::NeedsYou | Stage::Interview => Tone::Orange,
            Stage::Attention => Tone::Red,
            Stage::Applied => Tone::Indigo,
            Stage::Screening => Tone::Amber,
            Stage::Offer => Tone::Teal,
        }
    }

    /// How many of the four `PIPELINE` dots are filled.
    pub fn progress(self) -> usize {
        PIPELINE.iter().position(|s| *s == self).map_or(0, |i| i + 1)
    }

    pub fn archived(self) -> bool {
        matches!(self, Stage::Rejected | Stage::Withdrawn | Stage::Closed)
    }
}

/// Sidebar sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    All,
    Upcoming,
    Interviews,
    Offers,
    Archived,
}

impl Nav {
    pub const ALL: [Nav; 5] = [Nav::All, Nav::Upcoming, Nav::Interviews, Nav::Offers, Nav::Archived];

    pub fn label(self) -> &'static str {
        match self {
            Nav::All => "All Applications",
            Nav::Upcoming => "Upcoming",
            Nav::Interviews => "Interviews",
            Nav::Offers => "Offers",
            Nav::Archived => "Archived",
        }
    }

    pub fn contains(self, stage: Stage) -> bool {
        match self {
            Nav::All => !stage.archived(),
            // Everything waiting on a move from you.
            Nav::Upcoming => matches!(
                stage,
                Stage::NeedsYou | Stage::Attention | Stage::Screening | Stage::Interview | Stage::Offer
            ),
            Nav::Interviews => matches!(stage, Stage::Screening | Stage::Interview),
            Nav::Offers => stage == Stage::Offer,
            Nav::Archived => stage.archived(),
        }
    }
}

/// Stage chips above the table; they narrow the current `Nav`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Applied,
    Interview,
    Offer,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Applied, Filter::Interview, Filter::Offer];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Applied => "Applied",
            Filter::Interview => "Interview",
            Filter::Offer => "Offer",
        }
    }

    pub fn contains(self, stage: Stage) -> bool {
        match self {
            Filter::All => true,
            Filter::Applied => stage == Stage::Applied,
            Filter::Interview => matches!(stage, Stage::Screening | Stage::Interview),
            Filter::Offer => stage == Stage::Offer,
        }
    }
}

/// What to do next: the server's step when it sent one, else derived from the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextStep {
    /// Table cell text: "Respond Thu", "Tom 10:00", "Just logged".
    pub short: String,
    /// Inspector sentence: "Respond to recruiter by Thu 5:00 PM".
    pub long: String,
    /// Shown in the stage colour: a deadline that is yours to meet.
    pub urgent: bool,
}

fn derived_next(stage: Stage, days_idle: i64) -> NextStep {
    let (short, long, urgent) = match stage {
        Stage::Discovered => ("Evaluating", "The agent is scoring this role against your profile.", false),
        Stage::Shortlisted => ("Prepare", "Prepare a tailored application package.", false),
        Stage::Preparing => ("Tailoring", "The agent is tailoring your CV and answers.", false),
        Stage::NeedsYou => ("Approve", "Review and approve the agent's answers before submitting.", true),
        Stage::Attention => ("Review", "Something went wrong. Review this application.", true),
        Stage::Applied if days_idle < 1 => ("Just logged", "Submitted today. Give it a few days.", false),
        Stage::Applied if days_idle >= 7 => {
            return NextStep {
                short: "Follow up".into(),
                long: format!("No reply in {days_idle} days. Consider a short follow-up."),
                urgent: true,
            }
        }
        Stage::Applied => ("Awaiting reply", "Waiting to hear back from the team.", false),
        Stage::Screening => ("Complete screen", "Complete the screening step.", false),
        Stage::Interview => ("Prepare", "Prepare for the interview: stories, questions, logistics.", false),
        Stage::Offer => ("Respond", "Respond to the offer.", true),
        Stage::Rejected | Stage::Withdrawn | Stage::Closed => ("Closed", "No further steps.", false),
    };
    NextStep { short: short.into(), long: long.into(), urgent }
}

fn wire_next(step: &career_protocol::NextStep, now: DateTime<Local>) -> NextStep {
    let what = step.detail.as_deref().unwrap_or(&step.label);
    match step.at.map(|t| t.with_timezone(&Local)) {
        Some(at) if step.due => NextStep {
            short: format!("{} {}", step.label, day_name(at, now, ["Today", "Tom"])),
            long: format!(
                "{what} by {} {}",
                day_name(at, now, ["today", "tomorrow"]),
                at.format("%-I:%M %p")
            ),
            urgent: true,
        },
        Some(at) => NextStep {
            short: when(at, now),
            long: format!("{what} · {}", when(at, now)),
            urgent: false,
        },
        None => NextStep { short: step.label.clone(), long: what.to_string(), urgent: false },
    }
}

/// A deadline's day: `near[0]` today, `near[1]` tomorrow, "Thu" within the week, else "Nov 30".
fn day_name(at: DateTime<Local>, now: DateTime<Local>, near: [&str; 2]) -> String {
    match (at.date_naive() - now.date_naive()).num_days() {
        0 => near[0].into(),
        1 => near[1].into(),
        2..=6 => at.format("%a").to_string(),
        _ => at.format("%b %d").to_string(),
    }
}

/// A scheduled step's time: "15:00", "Tom 10:00", "Fri 14:30", "Next Mon", "Nov 30".
fn when(at: DateTime<Local>, now: DateTime<Local>) -> String {
    match (at.date_naive() - now.date_naive()).num_days() {
        0 => at.format("%H:%M").to_string(),
        1 => at.format("Tom %H:%M").to_string(),
        2..=6 => at.format("%a %H:%M").to_string(),
        7..=13 => at.format("Next %a").to_string(),
        _ => at.format("%b %d").to_string(),
    }
}

/// Pay, formatted for the table ("$195k") and the inspector ("$195,000 / yr").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comp {
    pub short: String,
    pub long: String,
    pub detail: Option<String>,
}

fn comp(c: &career_protocol::Compensation) -> Comp {
    let unit = match c.currency.as_str() {
        "USD" => "$".to_string(),
        "EUR" => "€".to_string(),
        "GBP" => "£".to_string(),
        code => format!("{code} "),
    };
    let digits = c.annual.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let short = if c.annual >= 1000 {
        format!("{unit}{}k", c.annual / 1000)
    } else {
        format!("{unit}{}", c.annual)
    };
    Comp { short, long: format!("{unit}{grouped} / yr"), detail: c.detail.clone() }
}

/// One line of the inspector's progress timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestone {
    pub label: String,
    pub stage: Stage,
    /// `None` for steps the history doesn't date.
    pub at: Option<DateTime<Local>>,
    pub reached: bool,
    pub current: bool,
}

/// The recorded history when there is one; otherwise the pipeline with the reached stages
/// lit and the current one dated by the last update. A stage outside the pipeline gets its
/// own row: before it while preparing, after it once archived.
fn timeline(
    events: &[career_protocol::StageEvent],
    stage: Stage,
    updated: DateTime<Local>,
) -> Vec<Milestone> {
    if !events.is_empty() {
        let last = events.len() - 1;
        return events
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let stage = Stage::of(e.status);
                Milestone {
                    label: e.label.clone().unwrap_or_else(|| stage.label().to_string()),
                    stage,
                    at: Some(e.at.with_timezone(&Local)),
                    reached: true,
                    current: i == last,
                }
            })
            .collect();
    }
    let reached_upto = if stage.archived() && stage != Stage::Closed {
        // Rejected or withdrawn: it was sent; how far it got is unknown.
        1
    } else {
        stage.progress()
    };
    let current = |s: Stage| Milestone {
        label: s.label().to_string(),
        stage: s,
        at: Some(updated),
        reached: true,
        current: true,
    };
    let mut out = Vec::with_capacity(PIPELINE.len() + 1);
    if stage.progress() == 0 && !stage.archived() {
        out.push(current(stage));
    }
    out.extend(PIPELINE.iter().enumerate().map(|(i, s)| {
        if *s == stage {
            current(*s)
        } else {
            Milestone {
                label: s.label().to_string(),
                stage: *s,
                at: None,
                reached: i < reached_upto,
                current: false,
            }
        }
    }));
    if stage.archived() {
        out.push(current(stage));
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: Uuid,
    pub company: String,
    pub role: String,
    pub location: Option<String>,
    pub stage: Stage,
    /// Pill text: the server's finer label ("Final Round") or the stage's.
    pub stage_label: String,
    /// Wire status, for the Move Stage menu's check mark.
    pub status: ApplicationStatus,
    /// Match score 0–100; `None` before evaluation.
    pub score: Option<u8>,
    pub updated: DateTime<Local>,
    pub next: NextStep,
    pub comp: Option<Comp>,
    pub notes: Option<String>,
    pub url: Option<String>,
    pub timeline: Vec<Milestone>,
}

impl Row {
    /// Case-insensitive substring match on company or role; an empty query matches all.
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || self.company.to_lowercase().contains(&q)
            || self.role.to_lowercase().contains(&q)
    }

    pub fn initial(&self) -> String {
        self.company
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kpis {
    pub sent: u32,
    pub active: u32,
    pub interviews: u32,
    pub offers: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goal {
    pub done: u32,
    pub goal: u32,
}

impl Goal {
    pub fn fraction(self) -> f32 {
        (self.done as f32 / self.goal.max(1) as f32).min(1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Momentum {
    /// Submissions per day, oldest first, `MOMENTUM_DAYS` long; the last cell is today.
    pub days: Vec<u32>,
    /// Consecutive days with a submission ending today (or yesterday, while today is empty).
    pub streak: u32,
    pub daily: Goal,
    pub weekly: Goal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackerModel {
    pub rows: Vec<Row>,
    pub kpis: Kpis,
    pub momentum: Momentum,
    /// "Q4 2026 · 39% reply rate · 2 active offers".
    pub subtitle: String,
}

impl TrackerModel {
    pub fn build(snap: &IslandSnapshot, goals: Goals, now: DateTime<Local>) -> TrackerModel {
        let today = now.date_naive();
        let rows: Vec<Row> = snap
            .applications
            .iter()
            .map(|a| {
                let stage = Stage::of(a.status);
                let updated = a.updated_at.with_timezone(&Local);
                let days_idle = (today - updated.date_naive()).num_days();
                Row {
                    id: a.id,
                    company: a.company.clone(),
                    role: a.role.clone(),
                    location: a.location.clone(),
                    stage,
                    stage_label: a
                        .stage_label
                        .clone()
                        .unwrap_or_else(|| stage.label().to_string()),
                    status: a.status,
                    score: a.score,
                    updated,
                    next: match &a.next_step {
                        Some(step) => wire_next(step, now),
                        None => derived_next(stage, days_idle),
                    },
                    comp: a.compensation.as_ref().map(comp),
                    notes: a.notes.clone(),
                    url: a.url.clone(),
                    timeline: timeline(&a.timeline, stage, updated),
                }
            })
            .collect();

        let p = &snap.pipeline;
        let kpis = Kpis {
            sent: p.sent,
            active: active(p),
            interviews: p.interview,
            offers: p.offer,
        };
        let quarter = (now.month() - 1) / 3 + 1;
        let rest = if p.sent == 0 {
            "nothing sent yet".to_string()
        } else {
            let plural = if p.offer == 1 { "" } else { "s" };
            format!("{}% reply rate · {} active offer{plural}", reply_pct(p), p.offer)
        };
        let momentum = Momentum {
            days: padded_momentum(&p.momentum),
            streak: streak(&p.momentum),
            daily: Goal {
                done: p.momentum.last().copied().unwrap_or(0),
                goal: goals.daily,
            },
            weekly: Goal {
                done: week_sent(&p.momentum, now.weekday().num_days_from_monday()),
                goal: goals.weekly,
            },
        };

        TrackerModel {
            rows,
            kpis,
            momentum,
            subtitle: format!("Q{quarter} {} · {rest}", now.year()),
        }
    }

    pub fn count(&self, nav: Nav) -> usize {
        self.rows.iter().filter(|r| nav.contains(r.stage)).count()
    }

    pub fn visible<'a>(
        &'a self,
        nav: Nav,
        filter: Filter,
        query: &'a str,
    ) -> impl Iterator<Item = &'a Row> + 'a {
        self.rows
            .iter()
            .filter(move |r| nav.contains(r.stage) && filter.contains(r.stage) && r.matches(query))
    }

    pub fn row(&self, id: Uuid) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_protocol::{AgentState, AgentSummary, ApplicationSummary, BoardColumn, Pipeline};
    use chrono::{Duration, TimeZone, Utc};

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 23, 15, 0, 0).unwrap()
    }

    fn app(n: u128, company: &str, status: ApplicationStatus, days_ago: i64) -> ApplicationSummary {
        ApplicationSummary {
            id: Uuid::from_u128(n),
            company: company.into(),
            role: "Design Engineer".into(),
            location: Some("Remote".into()),
            status,
            column: BoardColumn::of(status),
            score: Some(80),
            updated_at: (now() - Duration::days(days_ago)).with_timezone(&Utc),
            stage_label: None,
            url: None,
            compensation: None,
            next_step: None,
            notes: None,
            timeline: vec![],
        }
    }

    fn at(days: i64, h: u32, m: u32) -> chrono::DateTime<Utc> {
        let day = (now() + Duration::days(days)).date_naive();
        Local
            .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn server_next_step_formats_deadlines_and_events() {
        // `now()` is Monday 23 Nov 2026, 15:00.
        let step = |label: &str, detail: Option<&str>, at, due| career_protocol::NextStep {
            label: label.into(),
            detail: detail.map(Into::into),
            at,
            due,
        };
        let n = wire_next(&step("Respond", Some("Respond to recruiter"), Some(at(3, 17, 0)), true), now());
        assert_eq!((n.short.as_str(), n.long.as_str(), n.urgent), ("Respond Thu", "Respond to recruiter by Thu 5:00 PM", true));
        let n = wire_next(&step("Respond", None, Some(at(1, 9, 0)), true), now());
        assert_eq!((n.short.as_str(), n.long.as_str()), ("Respond Tom", "Respond by tomorrow 9:00 AM"));
        let cell = |d, h, m| wire_next(&step("Final round", None, Some(at(d, h, m)), false), now()).short;
        assert_eq!(cell(0, 16, 30), "16:30");
        assert_eq!(cell(1, 10, 0), "Tom 10:00");
        assert_eq!(cell(4, 14, 30), "Fri 14:30");
        assert_eq!(cell(7, 9, 0), "Next Mon");
        assert_eq!(cell(20, 9, 0), "Dec 13");
        let n = wire_next(&step("Reviewing", None, None, false), now());
        assert_eq!((n.short.as_str(), n.urgent), ("Reviewing", false));
    }

    #[test]
    fn compensation_formats_short_and_long() {
        let c = |annual, currency: &str| {
            comp(&career_protocol::Compensation { annual, currency: currency.into(), detail: None })
        };
        let usd = c(195_000, "USD");
        assert_eq!((usd.short.as_str(), usd.long.as_str()), ("$195k", "$195,000 / yr"));
        let idr = c(1_250_000_000, "IDR");
        assert_eq!(idr.long, "IDR 1,250,000,000 / yr");
        assert_eq!(c(900, "EUR").short, "€900");
    }

    #[test]
    fn timeline_prefers_recorded_history() {
        use ApplicationStatus as S;
        let mut a = app(1, "Linear", S::Offer, 0);
        a.stage_label = Some("Offer Ready".into());
        a.timeline = vec![
            career_protocol::StageEvent { status: S::Submitted, label: None, at: at(-21, 9, 0) },
            career_protocol::StageEvent { status: S::Offer, label: Some("Offer Received".into()), at: at(0, 9, 0) },
        ];
        let m = TrackerModel::build(&snap(vec![a], Pipeline::default()), GOALS, now());
        let r = &m.rows[0];
        assert_eq!(r.stage_label, "Offer Ready");
        let labels: Vec<_> = r.timeline.iter().map(|t| (t.label.as_str(), t.current)).collect();
        assert_eq!(labels, [("Applied", false), ("Offer Received", true)]);
        assert!(r.timeline.iter().all(|t| t.at.is_some()));
    }

    #[test]
    fn timeline_without_history_walks_the_pipeline() {
        use ApplicationStatus as S;
        let m = TrackerModel::build(&snap(vec![app(1, "A", S::Assessment, 2)], Pipeline::default()), GOALS, now());
        let t: Vec<_> = m.rows[0].timeline.iter().map(|t| (t.stage, t.reached, t.current)).collect();
        assert_eq!(
            t,
            [
                (Stage::Applied, true, false),
                (Stage::Screening, true, true),
                (Stage::Interview, false, false),
                (Stage::Offer, false, false),
            ]
        );
    }

    const GOALS: Goals = Goals { daily: 3, weekly: 15 };

    fn snap(applications: Vec<ApplicationSummary>, pipeline: Pipeline) -> IslandSnapshot {
        IslandSnapshot {
            seq: 1,
            generated_at: Utc::now(),
            demo: false,
            agent: AgentSummary {
                state: AgentState::Idle,
                paused: false,
                autonomy: "copilot".into(),
                current: None,
            },
            today: Default::default(),
            latest: None,
            activity: vec![],
            approvals: vec![],
            applications,
            pipeline,
        }
    }

    fn sample() -> TrackerModel {
        use ApplicationStatus as S;
        TrackerModel::build(
            &snap(
                vec![
                    app(1, "Linear", S::Offer, 0),
                    app(2, "Stripe", S::Interview, 1),
                    app(3, "Vercel", S::Assessment, 2),
                    app(4, "Figma", S::Submitted, 0),
                    app(5, "Raycast", S::Submitted, 9),
                    app(6, "Notion", S::AwaitingApproval, 0),
                    app(7, "Datadog", S::Rejected, 3),
                    app(8, "Arc", S::Skipped, 4),
                ],
                Pipeline::default(),
            ),
            GOALS,
            now(),
        )
    }

    #[test]
    fn kpis_and_subtitle_come_from_the_whole_pipeline() {
        let pipeline = Pipeline {
            applied: 12,
            assessment: 7,
            interview: 5,
            offer: 2,
            sent: 28,
            responded: 11,
            momentum: vec![],
        };
        let m = TrackerModel::build(&snap(vec![], pipeline), GOALS, now());
        assert_eq!(m.kpis, Kpis { sent: 28, active: 26, interviews: 5, offers: 2 });
        assert_eq!(m.subtitle, "Q4 2026 · 39% reply rate · 2 active offers");
        let none = TrackerModel::build(&snap(vec![], Pipeline::default()), GOALS, now());
        assert_eq!(none.subtitle, "Q4 2026 · nothing sent yet");
    }

    #[test]
    fn sidebar_sections_partition_by_stage() {
        let m = sample();
        assert_eq!(m.count(Nav::All), 6);
        // Offer, interview, screening, awaiting approval.
        assert_eq!(m.count(Nav::Upcoming), 4);
        assert_eq!(m.count(Nav::Interviews), 2);
        assert_eq!(m.count(Nav::Offers), 1);
        // Rejected and skipped.
        assert_eq!(m.count(Nav::Archived), 2);
    }

    #[test]
    fn filter_and_search_narrow_the_section() {
        let m = sample();
        let names = |nav, filter, q| -> Vec<String> {
            m.visible(nav, filter, q).map(|r| r.company.clone()).collect()
        };
        assert_eq!(names(Nav::All, Filter::Applied, ""), ["Figma", "Raycast"]);
        assert_eq!(names(Nav::All, Filter::Interview, ""), ["Stripe", "Vercel"]);
        assert_eq!(names(Nav::All, Filter::All, "  rAY "), ["Raycast"]);
        assert!(names(Nav::Offers, Filter::Applied, "").is_empty());
    }

    #[test]
    fn next_step_follows_stage_and_idle_time() {
        let m = sample();
        let next = |n: u128| m.row(Uuid::from_u128(n)).unwrap().next.clone();
        assert_eq!(next(4).short, "Just logged");
        let stale = next(5);
        assert_eq!(stale.short, "Follow up");
        assert!(stale.urgent);
        assert!(stale.long.contains("9 days"));
        assert!(next(1).urgent);
        assert_eq!(next(6).short, "Approve");
    }

    #[test]
    fn progress_walks_the_pipeline() {
        assert_eq!(Stage::Applied.progress(), 1);
        assert_eq!(Stage::Offer.progress(), 4);
        assert_eq!(Stage::NeedsYou.progress(), 0);
        assert_eq!(Stage::Rejected.progress(), 0);
    }

    #[test]
    fn momentum_follows_the_send_history_and_goals() {
        // `now()` is a Monday, so the week so far is just today.
        let pipeline = Pipeline { momentum: vec![4, 0, 1, 2, 2], ..Default::default() };
        let m = TrackerModel::build(&snap(vec![], pipeline), GOALS, now());
        assert_eq!(m.momentum.days.len(), career_protocol::MOMENTUM_DAYS);
        assert_eq!(m.momentum.days[23..], [4, 0, 1, 2, 2]);
        assert_eq!(m.momentum.streak, 3);
        assert_eq!(m.momentum.daily, Goal { done: 2, goal: 3 });
        assert_eq!(m.momentum.weekly, Goal { done: 2, goal: 15 });
    }
}
