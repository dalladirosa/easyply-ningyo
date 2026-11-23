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

    const IDLE_STAGES: [Stage; 5] = [
        Stage::Ready,
        Stage::Submitted,
        Stage::Waiting,
        Stage::Rejected,
        Stage::Skipped,
    ];

    const WORKING_STAGES: [Stage; 3] = [Stage::Found, Stage::Matched, Stage::Tailoring];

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

    #[test]
    fn every_idle_stage_is_idle() {
        for stage in IDLE_STAGES {
            let apps = [app(Status::InStage(stage))];
            assert_eq!(icon_state(&apps, true), IconState::Idle, "{stage:?}");
            let apps = [acknowledged(app(Status::InStage(stage)))];
            assert_eq!(
                icon_state(&apps, true),
                IconState::Idle,
                "acknowledged {stage:?}"
            );
        }
    }

    #[test]
    fn all_idle_stages_together_are_idle() {
        let mut apps: Vec<_> = IDLE_STAGES
            .into_iter()
            .map(|s| app(Status::InStage(s)))
            .collect();
        apps.push(acknowledged(app(Status::InStage(Stage::Interview))));
        assert_eq!(icon_state(&apps, true), IconState::Idle);
    }

    #[test]
    fn every_working_stage_is_working() {
        for stage in WORKING_STAGES {
            let apps = [app(Status::InStage(stage))];
            assert_eq!(icon_state(&apps, true), IconState::Working, "{stage:?}");
            let apps = [acknowledged(app(Status::InStage(stage)))];
            assert_eq!(
                icon_state(&apps, true),
                IconState::Working,
                "acknowledged {stage:?}"
            );
        }
    }

    #[test]
    fn working_outranks_idle_stages() {
        for working in WORKING_STAGES {
            for idle in IDLE_STAGES {
                let apps = [app(Status::InStage(idle)), app(Status::InStage(working))];
                assert_eq!(
                    icon_state(&apps, true),
                    IconState::Working,
                    "{working:?} + {idle:?}"
                );
            }
        }
    }

    #[test]
    fn needs_you_outranks_working() {
        for stage in WORKING_STAGES {
            let apps = [app(Status::InStage(stage)), app(needs_you())];
            assert_eq!(icon_state(&apps, true), IconState::NeedsYou(1), "{stage:?}");
        }
    }

    #[test]
    fn needs_you_outranks_idle_stages() {
        for stage in IDLE_STAGES {
            let apps = [app(needs_you()), app(Status::InStage(stage))];
            assert_eq!(icon_state(&apps, true), IconState::NeedsYou(1), "{stage:?}");
        }
    }

    #[test]
    fn good_news_outranks_working() {
        for stage in WORKING_STAGES {
            let apps = [
                app(Status::InStage(stage)),
                app(Status::InStage(Stage::Interview)),
            ];
            assert_eq!(icon_state(&apps, true), IconState::GoodNews, "{stage:?}");
        }
    }

    #[test]
    fn good_news_outranks_idle_stages() {
        for stage in IDLE_STAGES {
            let apps = [
                app(Status::InStage(stage)),
                app(Status::InStage(Stage::Interview)),
            ];
            assert_eq!(icon_state(&apps, true), IconState::GoodNews, "{stage:?}");
        }
    }

    #[test]
    fn acknowledged_interview_does_not_hide_working() {
        let apps = [
            acknowledged(app(Status::InStage(Stage::Interview))),
            app(Status::InStage(Stage::Matched)),
        ];
        assert_eq!(icon_state(&apps, true), IconState::Working);
    }

    #[test]
    fn one_unacknowledged_interview_among_acknowledged_is_good_news() {
        let apps = [
            acknowledged(app(Status::InStage(Stage::Interview))),
            app(Status::InStage(Stage::Interview)),
        ];
        assert_eq!(icon_state(&apps, true), IconState::GoodNews);
    }

    #[test]
    fn acknowledged_question_still_counts() {
        let apps = [acknowledged(app(needs_you())), app(needs_you())];
        assert_eq!(icon_state(&apps, true), IconState::NeedsYou(2));
    }

    #[test]
    fn questions_count_only_needs_you_rows() {
        let apps = [
            app(needs_you()),
            app(Status::InStage(Stage::Interview)),
            app(Status::InStage(Stage::Tailoring)),
            app(needs_you()),
            app(Status::InStage(Stage::Submitted)),
            app(needs_you()),
        ];
        assert_eq!(icon_state(&apps, true), IconState::NeedsYou(3));
    }

    #[test]
    fn result_does_not_depend_on_order() {
        let mut apps = vec![
            app(Status::InStage(Stage::Found)),
            app(Status::InStage(Stage::Interview)),
            app(Status::InStage(Stage::Waiting)),
        ];
        assert_eq!(icon_state(&apps, true), IconState::GoodNews);
        apps.reverse();
        assert_eq!(icon_state(&apps, true), IconState::GoodNews);
    }

    #[test]
    fn paused_is_idle_for_every_state() {
        let mut apps = vec![app(needs_you()), app(Status::InStage(Stage::Interview))];
        apps.extend(WORKING_STAGES.into_iter().map(|s| app(Status::InStage(s))));
        apps.extend(IDLE_STAGES.into_iter().map(|s| app(Status::InStage(s))));
        for a in &apps {
            assert_eq!(
                icon_state(std::slice::from_ref(a), false),
                IconState::Idle,
                "{:?}",
                a.status
            );
        }
        assert_eq!(icon_state(&apps, false), IconState::Idle);
        assert_eq!(icon_state(&[], false), IconState::Idle);
    }
}
