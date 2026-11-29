//! Wire types shared by career-server and the career-island client: REST bodies, SSE events
//! and the `IslandSnapshot` the menu bar renders. Serde field names are snake_case; adding a
//! variant is additive, renaming one is a breaking change.
pub mod facts;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type Timestamp = chrono::DateTime<chrono::Utc>;

/// Everything the island needs to paint itself; one fetch, then SSE keeps it fresh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IslandSnapshot {
    /// Position in the user_events stream; sent back as `Last-Event-ID` / `after=`.
    pub seq: i64,
    pub generated_at: Timestamp,
    pub demo: bool,
    pub agent: AgentSummary,
    pub today: TodayCounts,
    pub latest: Option<ActivityItem>,
    /// Most recent first, at most 20.
    pub activity: Vec<ActivityItem>,
    /// Pending approvals, at most 20.
    pub approvals: Vec<ApprovalSummary>,
    /// Most recently touched applications, at most 50.
    pub applications: Vec<ApplicationSummary>,
    /// All-time funnel and 28-day send history; absent in snapshots cached before it existed.
    #[serde(default)]
    pub pipeline: Pipeline,
}

/// Days of send history in `Pipeline::momentum`.
pub const MOMENTUM_DAYS: usize = 28;

/// Funnel counts over every application, not just the 50 in `applications`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pipeline {
    /// Live applications per post-submission board column.
    pub applied: u32,
    pub assessment: u32,
    pub interview: u32,
    pub offer: u32,
    /// Applications ever submitted.
    pub sent: u32,
    /// Sent applications that heard back: assessment, interview, offer or rejected.
    pub responded: u32,
    /// Submissions per day in the user's timezone, oldest first; the last entry is today.
    /// `MOMENTUM_DAYS` long when the server fills it, empty otherwise.
    pub momentum: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentSummary {
    pub state: AgentState,
    pub paused: bool,
    /// "observer" | "copilot" | "autopilot".
    pub autonomy: String,
    /// What it is doing right now, if anything ("Discovering vercel", "Preparing …").
    pub current: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayCounts {
    pub discovered: u32,
    pub matched: u32,
    pub prepared: u32,
    /// Confirmed submissions only; unconfirmed are counted separately.
    pub submitted_confirmed: u32,
    pub unconfirmed: u32,
    pub replies: u32,
    pub interviews: u32,
    pub approvals_pending: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivityItem {
    /// user_events id; also the cursor for `GET /events?after=`.
    pub id: i64,
    pub at: Timestamp,
    pub kind: String,
    pub message: String,
    pub application_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApprovalSummary {
    pub id: Uuid,
    pub application_id: Option<Uuid>,
    pub company: String,
    pub role: String,
    pub question: String,
    /// `None` when nothing could be proposed (the user types it from scratch).
    pub proposed_answer: Option<String>,
    pub answer_source: AnswerSource,
    pub risk: Risk,
    pub explanation: String,
    pub deadline: Option<Timestamp>,
    /// The one action an approval unlocks, e.g. `fill:{app}:{field}` or `submit:{app}:v{n}`.
    pub allowed_next_action: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApplicationSummary {
    pub id: Uuid,
    pub company: String,
    pub role: String,
    pub location: Option<String>,
    pub status: ApplicationStatus,
    /// `None` for skipped/closed (they only appear under "Show skipped/closed").
    pub column: Option<BoardColumn>,
    /// Match score 0–100; `None` before evaluation.
    pub score: Option<u8>,
    pub updated_at: Timestamp,
    /// Finer stage name than `status` ("Final Round", "Offer Ready"); `None` shows the status.
    #[serde(default)]
    pub stage_label: Option<String>,
    /// The posting.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub compensation: Option<Compensation>,
    #[serde(default)]
    pub next_step: Option<NextStep>,
    /// The user's own notes; `None` when empty.
    #[serde(default)]
    pub notes: Option<String>,
    /// Status changes, oldest first; empty when no history was recorded.
    #[serde(default)]
    pub timeline: Vec<StageEvent>,
}

/// Pay for a role, from the posting or the offer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compensation {
    /// Annual base in whole currency units.
    pub annual: u32,
    /// ISO 4217 code, e.g. "USD".
    pub currency: String,
    /// Everything beyond base: "0.15% equity · Full benefits".
    pub detail: Option<String>,
}

/// The next thing that happens on an application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextStep {
    /// Short form for the table: "Respond", "Reviewing".
    pub label: String,
    /// Sentence for the inspector: "Respond to recruiter". `None` reuses `label`.
    pub detail: Option<String>,
    pub at: Option<Timestamp>,
    /// `at` is a deadline for the user ("Respond Thu") rather than a scheduled event.
    #[serde(default)]
    pub due: bool,
}

/// One status change in an application's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageEvent {
    pub status: ApplicationStatus,
    /// Finer name at that point ("Tech Screen"); `None` shows the status.
    pub label: Option<String>,
    pub at: Timestamp,
}

/// `PATCH /v1/applications/{id}` body: a user-driven stage move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetStatusRequest {
    pub status: ApplicationStatus,
    /// Why the job was skipped (only with `Skipped`); feeds feedback memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `POST /v1/applications` body: an application the user sent on their own, logged from the
/// hover card's Quick Log. Answered with `LoggedApplication`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogApplicationRequest {
    pub company: String,
    pub role: String,
    /// One of `LOGGABLE_STAGES`.
    pub status: ApplicationStatus,
    /// The day it was sent, in the user's timezone; it counts toward that day's momentum.
    pub applied_on: chrono::NaiveDate,
    /// Work mode or place ("Remote", "Berlin · Hybrid").
    pub location: Option<String>,
    pub compensation: Option<Compensation>,
    /// The posting.
    pub url: Option<String>,
    /// Appended to the application's notes.
    pub note: Option<String>,
}

/// Stages Quick Log offers: an application the user sent is at least submitted.
pub const LOGGABLE_STAGES: [ApplicationStatus; 4] = [
    ApplicationStatus::Submitted,
    ApplicationStatus::Assessment,
    ApplicationStatus::Interview,
    ApplicationStatus::Offer,
];

/// `POST /v1/applications` answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedApplication {
    pub id: Uuid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Idle,
    Searching,
    Evaluating,
    Preparing,
    AwaitingApproval,
    Submitting,
    Monitoring,
    Paused,
    Error,
}

/// Mirrors `career_core::pipeline::ApplicationStatus` on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStatus {
    Discovered,
    Evaluated,
    Shortlisted,
    Preparing,
    AwaitingApproval,
    Prepared,
    ReadyToSubmit,
    Submitting,
    Submitted,
    Unconfirmed,
    ManualHandoff,
    Assessment,
    Interview,
    Offer,
    Rejected,
    Skipped,
    Failed,
    NeedsReview,
    Withdrawn,
    Closed,
}

/// Kanban columns; `Skipped`/`Closed` exist so `BoardColumn` is total, but they are only shown
/// behind the "Show skipped/closed" filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardColumn {
    Discovered,
    Shortlisted,
    Preparing,
    AwaitingApproval,
    Attention,
    Applied,
    Assessment,
    Interview,
    Offer,
    Rejected,
    Withdrawn,
    Skipped,
    Closed,
}

impl BoardColumn {
    /// The column a status belongs to. `None` hides the card (skipped and closed live behind
    /// the filter only).
    pub fn of(status: ApplicationStatus) -> Option<BoardColumn> {
        use ApplicationStatus as S;
        use BoardColumn::*;
        Some(match status {
            S::Discovered | S::Evaluated => Discovered,
            S::Shortlisted => Shortlisted,
            S::Preparing | S::Prepared => Preparing,
            S::AwaitingApproval | S::ReadyToSubmit | S::Submitting | S::ManualHandoff => {
                AwaitingApproval
            }
            S::Failed | S::NeedsReview => Attention,
            S::Submitted | S::Unconfirmed => Applied,
            S::Assessment => Assessment,
            S::Interview => Interview,
            S::Offer => Offer,
            S::Rejected => Rejected,
            S::Withdrawn => Withdrawn,
            S::Skipped | S::Closed => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerSource {
    VerifiedFact,
    UserPreference,
    SavedAnswer,
    AiSuggestion,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Sensitive,
    Legal,
}

/// `GET /events?after=` items and the SSE payload: `{seq, kind, entity_id}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub seq: i64,
    pub kind: String,
    pub entity_id: Option<String>,
}

/// `{error:{code, message}}` on every non-2xx response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Stable machine string: unauthorized, not_found, conflict, invalid, paused,
    /// rate_limited, offline_provider, reconnect_required.
    pub code: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skip_reason_is_sent_only_when_given() {
        let plain = SetStatusRequest { status: ApplicationStatus::Skipped, reason: None };
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"status":"skipped"}"#);
        let why = SetStatusRequest { status: ApplicationStatus::Skipped, reason: Some("too much on-call".into()) };
        assert_eq!(serde_json::to_string(&why).unwrap(), r#"{"status":"skipped","reason":"too much on-call"}"#);
    }

    #[test]
    fn statuses_and_states_are_snake_case() {
        assert_eq!(
            serde_json::to_string(&ApplicationStatus::AwaitingApproval).unwrap(),
            "\"awaiting_approval\""
        );
        assert_eq!(serde_json::to_string(&AgentState::Error).unwrap(), "\"error\"");
        assert_eq!(
            serde_json::to_string(&AnswerSource::VerifiedFact).unwrap(),
            "\"verified_fact\""
        );
    }

    #[test]
    fn columns_match_the_board() {
        use ApplicationStatus as S;
        use BoardColumn as C;
        assert_eq!(C::of(S::Discovered), Some(C::Discovered));
        assert_eq!(C::of(S::Evaluated), Some(C::Discovered));
        assert_eq!(C::of(S::Shortlisted), Some(C::Shortlisted));
        assert_eq!(C::of(S::Preparing), Some(C::Preparing));
        assert_eq!(C::of(S::Prepared), Some(C::Preparing));
        assert_eq!(C::of(S::AwaitingApproval), Some(C::AwaitingApproval));
        assert_eq!(C::of(S::ReadyToSubmit), Some(C::AwaitingApproval));
        assert_eq!(C::of(S::Submitting), Some(C::AwaitingApproval));
        assert_eq!(C::of(S::ManualHandoff), Some(C::AwaitingApproval));
        assert_eq!(C::of(S::Failed), Some(C::Attention));
        assert_eq!(C::of(S::NeedsReview), Some(C::Attention));
        assert_eq!(C::of(S::Submitted), Some(C::Applied));
        assert_eq!(C::of(S::Unconfirmed), Some(C::Applied));
        assert_eq!(C::of(S::Assessment), Some(C::Assessment));
        assert_eq!(C::of(S::Interview), Some(C::Interview));
        assert_eq!(C::of(S::Offer), Some(C::Offer));
        assert_eq!(C::of(S::Rejected), Some(C::Rejected));
        assert_eq!(C::of(S::Withdrawn), Some(C::Withdrawn));
        assert_eq!(C::of(S::Skipped), None);
        assert_eq!(C::of(S::Closed), None);
    }
}
