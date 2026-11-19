//! The application status machine. Deterministic: every legal move is an explicit edge in
//! `transition`, driven by a `Trigger`; anything else is an error. Serializes snake_case.

use serde::{Deserialize, Serialize};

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

impl ApplicationStatus {
    /// States before the application is handed to the user or the form. `Submitting` is kept
    /// out on purpose: mid-session it obeys only its dedicated triggers (evidence, abandon,
    /// lease), so a stray skip/close can't lose a submission in flight.
    pub fn is_pre_submit(self) -> bool {
        use ApplicationStatus::*;
        matches!(
            self,
            Discovered
                | Evaluated
                | Shortlisted
                | Preparing
                | AwaitingApproval
                | Prepared
                | ReadyToSubmit
                | Failed
                | NeedsReview
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// `eligible` plus `score_at_least_min` chooses shortlisted/evaluated/skipped.
    Evaluated {
        eligible: bool,
        score_at_least_min: bool,
    },
    UserShortlist,
    PrepareStarted,
    /// `pending_approvals > 0` parks the application until the user answers.
    Prepared { pending_approvals: usize },
    ApprovalsResolved,
    /// `assisted` is the assisted-window adapter; `false` is the manual handoff.
    PackageApproved { assisted: bool },
    ApplySessionOpened,
    Evidence { confirmed: bool },
    UserReportedSubmitted,
    LeaseExpired,
    /// The apply window closed without a submit click.
    SessionAbandoned,
    /// `target` is Assessment, Interview, Offer or Rejected.
    EmailOutcome { target: ApplicationStatus },
    ConfirmationEmail,
    UserSkip,
    UserWithdraw,
    JobClosed,
    PrepareFailed,
    NeedsReview { reason: &'static str },
    Reopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionError {
    /// No edge for this trigger from this state.
    Illegal,
    /// The trigger's own condition is impossible (e.g. an out-of-range email outcome).
    BadTarget,
}

/// The edges every caller relies on; read it as the spec, not as an optimisation target.
pub fn transition(
    from: ApplicationStatus,
    trigger: Trigger,
) -> Result<ApplicationStatus, TransitionError> {
    use ApplicationStatus::*;
    use TransitionError::*;
    use Trigger as T;
    let to = match (from, trigger) {
        (Discovered, T::Evaluated { eligible: true, score_at_least_min: true }) => Shortlisted,
        (Discovered, T::Evaluated { eligible: true, score_at_least_min: false }) => Evaluated,
        (Discovered, T::Evaluated { eligible: false, .. }) => Skipped,
        (Evaluated, T::UserShortlist) => Shortlisted,
        (Shortlisted, T::PrepareStarted) => Preparing,
        (Preparing, T::Prepared { pending_approvals }) => {
            if pending_approvals > 0 {
                AwaitingApproval
            } else {
                Prepared
            }
        }
        (AwaitingApproval, T::ApprovalsResolved) => Prepared,
        (Prepared, T::PackageApproved { assisted: true }) => ReadyToSubmit,
        (Prepared, T::PackageApproved { assisted: false }) => ManualHandoff,
        (ReadyToSubmit, T::ApplySessionOpened) => Submitting,
        (Submitting | Unconfirmed | ManualHandoff, T::Evidence { confirmed: true }) => Submitted,
        (Submitting | Unconfirmed, T::Evidence { confirmed: false })
        | (Submitting, T::UserReportedSubmitted | T::LeaseExpired)
        | (ManualHandoff, T::UserReportedSubmitted) => Unconfirmed,
        (Submitting, T::SessionAbandoned) => ReadyToSubmit,
        (Unconfirmed, T::ConfirmationEmail) => Submitted,
        (s, T::EmailOutcome { target: Rejected }) if is_post_submit(s) => Rejected,
        (s, T::EmailOutcome { target }) => {
            if !matches!(target, Assessment | Interview | Offer)
                || !matches!(s, Submitted | Unconfirmed | Assessment | Interview)
            {
                return Err(BadTarget);
            }
            if rank(target) < rank(s) {
                return Err(Illegal);
            }
            target
        }
        (s, T::UserSkip | T::JobClosed) if s.is_pre_submit() => {
            if matches!(trigger, T::UserSkip) {
                Skipped
            } else {
                Closed
            }
        }
        (s, T::UserWithdraw) if is_post_submit(s) => Withdrawn,
        (Preparing, T::PrepareFailed) => Failed,
        (s, T::NeedsReview { .. }) if s.is_pre_submit() => NeedsReview,
        (Skipped | Failed | NeedsReview | Closed, T::Reopen) => Shortlisted,
        _ => return Err(Illegal),
    };
    Ok(to)
}

/// Everything at or after manual_handoff on the lifecycle, minus the pre-submit terminals.
fn is_post_submit(s: ApplicationStatus) -> bool {
    use ApplicationStatus::*;
    matches!(
        s,
        Submitted
            | Unconfirmed
            | ManualHandoff
            | Assessment
            | Interview
            | Offer
            | Rejected
            | Withdrawn
    )
}

/// Progress order used only for the "forward only" email-outcome rule.
fn rank(s: ApplicationStatus) -> u8 {
    use ApplicationStatus::*;
    match s {
        Submitted | Unconfirmed => 0,
        Assessment => 1,
        Interview => 2,
        Offer => 3,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ApplicationStatus::*;
    use Trigger as T;

    fn ok(from: ApplicationStatus, t: Trigger, want: ApplicationStatus) {
        assert_eq!(transition(from, t), Ok(want), "{from:?} + {t:?}");
    }

    #[test]
    fn every_allowed_edge() {
        ok(Discovered, T::Evaluated { eligible: true, score_at_least_min: true }, Shortlisted);
        ok(Discovered, T::Evaluated { eligible: true, score_at_least_min: false }, Evaluated);
        ok(Discovered, T::Evaluated { eligible: false, score_at_least_min: true }, Skipped);
        ok(Discovered, T::Evaluated { eligible: false, score_at_least_min: false }, Skipped);
        ok(Evaluated, T::UserShortlist, Shortlisted);
        ok(Shortlisted, T::PrepareStarted, Preparing);
        ok(Preparing, T::Prepared { pending_approvals: 2 }, AwaitingApproval);
        ok(Preparing, T::Prepared { pending_approvals: 0 }, Prepared);
        ok(AwaitingApproval, T::ApprovalsResolved, Prepared);
        ok(Prepared, T::PackageApproved { assisted: true }, ReadyToSubmit);
        ok(Prepared, T::PackageApproved { assisted: false }, ManualHandoff);
        ok(ReadyToSubmit, T::ApplySessionOpened, Submitting);
        for s in [Submitting, Unconfirmed, ManualHandoff] {
            ok(s, T::Evidence { confirmed: true }, Submitted);
        }
        for s in [Submitting, Unconfirmed] {
            ok(s, T::Evidence { confirmed: false }, Unconfirmed);
        }
        ok(Submitting, T::UserReportedSubmitted, Unconfirmed);
        ok(Submitting, T::LeaseExpired, Unconfirmed);
        ok(ManualHandoff, T::UserReportedSubmitted, Unconfirmed);
        ok(Submitting, T::SessionAbandoned, ReadyToSubmit);
        ok(Unconfirmed, T::ConfirmationEmail, Submitted);
        ok(Submitted, T::EmailOutcome { target: Assessment }, Assessment);
        ok(Assessment, T::EmailOutcome { target: Interview }, Interview);
        ok(Interview, T::EmailOutcome { target: Offer }, Offer);
        ok(Unconfirmed, T::EmailOutcome { target: Interview }, Interview);
        ok(Interview, T::EmailOutcome { target: Rejected }, Rejected);
        ok(Offer, T::EmailOutcome { target: Rejected }, Rejected);
        for s in [
            Discovered,
            Evaluated,
            Shortlisted,
            Preparing,
            AwaitingApproval,
            Prepared,
            ReadyToSubmit,
            Failed,
            NeedsReview,
        ] {
            ok(s, T::UserSkip, Skipped);
            ok(s, T::JobClosed, Closed);
            ok(s, T::NeedsReview { reason: "x" }, NeedsReview);
        }
        for s in [Submitted, Unconfirmed, ManualHandoff, Assessment, Interview, Offer, Rejected] {
            ok(s, T::UserWithdraw, Withdrawn);
        }
        ok(Preparing, T::PrepareFailed, Failed);
        for s in [Skipped, Failed, NeedsReview, Closed] {
            ok(s, T::Reopen, Shortlisted);
        }
    }

    #[test]
    fn rejected_edges() {
        use TransitionError::*;
        // Nothing starts over or skips the queue.
        assert_eq!(transition(Submitted, T::Evaluated { eligible: true, score_at_least_min: true }), Err(Illegal));
        assert_eq!(transition(Shortlisted, T::ApplySessionOpened), Err(Illegal));
        assert_eq!(transition(ReadyToSubmit, T::PackageApproved { assisted: true }), Err(Illegal));
        assert_eq!(transition(Evaluated, T::ApprovalsResolved), Err(Illegal));
        assert_eq!(transition(Submitting, T::UserSkip), Err(Illegal)); // skip is pre-submit only
        assert_eq!(transition(Submitted, T::UserSkip), Err(Illegal));
        assert_eq!(transition(Withdrawn, T::Reopen), Err(Illegal));
        assert_eq!(transition(Submitted, T::Reopen), Err(Illegal));
        assert_eq!(transition(Discovered, T::UserWithdraw), Err(Illegal));
        assert_eq!(transition(ManualHandoff, T::JobClosed), Err(Illegal));
        assert_eq!(transition(ManualHandoff, T::ConfirmationEmail), Err(Illegal));
        // Email outcomes go forward only, and only from post-submit states.
        assert_eq!(transition(Interview, T::EmailOutcome { target: Assessment }), Err(Illegal));
        assert_eq!(transition(Shortlisted, T::EmailOutcome { target: Interview }), Err(BadTarget));
        assert_eq!(transition(Submitted, T::EmailOutcome { target: Skipped }), Err(BadTarget));
        assert_eq!(transition(Discovered, T::EmailOutcome { target: Rejected }), Err(BadTarget));
        // A submit click alone never confirms anything.
        assert_eq!(transition(Submitting, T::Evidence { confirmed: true }), Ok(Submitted));
        assert_eq!(transition(ReadyToSubmit, T::Evidence { confirmed: true }), Err(Illegal));
    }

    #[test]
    fn wire_names_are_snake_case() {
        assert_eq!(serde_json::to_string(&ReadyToSubmit).unwrap(), "\"ready_to_submit\"");
        assert_eq!(
            serde_json::from_str::<ApplicationStatus>("\"awaiting_approval\"").unwrap(),
            AwaitingApproval
        );
    }
}
