use crate::model::{Application, Stage, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconState {
    Idle,
    Working,
    NeedsYou(u32),
    GoodNews,
}

/// Precedence: not running is Idle; else NeedsYou(n) if n > 0; else GoodNews for an
/// unacknowledged Interview; else Working for Found/Matched/Tailoring; else Idle.
pub fn icon_state(apps: &[Application], running: bool) -> IconState {
    if !running {
        return IconState::Idle;
    }
    let questions = apps
        .iter()
        .filter(|a| matches!(a.status, Status::NeedsYou { .. }))
        .count();
    if questions > 0 {
        return IconState::NeedsYou(questions as u32);
    }
    if apps
        .iter()
        .any(|a| a.status == Status::InStage(Stage::Interview) && !a.acknowledged)
    {
        return IconState::GoodNews;
    }
    let working = apps.iter().any(|a| {
        matches!(
            a.status,
            Status::InStage(Stage::Found | Stage::Matched | Stage::Tailoring)
        )
    });
    if working {
        IconState::Working
    } else {
        IconState::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Question;

    fn app(status: Status) -> Application {
        Application {
            id: 1,
            company: "Acme".into(),
            role: "Engineer".into(),
            status,
            match_pct: 80,
            updated_at: 0,
            submitted_at: None,
            acknowledged: false,
            priority: 0,
        }
    }

    fn acknowledged(a: Application) -> Application {
        Application {
            acknowledged: true,
            ..a
        }
    }

    fn needs_you() -> Status {
        Status::NeedsYou {
            resume_at: Stage::Tailoring,
            question: Question {
                key: "salary".into(),
                prompt: "Expected salary?".into(),
            },
        }
    }

    #[test]
    fn empty_is_idle() {
        assert_eq!(icon_state(&[], true), IconState::Idle);
    }

    #[test]
    fn two_questions_count_both() {
        let apps = [app(needs_you()), app(needs_you())];
        assert_eq!(icon_state(&apps, true), IconState::NeedsYou(2));
    }

    #[test]
    fn needs_you_outranks_good_news() {
        let apps = [app(Status::InStage(Stage::Interview)), app(needs_you())];
        assert_eq!(icon_state(&apps, true), IconState::NeedsYou(1));
    }

    #[test]
    fn unacknowledged_interview_is_good_news() {
        let apps = [app(Status::InStage(Stage::Interview))];
        assert_eq!(icon_state(&apps, true), IconState::GoodNews);
    }

    #[test]
    fn acknowledged_interview_is_idle() {
        let apps = [acknowledged(app(Status::InStage(Stage::Interview)))];
        assert_eq!(icon_state(&apps, true), IconState::Idle);
    }

    #[test]
    fn tailoring_is_working() {
        let apps = [app(Status::InStage(Stage::Tailoring))];
        assert_eq!(icon_state(&apps, true), IconState::Working);
    }

    #[test]
    fn submitted_only_is_idle() {
        let apps = [app(Status::InStage(Stage::Submitted))];
        assert_eq!(icon_state(&apps, true), IconState::Idle);
    }

    #[test]
    fn paused_is_idle_even_with_questions() {
        let apps = [app(needs_you())];
        assert_eq!(icon_state(&apps, false), IconState::Idle);
    }
}
