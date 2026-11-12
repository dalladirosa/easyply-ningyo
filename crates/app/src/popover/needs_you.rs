//! Needs-you banner logic: answer or skip the oldest open question.

use ningyo_core::{truncate, NeedsYouItem, Stage, Status, Store, StoreError};
use std::fmt;
use std::time::{Duration, Instant};

const COMPANY_CHARS: usize = 24;
const ROLE_CHARS: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    Empty,
    /// The application is no longer waiting on this question (answered, skipped or moved on).
    NotWaiting,
    Store(StoreError),
}

impl fmt::Display for AnswerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnswerError::Empty => f.write_str("Enter an answer"),
            AnswerError::NotWaiting => f.write_str("This question is no longer open"),
            AnswerError::Store(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AnswerError {}

impl From<StoreError> for AnswerError {
    fn from(e: StoreError) -> AnswerError {
        AnswerError::Store(e)
    }
}

/// Saves the trimmed answer and resumes the application where it paused. The status is
/// read fresh from the store, so a stale banner cannot resume an app that moved on.
pub fn submit_answer(
    store: &Store,
    item: &NeedsYouItem,
    value: &str,
    now: i64,
) -> Result<(), AnswerError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(AnswerError::Empty);
    }
    // Checked before saving, so a refused answer leaves nothing behind.
    let resume_at = still_waiting(store, item)?;
    store.save_answer(&item.question.key, value)?;
    store.set_status(item.app_id, &Status::InStage(resume_at), now)?;
    Ok(())
}

/// The stage to resume at, if the app (read fresh from the store) still waits on `item`'s question.
fn still_waiting(store: &Store, item: &NeedsYouItem) -> Result<Stage, AnswerError> {
    let app = store
        .list()?
        .into_iter()
        .find(|a| a.id == item.app_id)
        .ok_or(StoreError::NotFound(item.app_id))?;
    match app.status {
        Status::NeedsYou {
            resume_at,
            question,
        } if question.key == item.question.key => Ok(resume_at),
        _ => Err(AnswerError::NotWaiting),
    }
}

/// Drops the job, but only while it still waits on this question: a stale banner must not
/// overwrite an app that has since moved on.
pub fn skip(store: &Store, item: &NeedsYouItem, now: i64) -> Result<(), AnswerError> {
    still_waiting(store, item)?;
    store.set_status(item.app_id, &Status::InStage(Stage::Skipped), now)?;
    Ok(())
}

/// Banner strings: (question, "Company · Role"), cut so the line stays one line.
pub fn banner_title(item: &NeedsYouItem) -> (String, String) {
    let context = format!(
        "{} · {}",
        truncate(&item.company, COMPANY_CHARS),
        truncate(&item.role, ROLE_CHARS)
    );
    (item.question.prompt.clone(), context)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Text(String),
    Send,
    Cancel,
    Ignore,
}

/// What a key press does to the draft. `shortcut` is true while cmd or ctrl is held.
pub fn edit(draft: &str, key: &str, key_char: Option<&str>, shortcut: bool) -> Edit {
    match (key, key_char) {
        ("enter", _) => Edit::Send,
        ("escape", _) => Edit::Cancel,
        ("backspace", _) => {
            let mut s = draft.to_string();
            s.pop();
            Edit::Text(s)
        }
        (_, Some(c)) if !shortcut && !c.chars().any(char::is_control) => {
            Edit::Text(format!("{draft}{c}"))
        }
        _ => Edit::Ignore,
    }
}

/// How long a click in the field may take to make the panel key (activation is asynchronous).
pub const ACTIVATION_GRACE: Duration = Duration::from_millis(500);
/// With no keystroke for this long, editing ends even if the panel is still key.
pub const EDIT_IDLE: Duration = Duration::from_secs(60);

/// When the answer field took focus, and when it last saw a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Editing {
    pub started: Instant,
    pub last_key: Instant,
}

/// True when the shell should stop treating the popover as being edited.
pub fn editing_expired(e: Editing, now: Instant, window_active: bool) -> bool {
    let never_became_key = !window_active && now.duration_since(e.started) >= ACTIVATION_GRACE;
    never_became_key || now.duration_since(e.last_key) >= EDIT_IDLE
}

#[cfg(test)]
mod tests {
    use super::*;
    use ningyo_core::{icon_state, IconState, NeedsYouVm, NewApplication, Question};

    fn store_with(company: &str, n: usize) -> (Store, Vec<i64>) {
        let store = Store::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let new = NewApplication {
                    company: format!("{company}{i}"),
                    role: "Analyst".into(),
                    match_pct: 80,
                };
                store.insert(&new, 10).unwrap().id
            })
            .collect();
        (store, ids)
    }

    fn ask(store: &Store, id: i64, key: &str, at: i64) {
        let q = Question {
            key: key.into(),
            prompt: "Expected monthly salary?".into(),
        };
        let status = Status::InStage(Stage::Tailoring).ask(q).unwrap();
        store.set_status(id, &status, at).unwrap();
    }

    fn first(store: &Store) -> NeedsYouItem {
        NeedsYouVm::build(&store.list().unwrap()).first.unwrap()
    }

    fn status_of(store: &Store, id: i64) -> Status {
        store
            .list()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
            .status
    }

    #[test]
    fn submit_answer_saves_and_resumes() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        submit_answer(&store, &first(&store), "18.000.000", 30).unwrap();
        assert_eq!(status_of(&store, ids[0]), Status::InStage(Stage::Tailoring));
        assert_eq!(
            store.answer("salary").unwrap().as_deref(),
            Some("18.000.000")
        );
    }

    #[test]
    fn empty_answer_is_rejected_and_state_unchanged() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        assert_eq!(
            submit_answer(&store, &first(&store), "  \t ", 30),
            Err(AnswerError::Empty)
        );
        assert!(matches!(status_of(&store, ids[0]), Status::NeedsYou { .. }));
        assert_eq!(store.answer("salary").unwrap(), None);
    }

    #[test]
    fn answer_is_trimmed() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        submit_answer(&store, &first(&store), "  18000000 \n", 30).unwrap();
        assert_eq!(store.answer("salary").unwrap().as_deref(), Some("18000000"));
    }

    #[test]
    fn skip_marks_skipped() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        skip(&store, &first(&store), 30).unwrap();
        assert_eq!(status_of(&store, ids[0]), Status::InStage(Stage::Skipped));
    }

    #[test]
    fn answering_a_stale_item_fails_without_saving() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        let item = first(&store);
        store
            .set_status(ids[0], &Status::InStage(Stage::Ready), 25)
            .unwrap();
        assert_eq!(
            submit_answer(&store, &item, "1", 30),
            Err(AnswerError::NotWaiting)
        );
        assert_eq!(store.answer("salary").unwrap(), None);
    }

    #[test]
    fn queue_drains_in_order() {
        let (store, ids) = store_with("Co", 2);
        ask(&store, ids[0], "salary", 20);
        ask(&store, ids[1], "notice", 25);
        assert_eq!(
            icon_state(&store.list().unwrap(), true),
            IconState::NeedsYou(2)
        );

        let item = first(&store);
        assert_eq!(item.app_id, ids[0]);
        submit_answer(&store, &item, "18000000", 30).unwrap();
        let vm = NeedsYouVm::build(&store.list().unwrap());
        assert_eq!(vm.first.as_ref().map(|i| i.app_id), Some(ids[1]));
        assert_eq!(vm.queued, 0);
        assert_eq!(
            icon_state(&store.list().unwrap(), true),
            IconState::NeedsYou(1)
        );

        submit_answer(&store, &first(&store), "1 month", 40).unwrap();
        assert!(NeedsYouVm::build(&store.list().unwrap()).first.is_none());
        assert_eq!(icon_state(&store.list().unwrap(), true), IconState::Working);
    }

    #[test]
    fn skip_refuses_when_no_longer_needs_you() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        let item = first(&store);
        store
            .set_status(ids[0], &Status::InStage(Stage::Submitted), 25)
            .unwrap();
        assert_eq!(skip(&store, &item, 30), Err(AnswerError::NotWaiting));
        assert_eq!(status_of(&store, ids[0]), Status::InStage(Stage::Submitted));
    }

    #[test]
    fn skip_missing_app_is_not_found() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        let item = NeedsYouItem {
            app_id: 999,
            ..first(&store)
        };
        assert_eq!(
            skip(&store, &item, 30),
            Err(AnswerError::Store(StoreError::NotFound(999)))
        );
    }

    #[test]
    fn submit_answer_refuses_stale_question_key() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        let item = first(&store);
        // The app was answered and then asked something else.
        store
            .set_status(ids[0], &Status::InStage(Stage::Tailoring), 22)
            .unwrap();
        ask(&store, ids[0], "notice", 24);
        assert_eq!(
            submit_answer(&store, &item, "18000000", 30),
            Err(AnswerError::NotWaiting)
        );
        assert_eq!(store.answer("salary").unwrap(), None);
        assert_eq!(store.answer("notice").unwrap(), None);
        assert!(matches!(status_of(&store, ids[0]), Status::NeedsYou { .. }));
    }

    fn editing_at(base: Instant) -> Editing {
        Editing {
            started: base,
            last_key: base,
        }
    }

    #[test]
    fn editing_holds_during_activation_grace() {
        let base = Instant::now();
        let e = editing_at(base);
        assert!(!editing_expired(
            e,
            base + Duration::from_millis(100),
            false
        ));
        assert!(!editing_expired(
            e,
            base + ACTIVATION_GRACE - Duration::from_millis(1),
            false
        ));
        assert!(!editing_expired(e, base + Duration::from_secs(30), true));
    }

    #[test]
    fn editing_releases_when_inactive_past_grace() {
        let base = Instant::now();
        let e = editing_at(base);
        assert!(editing_expired(e, base + ACTIVATION_GRACE, false));
        assert!(editing_expired(e, base + Duration::from_secs(5), false));
    }

    #[test]
    fn editing_releases_after_idle_timeout() {
        let base = Instant::now();
        let e = editing_at(base);
        assert!(editing_expired(e, base + EDIT_IDLE, true));
        let typed = Editing {
            last_key: base + Duration::from_secs(50),
            ..e
        };
        assert!(!editing_expired(typed, base + EDIT_IDLE, true));
        assert!(editing_expired(
            typed,
            base + Duration::from_secs(50) + EDIT_IDLE,
            true
        ));
    }

    #[test]
    fn keys_edit_the_draft() {
        assert_eq!(edit("18", "0", Some("0"), false), Edit::Text("180".into()));
        assert_eq!(edit("18", "backspace", None, false), Edit::Text("1".into()));
        assert_eq!(
            edit("", "backspace", None, false),
            Edit::Text(String::new())
        );
        assert_eq!(edit("18", "enter", Some("\n"), false), Edit::Send);
        assert_eq!(edit("18", "escape", None, false), Edit::Cancel);
        assert_eq!(edit("18", "v", Some("v"), true), Edit::Ignore);
        assert_eq!(edit("18", "tab", Some("\t"), false), Edit::Ignore);
        assert_eq!(edit("18", "left", None, false), Edit::Ignore);
        assert_eq!(edit("Rp", "é", Some("é"), false), Edit::Text("Rpé".into()));
    }

    #[test]
    fn banner_title_is_cut_for_long_and_non_latin_names() {
        let item = NeedsYouItem {
            app_id: 1,
            company: "PT Teknologi Nusantara Sejahtera Abadi Makmur".into(),
            role: "株式会社データ分析シニアエンジニア兼プロダクトマネージャー候補".into(),
            question: Question {
                key: "salary".into(),
                prompt: "Expected monthly salary?".into(),
            },
        };
        let (question, context) = banner_title(&item);
        assert_eq!(question, "Expected monthly salary?");
        let (company, role) = context.split_once(" · ").unwrap();
        assert_eq!(company.chars().count(), COMPANY_CHARS);
        assert!(company.ends_with('…'));
        assert_eq!(role.chars().count(), ROLE_CHARS);
        assert!(role.starts_with("株式会社"));

        let short = NeedsYouItem {
            company: "Northwind Labs".into(),
            role: "Data Analyst".into(),
            ..item
        };
        assert_eq!(banner_title(&short).1, "Northwind Labs · Data Analyst");
    }
}
