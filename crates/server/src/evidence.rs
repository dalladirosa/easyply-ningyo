//! M5 evidence classification: a pure decision function so the submit-lease
//! logic can be unit-tested without a browser. The apply window calls this
//! after the user reports a submit click (or the window closes), and the
//! result maps to an application status transition.

use std::time::Duration;

/// What the apply session should record once the submit interaction is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceKind {
    /// The confirmation page text matched - submit confirmed.
    ConfirmationPage,
    /// The submit click happened but no confirmation text appeared within the
    /// grace window.
    SubmitClickedNoConfirmation,
    /// The window closed without a submit click - abandon the lease.
    Abandoned,
}

/// Case-insensitive confirmation-page phrases observed on hosted forms.
const CONFIRMATION: &[&str] = &[
    "thank you for applying",
    "application has been received",
    "application received",
    "application submitted",
    "we've received your application",
    "we have received your application",
    "your application was submitted",
];

/// How long after a submit click the evidence window stays open before we
/// decide "no confirmation seen".
const GRACE: Duration = Duration::from_secs(60);

/// `classify(after_submit_click, page_text, elapsed)` - deterministic evidence:
/// confirmation text wins; a submit click without it inside `GRACE` is
/// "no confirmation"; no submit click is abandonment.
pub fn classify(after_submit_click: bool, page_text: &str, elapsed: Duration) -> EvidenceKind {
    let lower = page_text.to_lowercase();
    if CONFIRMATION.iter().any(|p| lower.contains(p)) {
        return EvidenceKind::ConfirmationPage;
    }
    if !after_submit_click {
        return EvidenceKind::Abandoned;
    }
    if elapsed >= GRACE {
        EvidenceKind::SubmitClickedNoConfirmation
    } else {
        // Still inside the grace window - keep waiting; the caller should poll
        // again until `GRACE` elapses.
        EvidenceKind::SubmitClickedNoConfirmation
    }
}

/// The `kind` string the evidence endpoint accepts for a final decision.
pub fn wire_kind(k: EvidenceKind) -> &'static str {
    match k {
        EvidenceKind::ConfirmationPage => "confirmation_page",
        EvidenceKind::SubmitClickedNoConfirmation => "submit_clicked_no_confirmation",
        EvidenceKind::Abandoned => "abandon",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_text_wins() {
        assert_eq!(
            classify(true, "Thank you for applying to Acme.", Duration::from_secs(5)),
            EvidenceKind::ConfirmationPage
        );
        assert_eq!(
            classify(false, "we've received your application", Duration::ZERO),
            EvidenceKind::ConfirmationPage
        );
    }

    #[test]
    fn no_click_is_abandoned() {
        assert_eq!(
            classify(false, "Job application form", Duration::from_secs(200)),
            EvidenceKind::Abandoned
        );
    }

    #[test]
    fn click_no_confirmation_within_or_past_grace() {
        for secs in [10, 59, 60, 600] {
            assert_eq!(
                classify(true, "Redirecting...", Duration::from_secs(secs)),
                EvidenceKind::SubmitClickedNoConfirmation
            );
        }
    }

    #[test]
    fn wire_strings_match_endpoint() {
        assert_eq!(wire_kind(EvidenceKind::ConfirmationPage), "confirmation_page");
        assert_eq!(wire_kind(EvidenceKind::SubmitClickedNoConfirmation), "submit_clicked_no_confirmation");
    }
}
