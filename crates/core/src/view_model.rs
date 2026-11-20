use crate::model::{Application, Question, Stage, Status};
use crate::summary::DaySummary;

const TITLE_MAX_CHARS: usize = 28;
const COMPANY_MAX_CHARS: usize = 24;

/// Cuts to `max_chars` characters (not bytes), ending in `…` when anything was removed.
pub fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Good,
    Bad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub label: &'static str,
    pub tone: Tone,
}

pub fn chip_for(status: &Status) -> Chip {
    match status {
        Status::NeedsYou { .. } => Chip {
            label: "Needs you",
            tone: Tone::Accent,
        },
        Status::InStage(stage) => {
            let tone = match stage {
                Stage::Interview => Tone::Good,
                Stage::Rejected => Tone::Bad,
                _ => Tone::Neutral,
            };
            Chip {
                label: stage.label(),
                tone,
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRow {
    pub priority: u8,
    pub id: i64,
    pub title: String,
    pub company: String,
    pub match_pct: u8,
    pub chip: Chip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineVm {
    pub summary: DaySummary,
    pub rows: Vec<JobRow>,
}

impl PipelineVm {
    pub fn build(apps: &[Application], now: i64, tz_offset_secs: i32, goal: u32) -> PipelineVm {
        let rows = apps
            .iter()
            .map(|a| JobRow {
                priority: a.priority,
                id: a.id,
                title: truncate(&a.role, TITLE_MAX_CHARS),
                company: truncate(&a.company, COMPANY_MAX_CHARS),
                match_pct: a.match_pct,
                chip: chip_for(&a.status),
            })
            .collect();
        PipelineVm {
            summary: DaySummary::compute(apps, now, tz_offset_secs, goal),
            rows,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedsYouItem {
    pub app_id: i64,
    pub company: String,
    pub role: String,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedsYouVm {
    pub first: Option<NeedsYouItem>,
    pub queued: u32,
}

impl NeedsYouVm {
    pub fn build(apps: &[Application]) -> NeedsYouVm {
        let mut waiting: Vec<(&Application, &Question)> = apps
            .iter()
            .filter_map(|a| match &a.status {
                Status::NeedsYou { question, .. } => Some((a, question)),
                Status::InStage(_) => None,
            })
            .collect();
        waiting.sort_by_key(|(a, _)| a.updated_at);
        let queued = waiting.len().saturating_sub(1) as u32;
        let first = waiting.first().map(|(a, q)| NeedsYouItem {
            app_id: a.id,
            company: a.company.clone(),
            role: a.role.clone(),
            question: (*q).clone(),
        });
        NeedsYouVm { first, queued }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Application, Question, Stage, Status};

    fn app(id: i64, status: Status, updated_at: i64) -> Application {
        Application {
            id,
            company: format!("Co{id}"),
            role: format!("Role{id}"),
            status,
            match_pct: 70,
            updated_at,
            submitted_at: None,
            acknowledged: false,
            priority: 0,
        }
    }

    fn needs(id: i64, updated_at: i64) -> Application {
        let question = Question {
            key: format!("k{id}"),
            prompt: "?".into(),
        };
        app(
            id,
            Status::NeedsYou {
                resume_at: Stage::Ready,
                question,
            },
            updated_at,
        )
    }

    #[test]
    fn truncate_handles_long_and_non_latin() {
        let t = truncate("PT Teknologi Nusantara Sejahtera Abadi", 10);
        assert_eq!(t.chars().count(), 10);
        assert!(t.ends_with('…'));
        assert_eq!(truncate("日本語です", 3), "日本…");
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("abc", 0), "");
    }

    #[test]
    fn chip_labels_and_tones() {
        let q = Question {
            key: "k".into(),
            prompt: "p".into(),
        };
        let needs = Status::NeedsYou {
            resume_at: Stage::Ready,
            question: q,
        };
        let c = chip_for(&needs);
        assert_eq!((c.label, c.tone), ("Needs you", Tone::Accent));
        let c = chip_for(&Status::InStage(Stage::Interview));
        assert_eq!((c.label, c.tone), ("Interview", Tone::Good));
        let c = chip_for(&Status::InStage(Stage::Rejected));
        assert_eq!((c.label, c.tone), ("Rejected", Tone::Bad));
        let c = chip_for(&Status::InStage(Stage::Tailoring));
        assert_eq!((c.label, c.tone), ("Tailoring", Tone::Neutral));
    }

    #[test]
    fn needs_you_vm_orders_oldest_first_and_counts_queue() {
        let mut apps = [
            needs(1, 300),
            app(9, Status::InStage(Stage::Found), 1),
            needs(2, 100),
            needs(3, 200),
        ];
        apps[0].priority = 3;
        let vm = NeedsYouVm::build(&apps);
        let first = vm.first.unwrap();
        assert_eq!(first.app_id, 2);
        assert_eq!(first.company, "Co2");
        assert_eq!(first.role, "Role2");
        assert_eq!(first.question.key, "k2");
        assert_eq!(vm.queued, 2);

        let none = NeedsYouVm::build(&[app(9, Status::InStage(Stage::Found), 1)]);
        assert!(none.first.is_none());
        assert_eq!(none.queued, 0);
    }

    #[test]
    fn pipeline_vm_rows_follow_input_order() {
        let mut long = app(5, Status::InStage(Stage::Matched), 0);
        long.role = "R".repeat(40);
        long.company = "C".repeat(40);
        let apps = [
            app(3, Status::InStage(Stage::Found), 0),
            long,
            app(1, Status::InStage(Stage::Ready), 0),
        ];
        let vm = PipelineVm::build(&apps, 0, 0, 17);
        let ids: Vec<i64> = vm.rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [3, 5, 1]);
        assert_eq!(vm.rows[1].title.chars().count(), 28);
        assert_eq!(vm.rows[1].company.chars().count(), 24);
        assert_eq!(vm.rows[0].match_pct, 70);
        assert_eq!(vm.rows[0].chip.label, "Found");
        assert_eq!(vm.summary.goal, 17);
    }
}
