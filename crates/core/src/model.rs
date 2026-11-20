use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Found,
    Matched,
    Tailoring,
    Ready,
    Submitted,
    Waiting,
    Interview,
    Rejected,
    /// The user's own "drop this job" choice.
    Skipped,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Found => "Found",
            Stage::Matched => "Matched",
            Stage::Tailoring => "Tailoring",
            Stage::Ready => "Ready",
            Stage::Submitted => "Submitted",
            Stage::Waiting => "Waiting",
            Stage::Interview => "Interview",
            Stage::Rejected => "Rejected",
            Stage::Skipped => "Skipped",
        }
    }

    pub fn next(self) -> Option<Stage> {
        match self {
            Stage::Found => Some(Stage::Matched),
            Stage::Matched => Some(Stage::Tailoring),
            Stage::Tailoring => Some(Stage::Ready),
            Stage::Ready => Some(Stage::Submitted),
            Stage::Submitted => Some(Stage::Waiting),
            Stage::Waiting | Stage::Interview | Stage::Rejected | Stage::Skipped => None,
        }
    }

    fn is_pre_submit(self) -> bool {
        matches!(
            self,
            Stage::Found | Stage::Matched | Stage::Tailoring | Stage::Ready
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub key: String,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    InStage(Stage),
    NeedsYou {
        resume_at: Stage,
        question: Question,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError {
    InvalidTransition,
    AlreadySubmitted,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelError::InvalidTransition => f.write_str("invalid status transition"),
            ModelError::AlreadySubmitted => f.write_str("application already submitted"),
        }
    }
}

impl std::error::Error for ModelError {}

impl Status {
    pub fn advance(&self) -> Result<Status, ModelError> {
        match self {
            Status::InStage(s) => s
                .next()
                .map(Status::InStage)
                .ok_or(ModelError::InvalidTransition),
            Status::NeedsYou { .. } => Err(ModelError::InvalidTransition),
        }
    }

    pub fn ask(&self, q: Question) -> Result<Status, ModelError> {
        match self {
            Status::InStage(s) if s.is_pre_submit() => Ok(Status::NeedsYou {
                resume_at: *s,
                question: q,
            }),
            Status::InStage(_) => Err(ModelError::AlreadySubmitted),
            Status::NeedsYou { .. } => Err(ModelError::InvalidTransition),
        }
    }

    pub fn answered(&self) -> Result<Status, ModelError> {
        match self {
            Status::NeedsYou { resume_at, .. } => Ok(Status::InStage(*resume_at)),
            Status::InStage(_) => Err(ModelError::InvalidTransition),
        }
    }

    pub fn with_outcome(&self, outcome: Stage) -> Result<Status, ModelError> {
        match (self, outcome) {
            (Status::InStage(Stage::Waiting), Stage::Interview | Stage::Rejected) => {
                Ok(Status::InStage(outcome))
            }
            _ => Err(ModelError::InvalidTransition),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Application {
    pub priority: u8,
    pub id: i64,
    pub company: String,
    pub role: String,
    pub status: Status,
    pub match_pct: u8,
    pub updated_at: i64,
    pub submitted_at: Option<i64>,
    pub acknowledged: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewApplication {
    pub company: String,
    pub role: String,
    pub match_pct: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q() -> Question {
        Question {
            key: "salary".into(),
            prompt: "Expected salary?".into(),
        }
    }

    #[test]
    fn stage_labels_are_exact() {
        let all = [
            (Stage::Found, "Found"),
            (Stage::Matched, "Matched"),
            (Stage::Tailoring, "Tailoring"),
            (Stage::Ready, "Ready"),
            (Stage::Submitted, "Submitted"),
            (Stage::Waiting, "Waiting"),
            (Stage::Interview, "Interview"),
            (Stage::Rejected, "Rejected"),
            (Stage::Skipped, "Skipped"),
        ];
        for (stage, label) in all {
            assert_eq!(stage.label(), label);
        }
    }

    #[test]
    fn advance_walks_found_to_waiting() {
        let mut s = Status::InStage(Stage::Found);
        for _ in 0..5 {
            s = s.advance().unwrap();
        }
        assert_eq!(s, Status::InStage(Stage::Waiting));
        assert_eq!(s.advance(), Err(ModelError::InvalidTransition));
    }

    #[test]
    fn advance_rejects_needs_you() {
        let s = Status::InStage(Stage::Ready).ask(q()).unwrap();
        assert_eq!(s.advance(), Err(ModelError::InvalidTransition));
    }

    #[test]
    fn ask_pauses_and_answered_resumes() {
        let asked = Status::InStage(Stage::Tailoring).ask(q()).unwrap();
        assert_eq!(
            asked,
            Status::NeedsYou {
                resume_at: Stage::Tailoring,
                question: q()
            }
        );
        assert_eq!(asked.answered(), Ok(Status::InStage(Stage::Tailoring)));
        assert_eq!(
            Status::InStage(Stage::Found).answered(),
            Err(ModelError::InvalidTransition)
        );
    }

    #[test]
    fn cannot_ask_after_submit() {
        assert_eq!(
            Status::InStage(Stage::Submitted).ask(q()),
            Err(ModelError::AlreadySubmitted)
        );
    }

    #[test]
    fn outcome_only_from_waiting() {
        let waiting = Status::InStage(Stage::Waiting);
        assert_eq!(
            waiting.with_outcome(Stage::Interview),
            Ok(Status::InStage(Stage::Interview))
        );
        assert_eq!(
            waiting.with_outcome(Stage::Rejected),
            Ok(Status::InStage(Stage::Rejected))
        );
        assert!(Status::InStage(Stage::Ready)
            .with_outcome(Stage::Interview)
            .is_err());
        assert!(waiting.with_outcome(Stage::Tailoring).is_err());
    }

    #[test]
    fn advance_does_not_mutate() {
        let original = Status::InStage(Stage::Found);
        let next = original.advance().unwrap();
        assert_eq!(original, Status::InStage(Stage::Found));
        assert_ne!(original, next);
    }

    #[test]
    fn error_displays() {
        assert!(!ModelError::InvalidTransition.to_string().is_empty());
        assert!(!ModelError::AlreadySubmitted.to_string().is_empty());
    }
}
