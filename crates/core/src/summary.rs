use crate::model::{Application, Stage, Status};

/// Placeholder from the mockup; the user sets the real goal later.
pub const DEFAULT_GOAL: u32 = 17;

const DAY_SECS: i64 = 86_400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaySummary {
    pub applied_today: u32,
    pub goal: u32,
    pub waiting: u32,
    pub interviews: u32,
    pub rejected: u32,
    /// Submissions per local day, `week[6]` is today and `week[0]` six days ago.
    pub week: [u32; 7],
}

impl DaySummary {
    pub fn compute(apps: &[Application], now: i64, tz_offset_secs: i32, goal: u32) -> DaySummary {
        let local_day = |t: i64| (t + i64::from(tz_offset_secs)).div_euclid(DAY_SECS);
        let today = local_day(now);
        let mut week = [0u32; 7];
        let (mut waiting, mut interviews, mut rejected) = (0, 0, 0);
        for app in apps {
            match app.status {
                Status::InStage(Stage::Submitted | Stage::Waiting) => waiting += 1,
                Status::InStage(Stage::Interview) => interviews += 1,
                Status::InStage(Stage::Rejected) => rejected += 1,
                _ => {}
            }
            if let Some(t) = app.submitted_at {
                let age = today - local_day(t);
                if (0..7).contains(&age) {
                    week[6 - age as usize] += 1;
                }
            }
        }
        DaySummary {
            applied_today: week[6],
            goal,
            waiting,
            interviews,
            rejected,
            week,
        }
    }

    pub fn ring_fraction(&self) -> f32 {
        if self.goal == 0 {
            return 0.0;
        }
        (self.applied_today as f32 / self.goal as f32).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Application, Stage, Status};

    fn app(status: Status, submitted_at: Option<i64>) -> Application {
        Application {
            id: 1,
            company: "Acme".into(),
            role: "Dev".into(),
            status,
            match_pct: 80,
            updated_at: 0,
            submitted_at,
            acknowledged: false,
            priority: 0,
        }
    }

    const NOW: i64 = 1_700_000_000;

    #[test]
    fn empty_summary_has_zero_ring_without_panic() {
        let s = DaySummary::compute(&[], 0, 0, 17);
        assert_eq!(s.applied_today, 0);
        assert_eq!(s.ring_fraction(), 0.0);
        assert_eq!(DaySummary::compute(&[], 0, 0, 0).ring_fraction(), 0.0);
    }

    #[test]
    fn ring_clamps_above_goal() {
        let apps: Vec<_> = (0..20)
            .map(|_| app(Status::InStage(Stage::Submitted), Some(NOW)))
            .collect();
        let s = DaySummary::compute(&apps, NOW, 0, 17);
        assert_eq!(s.applied_today, 20);
        assert_eq!(s.ring_fraction(), 1.0);
    }

    #[test]
    fn week_buckets_by_local_day() {
        let sub = |t| app(Status::InStage(Stage::Submitted), Some(t));
        let apps = [sub(NOW), sub(NOW - 86_400), sub(NOW - 7 * 86_400)];
        let s = DaySummary::compute(&apps, NOW, 0, 17);
        assert_eq!(s.week, [0, 0, 0, 0, 0, 1, 1]);
        assert_eq!(s.applied_today, 1);

        // 20:00 UTC on day 0 is 03:00 on day 1 at UTC+7, so with now = day 1 10:00 UTC
        // it counts as today locally but as yesterday in UTC.
        let day0 = NOW - NOW.rem_euclid(86_400);
        let sub = app(Status::InStage(Stage::Submitted), Some(day0 + 20 * 3600));
        let now = day0 + 86_400 + 10 * 3600;
        assert_eq!(
            DaySummary::compute(std::slice::from_ref(&sub), now, 0, 17).week[5],
            1
        );
        let local = DaySummary::compute(&[sub], now, 25_200, 17);
        assert_eq!((local.week[5], local.week[6]), (0, 1));
    }

    #[test]
    fn counts_waiting_interviews_rejected() {
        let apps = [
            app(Status::InStage(Stage::Submitted), None),
            app(Status::InStage(Stage::Waiting), None),
            app(Status::InStage(Stage::Interview), None),
            app(Status::InStage(Stage::Rejected), None),
            app(Status::InStage(Stage::Found), None),
        ];
        let s = DaySummary::compute(&apps, NOW, 0, DEFAULT_GOAL);
        assert_eq!((s.waiting, s.interviews, s.rejected), (2, 1, 1));
    }

    #[test]
    fn negative_times_do_not_panic() {
        let a = app(Status::InStage(Stage::Submitted), Some(-1));
        let s = DaySummary::compute(&[a], -1, -43_200, 17);
        assert_eq!(s.applied_today, 1);
    }
}
