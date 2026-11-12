//! Needs-you banner logic: answer or skip the oldest open question.

use super::snapshot::now_secs;
use super::{theme, PopoverView};
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba, Context, Div, FontWeight,
    KeyDownEvent, PathBuilder, Stateful, Window,
};
use ningyo_core::{truncate, NeedsYouItem, Stage, Status, Store, StoreError};
use std::fmt;

const COMPANY_CHARS: usize = 24;
const ROLE_CHARS: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    Empty,
    Store(StoreError),
}

impl fmt::Display for AnswerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnswerError::Empty => f.write_str("Enter an answer"),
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
pub fn submit_answer(store: &Store, item: &NeedsYouItem, value: &str, now: i64) -> Result<(), AnswerError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(AnswerError::Empty);
    }
    let app = store
        .list()?
        .into_iter()
        .find(|a| a.id == item.app_id)
        .ok_or(StoreError::NotFound(item.app_id))?;
    // Work out the transition before saving, so a refused one leaves no stray answer.
    let resumed = app.status.answered().map_err(|e| StoreError::Sql(e.to_string()))?;
    store.save_answer(&item.question.key, value)?;
    store.set_status(item.app_id, &resumed, now)?;
    Ok(())
}

pub fn skip(store: &Store, item: &NeedsYouItem, now: i64) -> Result<(), StoreError> {
    store.set_status(item.app_id, &Status::InStage(Stage::Skipped), now).map(|_| ())
}

/// Banner strings: (question, "Company · Role"), cut so the line stays one line.
pub fn banner_title(item: &NeedsYouItem) -> (String, String) {
    let context = format!("{} · {}", truncate(&item.company, COMPANY_CHARS), truncate(&item.role, ROLE_CHARS));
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
        (_, Some(c)) if !shortcut && !c.chars().any(char::is_control) => Edit::Text(format!("{draft}{c}")),
        _ => Edit::Ignore,
    }
}

impl PopoverView {
    /// The slim one-line banner for the oldest open question, plus an inline error line.
    pub(super) fn banner(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let item = self.snap.needs.first.as_ref()?;
        let (question, context) = banner_title(item);
        let more = (self.snap.needs.queued > 0).then(|| format!("+{} more", self.snap.needs.queued));
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(0xff9a3c80))
            .bg(linear_gradient(100., linear_color_stop(rgb(0x3a2108), 0.), linear_color_stop(rgb(0x1d1308), 0.7)))
            .child(tile())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .whitespace_nowrap()
                    // The question keeps its full width; the company and role are cut first.
                    .child(div().flex_none().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(question))
                    .child(div().min_w_0().truncate().text_size(px(12.5)).text_color(rgb(0xa8987f)).child(context))
                    .children(more.map(|m| div().flex_none().text_size(px(12.)).text_color(rgb(theme::ACCENT)).child(m))),
            )
            .child(self.field(item.question.key == "salary", window, cx))
            .child(button("send", "Send", true).on_click(cx.listener(|this, _, window, cx| this.send(window, cx))))
            .child(button("skip", "Skip", false).on_click(cx.listener(|this, _, window, cx| this.skip(window, cx))));
        let error = self.error.clone().map(|e| div().pl(px(46.)).pt(px(4.)).text_size(px(12.)).text_color(rgb(theme::BAD)).child(e));
        Some(div().flex_none().flex().flex_col().child(row).children(error))
    }

    fn field(&self, rupiah: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.field_focus.is_focused(window);
        div()
            .id("answer")
            .track_focus(&self.field_focus)
            .w(px(170.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(11.))
            .py(px(6.))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(10.))
            .bg(rgb(0x000000))
            .border_1()
            .border_color(rgb(if focused { theme::ACCENT } else { 0x4a3a28 }))
            .text_size(px(14.))
            .when(rupiah, |f| f.child(div().text_color(rgb(theme::MUTED)).child("Rp")))
            .when(self.draft.is_empty() && !focused, |f| f.child(div().text_color(rgb(theme::FAINT)).child("Answer")))
            .child(self.draft.clone())
            .when(focused, |f| f.child(div().w(px(2.)).h(px(14.)).flex_none().bg(rgb(theme::ACCENT))))
            .on_click(cx.listener(|this, _, window, cx| this.start_editing(window, cx)))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if this.field_focus.is_focused(window) {
                    this.stop_editing(window);
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let shortcut = k.modifiers.platform || k.modifiers.control;
                match edit(&this.draft, &k.key, k.key_char.as_deref(), shortcut) {
                    Edit::Text(s) => {
                        this.draft = s;
                        this.error = None;
                    }
                    Edit::Send => this.send(window, cx),
                    Edit::Cancel => this.stop_editing(window),
                    Edit::Ignore => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }

    /// A pop-up panel only gets keys once it is the key window; it is non-activating,
    /// so this does not take focus from the user's frontmost app.
    fn start_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.activate_window();
        window.focus(&self.field_focus);
        self.signals.editing.set(true);
        println!("field focused");
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, window: &mut Window) {
        if self.field_focus.is_focused(window) {
            window.blur();
        }
        self.signals.editing.set(false);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.snap.needs.first.clone() else { return };
        match submit_answer(&self.store, &item, &self.draft, now_secs()) {
            Ok(()) => {
                println!("answer saved for {}", item.app_id);
                self.done(window);
            }
            Err(AnswerError::Empty) => self.error = Some(AnswerError::Empty.to_string().into()),
            Err(e) => {
                eprintln!("needs you: cannot save answer for {}: {e}", item.app_id);
                self.error = Some(format!("Could not save: {e}").into());
            }
        }
        cx.notify();
    }

    fn skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.snap.needs.first.clone() else { return };
        match skip(&self.store, &item, now_secs()) {
            Ok(()) => {
                println!("skipped {}", item.app_id);
                self.done(window);
            }
            Err(e) => {
                eprintln!("needs you: cannot skip {}: {e}", item.app_id);
                self.error = Some(format!("Could not skip: {e}").into());
            }
        }
        cx.notify();
    }

    /// Clears the field and asks the shell to reload the store, tray icon and this view.
    fn done(&mut self, window: &mut Window) {
        self.draft.clear();
        self.error = None;
        self.stop_editing(window);
        self.signals.refresh.set(true);
    }
}

fn button(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(15.))
        .py(px(7.))
        .rounded_full()
        .text_size(px(13.))
        .when(primary, |b| b.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT)).font_weight(FontWeight::SEMIBOLD))
        .when(!primary, |b| b.bg(rgb(theme::CHIP)).text_color(rgb(0xe4e4e7)).font_weight(FontWeight::MEDIUM))
        .child(label)
}

/// Orange tile with Pip's paper-plane glyph (mockup path, viewBox 92x64).
fn tile() -> Div {
    const GLYPH: [(f32, f32); 4] = [(8., 34.), (82., 8.), (58., 56.), (46., 38.)];
    let glyph = canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            let scale = 17. / 92.;
            let top = bounds.origin.y + (bounds.size.height - px(64. * scale)) / 2.;
            let left = bounds.origin.x + (bounds.size.width - px(17.)) / 2.;
            let points: Vec<_> = GLYPH.iter().map(|&(x, y)| point(left + px(x * scale), top + px(y * scale))).collect();
            let mut path = PathBuilder::fill();
            path.add_polygon(&points, true);
            match path.build() {
                Ok(p) => window.paint_path(p, rgb(theme::ON_ACCENT)),
                Err(e) => eprintln!("needs you: cannot draw glyph: {e}"),
            }
        },
    )
    .size_full();
    div().size(px(28.)).flex_none().rounded(px(9.)).bg(rgb(theme::ACCENT)).child(glyph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ningyo_core::{icon_state, IconState, NeedsYouVm, NewApplication, Question};

    fn store_with(company: &str, n: usize) -> (Store, Vec<i64>) {
        let store = Store::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let new = NewApplication { company: format!("{company}{i}"), role: "Analyst".into(), match_pct: 80 };
                store.insert(&new, 10).unwrap().id
            })
            .collect();
        (store, ids)
    }

    fn ask(store: &Store, id: i64, key: &str, at: i64) {
        let q = Question { key: key.into(), prompt: "Expected monthly salary?".into() };
        let status = Status::InStage(Stage::Tailoring).ask(q).unwrap();
        store.set_status(id, &status, at).unwrap();
    }

    fn first(store: &Store) -> NeedsYouItem {
        NeedsYouVm::build(&store.list().unwrap()).first.unwrap()
    }

    fn status_of(store: &Store, id: i64) -> Status {
        store.list().unwrap().into_iter().find(|a| a.id == id).unwrap().status
    }

    #[test]
    fn submit_answer_saves_and_resumes() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        submit_answer(&store, &first(&store), "18.000.000", 30).unwrap();
        assert_eq!(status_of(&store, ids[0]), Status::InStage(Stage::Tailoring));
        assert_eq!(store.answer("salary").unwrap().as_deref(), Some("18.000.000"));
    }

    #[test]
    fn empty_answer_is_rejected_and_state_unchanged() {
        let (store, ids) = store_with("Co", 1);
        ask(&store, ids[0], "salary", 20);
        assert_eq!(submit_answer(&store, &first(&store), "  \t ", 30), Err(AnswerError::Empty));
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
        store.set_status(ids[0], &Status::InStage(Stage::Ready), 25).unwrap();
        assert!(matches!(submit_answer(&store, &item, "1", 30), Err(AnswerError::Store(_))));
        assert_eq!(store.answer("salary").unwrap(), None);
    }

    #[test]
    fn queue_drains_in_order() {
        let (store, ids) = store_with("Co", 2);
        ask(&store, ids[0], "salary", 20);
        ask(&store, ids[1], "notice", 25);
        assert_eq!(icon_state(&store.list().unwrap(), true), IconState::NeedsYou(2));

        let item = first(&store);
        assert_eq!(item.app_id, ids[0]);
        submit_answer(&store, &item, "18000000", 30).unwrap();
        let vm = NeedsYouVm::build(&store.list().unwrap());
        assert_eq!(vm.first.as_ref().map(|i| i.app_id), Some(ids[1]));
        assert_eq!(vm.queued, 0);
        assert_eq!(icon_state(&store.list().unwrap(), true), IconState::NeedsYou(1));

        submit_answer(&store, &first(&store), "1 month", 40).unwrap();
        assert!(NeedsYouVm::build(&store.list().unwrap()).first.is_none());
        assert_eq!(icon_state(&store.list().unwrap(), true), IconState::Working);
    }

    #[test]
    fn keys_edit_the_draft() {
        assert_eq!(edit("18", "0", Some("0"), false), Edit::Text("180".into()));
        assert_eq!(edit("18", "backspace", None, false), Edit::Text("1".into()));
        assert_eq!(edit("", "backspace", None, false), Edit::Text(String::new()));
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
            question: Question { key: "salary".into(), prompt: "Expected monthly salary?".into() },
        };
        let (question, context) = banner_title(&item);
        assert_eq!(question, "Expected monthly salary?");
        let (company, role) = context.split_once(" · ").unwrap();
        assert_eq!(company.chars().count(), COMPANY_CHARS);
        assert!(company.ends_with('…'));
        assert_eq!(role.chars().count(), ROLE_CHARS);
        assert!(role.starts_with("株式会社"));

        let short = NeedsYouItem { company: "Northwind Labs".into(), role: "Data Analyst".into(), ..item };
        assert_eq!(banner_title(&short).1, "Northwind Labs · Data Analyst");
    }
}
