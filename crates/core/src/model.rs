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

    const ALL_STAGES: [Stage; 9] = [
        Stage::Found,
        Stage::Matched,
        Stage::Tailoring,
        Stage::Ready,
        Stage::Submitted,
        Stage::Waiting,
        Stage::Interview,
        Stage::Rejected,
        Stage::Skipped,
    ];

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

    #[test]
    fn stage_next_and_advance_cover_every_stage() {
        let expected = [
            Some(Stage::Matched),
            Some(Stage::Tailoring),
            Some(Stage::Ready),
            Some(Stage::Submitted),
            Some(Stage::Waiting),
            None,
            None,
            None,
            None,
        ];
        for (stage, next) in ALL_STAGES.into_iter().zip(expected) {
            assert_eq!(stage.next(), next, "{stage:?}");
            assert_eq!(
                Status::InStage(stage).advance(),
                next.map(Status::InStage)
                    .ok_or(ModelError::InvalidTransition),
                "{stage:?}"
            );
        }
    }

    #[test]
    fn ask_pauses_every_pre_submit_stage() {
        for stage in [Stage::Found, Stage::Matched, Stage::Tailoring, Stage::Ready] {
            let status = Status::InStage(stage);
            let asked = status.ask(q()).unwrap();
            assert_eq!(
                asked,
                Status::NeedsYou {
                    resume_at: stage,
                    question: q(),
                }
            );
            assert_eq!(asked.answered(), Ok(status.clone()));
            assert_eq!(status, Status::InStage(stage));
        }
    }

    #[test]
    fn ask_rejects_every_post_submit_stage() {
        for stage in [
            Stage::Submitted,
            Stage::Waiting,
            Stage::Interview,
            Stage::Rejected,
            Stage::Skipped,
        ] {
            assert_eq!(
                Status::InStage(stage).ask(q()),
                Err(ModelError::AlreadySubmitted),
                "{stage:?}"
            );
        }
    }

    #[test]
    fn answered_rejects_every_in_stage_status() {
        for stage in ALL_STAGES {
            assert_eq!(
                Status::InStage(stage).answered(),
                Err(ModelError::InvalidTransition),
                "{stage:?}"
            );
        }
    }

    #[test]
    fn needs_you_only_allows_answering_for_every_resume_stage() {
        for stage in ALL_STAGES {
            let status = Status::NeedsYou {
                resume_at: stage,
                question: q(),
            };
            let original = status.clone();
            assert_eq!(status.advance(), Err(ModelError::InvalidTransition));
            let replacement = Question {
                key: "location".into(),
                prompt: "Preferred location?".into(),
            };
            assert_eq!(status.ask(replacement), Err(ModelError::InvalidTransition));
            for outcome in ALL_STAGES {
                assert_eq!(
                    status.with_outcome(outcome),
                    Err(ModelError::InvalidTransition),
                    "{stage:?} -> {outcome:?}"
                );
            }
            assert_eq!(status.answered(), Ok(Status::InStage(stage)));
            assert_eq!(status, original);
        }
    }

    #[test]
    fn with_outcome_checks_every_source_and_destination() {
        for stage in ALL_STAGES {
            let status = Status::InStage(stage);
            for outcome in ALL_STAGES {
                let expected = match (stage, outcome) {
                    (Stage::Waiting, Stage::Interview | Stage::Rejected) => {
                        Ok(Status::InStage(outcome))
                    }
                    _ => Err(ModelError::InvalidTransition),
                };
                assert_eq!(
                    status.with_outcome(outcome),
                    expected,
                    "{stage:?} -> {outcome:?}"
                );
            }
            assert_eq!(status, Status::InStage(stage));
        }
    }

    #[test]
    fn model_errors_have_exact_messages_and_no_source() {
        use std::error::Error;

        for (error, message) in [
            (ModelError::InvalidTransition, "invalid status transition"),
            (
                ModelError::AlreadySubmitted,
                "application already submitted",
            ),
        ] {
            assert_eq!(error.to_string(), message);
            assert!(error.source().is_none());
        }
    }
}
