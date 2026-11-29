//! Job Hunter (pen.dev "Job Hunter Option 2 v2"): the WorkCat window's queue of matches and
//! the selected match's Fit Brief / Review & Apply. Data comes from the server; the agent
//! prepares, you approve, and the submit itself happens in your browser — never automatically.
//! In demo mode the page shows a fixed fixture (`hunter_demo`) and every action only says so.

use super::hunter_demo as demo;
use super::hunter_watch::{demo_sources, HuntView, WatchModal, WatchTab};
use super::model::Nav;
use super::{Page, TrackerWindow};
use crate::api::{Api, ApiSource};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use chrono::{DateTime, Utc};
use gpui::{Context, FocusHandle, KeyDownEvent, SharedString, Window};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) const ANSWER_MAX_CHARS: usize = 2_000;
const URL_MAX_CHARS: usize = 2_048;
const NOTE_MAX_CHARS: usize = 1_000;
/// The server keeps at most this many characters of a skip reason.
const REASON_MAX_CHARS: usize = 300;
pub(super) const TAG_MAX_CHARS: usize = 40;
pub(super) const DEMO_NOTE: &str = "Demo data — connect a server to act on matches";
/// Fields Review & Apply lists before "Inspect all".
pub(super) const FIELDS_SHOWN: usize = 3;
/// The server shortlists at this score (`evaluate::next_status`).
pub(super) const SHORTLIST_SCORE: u64 = 65;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HuntTab {
    Brief,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HuntField {
    Answer,
    Url,
    Note,
    Tag,
    WatchUrl,
    WatchTag,
    /// Why the open match is being skipped (see `hunt_skip`).
    Reason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Accent,
    Good,
    Muted,
}

pub(super) struct Hunter {
    pub demo: bool,
    pub queue: Vec<Value>,
    /// Today's skipped matches: (company, why).
    pub skipped: Vec<(String, String)>,
    /// Application id -> pending screening questions (the submit gate is not counted).
    pub questions: HashMap<String, usize>,
    pub selected: Option<String>,
    pub detail: Option<Value>,
    pub tab: HuntTab,
    pub answer: TextEdit,
    /// `Some` while the Add Job URL modal is open: (url, referral note).
    pub add: Option<(TextEdit, TextEdit)>,
    /// `Some` while the Rules & Sources sheet is open (see `hunter_rules`).
    pub rules: Option<super::hunter_rules::RulesDraft>,
    /// Saved preferences, for the header's rule count and the sheet.
    pub prefs: Value,
    pub focus: [FocusHandle; 7],
    /// `Some` while "Not for me" asks why: the optional reason the server learns from.
    pub skip: Option<TextEdit>,
    /// Matches (the queue) or Watchlist (the watched boards).
    pub view: HuntView,
    /// `GET /v1/sources`: watched boards with their last check and closed roles.
    pub watch: Value,
    pub watch_tab: WatchTab,
    /// `Some` while the Watch a Company modal is open.
    pub watch_modal: Option<WatchModal>,
    /// Last action's result: (ok, message).
    pub note: Option<(bool, SharedString)>,
    pub busy: bool,
    /// Review & Apply lists every field instead of the first `FIELDS_SHOWN`.
    pub inspect_all: bool,
    /// When the queue was last read from the server.
    pub synced_at: Option<DateTime<Utc>>,
    /// Matches added with "Analyze & Pre-Fill": prepared as soon as they are scored.
    pub auto_prepare: HashSet<String>,
    /// The apply session this window opened: (application id, session id).
    pub session: Option<(String, String)>,
}

impl Hunter {
    pub fn new(is_demo: bool, cx: &mut gpui::App) -> Self {
        let mut h = Hunter {
            demo: is_demo,
            queue: Vec::new(),
            skipped: Vec::new(),
            questions: HashMap::new(),
            selected: None,
            detail: None,
            tab: HuntTab::Brief,
            answer: TextEdit::new(false, ANSWER_MAX_CHARS),
            add: None,
            rules: None,
            prefs: Value::Null,
            focus: std::array::from_fn(|_| cx.focus_handle()),
            skip: None,
            view: HuntView::Matches,
            watch: Value::Null,
            watch_tab: WatchTab::All,
            watch_modal: None,
            note: None,
            busy: false,
            inspect_all: false,
            synced_at: None,
            auto_prepare: HashSet::new(),
            session: None,
        };
        if is_demo {
            let now = Utc::now();
            let (apps, approvals) = demo::lists(now);
            h.queue = queue_of(&apps);
            h.skipped = demo::skipped();
            h.questions = questions_by_app(&approvals);
            h.prefs = demo::prefs();
            h.watch = demo_sources(now);
            h.selected = h.queue.first().map(id_of);
            h.detail = h.selected.as_deref().and_then(|id| demo::detail(id, now));
            h.synced_at = Some(now - chrono::Duration::minutes(4));
        }
        h
    }

    pub fn focus_of(&self, f: HuntField) -> &FocusHandle {
        &self.focus[f as usize]
    }
}

/// Runs `work` on the background executor, then `done` on the window with its result.
pub(super) fn run<T: Send + 'static>(
    cx: &mut Context<TrackerWindow>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut TrackerWindow, T, &mut Context<TrackerWindow>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { work() });
    cx.spawn(async move |view, cx| {
        let result = task.await;
        // Err: the window closed meanwhile; nobody to tell.
        let _ = view.update(cx, |v, cx| done(v, result, cx));
    })
    .detach();
}

/// What one refresh reads.
struct Lists {
    apps: Value,
    approvals: Value,
    prefs: Value,
    watch: Value,
}

impl TrackerWindow {
    /// The session for a server call; `None` in demo mode or when signed out.
    pub(super) fn hunt_api(&self) -> Option<ApiSource> {
        (!self.hunter.demo && self.source.settings.is_some()).then(|| self.source.clone())
    }

    pub(super) fn hunt_say(&mut self, ok: bool, msg: impl Into<SharedString>) {
        self.hunter.note = Some((ok, msg.into()));
    }

    /// Re-reads the queue, pending questions and rules, then the selected match.
    pub(super) fn hunt_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.hunt_api() else { return };
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                Ok::<_, String>(Lists {
                    apps: api.list_applications()?,
                    approvals: api.list_approvals()?,
                    prefs: api.get_preferences()?,
                    watch: api.list_sources()?,
                })
            },
            |this, result, cx| {
                match result {
                    Ok(l) => {
                        let now = Utc::now();
                        let h = &mut this.hunter;
                        h.queue = queue_of(&l.apps);
                        h.skipped = skipped_today(&l.apps, now);
                        h.questions = questions_by_app(&l.approvals);
                        h.prefs = l.prefs;
                        h.watch = l.watch;
                        h.synced_at = Some(now);
                        if h.selected.is_none() {
                            h.selected = h.queue.first().map(id_of);
                        }
                        this.hunt_auto_prepare(cx);
                        if let Some(id) = this.hunter.selected.clone() {
                            this.hunt_load(id, cx);
                        }
                    }
                    Err(e) => this.hunt_say(false, format!("Could not load the queue: {e}")),
                }
                cx.notify();
            },
        );
    }

    /// "Analyze & Pre-Fill" matches that have just been scored get drafted now.
    fn hunt_auto_prepare(&mut self, cx: &mut Context<Self>) {
        let ready: Vec<String> = self
            .hunter
            .queue
            .iter()
            .filter(|a| matches!(a["status"].as_str(), Some("evaluated" | "shortlisted" | "needs_review")))
            .map(id_of)
            .filter(|id| self.hunter.auto_prepare.contains(id))
            .collect();
        for id in ready {
            self.hunter.auto_prepare.remove(&id);
            self.hunt_act(cx, "Agent is drafting your tailored answers", move |api| api.prepare(&id));
        }
    }

    fn hunt_load(&mut self, id: String, cx: &mut Context<Self>) {
        if self.hunter.demo {
            self.hunter.detail = demo::detail(&id, Utc::now());
            return;
        }
        let Some(source) = self.hunt_api() else { return };
        let asked = id.clone();
        run(
            cx,
            move || source.api().ok_or("Not signed in to the server".to_string())?.get_application(&id),
            move |this, result, cx| {
                // A later click may have picked another match meanwhile.
                if this.hunter.selected.as_deref() != Some(asked.as_str()) {
                    return;
                }
                match result {
                    Ok(d) => this.hunter.detail = Some(d),
                    Err(e) => this.hunt_say(false, format!("Could not load the match: {e}")),
                }
                cx.notify();
            },
        );
    }

    pub(super) fn hunt_select(&mut self, id: String, cx: &mut Context<Self>) {
        let h = &mut self.hunter;
        if h.selected.as_deref() != Some(id.as_str()) {
            h.detail = None;
            h.tab = HuntTab::Brief;
            h.inspect_all = false;
            h.answer = TextEdit::new(false, ANSWER_MAX_CHARS);
            h.skip = None;
        }
        h.selected = Some(id.clone());
        self.hunt_load(id, cx);
        cx.notify();
    }

    /// J / K and ↑ / ↓: the next or previous match in the queue.
    pub(super) fn hunt_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.hunter.queue.iter().map(id_of).collect();
        if ids.is_empty() {
            return;
        }
        let at = self
            .hunter
            .selected
            .as_ref()
            .and_then(|s| ids.iter().position(|i| i == s))
            .map_or(0, |i| (i as isize + delta).clamp(0, ids.len() as isize - 1) as usize);
        self.hunt_select(ids[at].clone(), cx);
    }

    pub(super) fn hunt_tab(&mut self, tab: HuntTab, cx: &mut Context<Self>) {
        self.hunter.tab = tab;
        cx.notify();
    }

    pub(super) fn hunt_toggle_inspect(&mut self, cx: &mut Context<Self>) {
        self.hunter.inspect_all = !self.hunter.inspect_all;
        cx.notify();
    }

    /// Runs `work` against the server, shows `done_msg`, then refreshes.
    pub(super) fn hunt_act(
        &mut self,
        cx: &mut Context<Self>,
        done_msg: &'static str,
        work: impl FnOnce(&Api) -> Result<(), String> + Send + 'static,
    ) {
        let Some(source) = self.hunt_api() else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        self.hunter.busy = true;
        run(
            cx,
            move || work(&source.api().ok_or("Not signed in to the server")?),
            move |this, result, cx| {
                this.hunter.busy = false;
                match result {
                    Ok(()) => this.hunt_say(true, done_msg),
                    Err(e) => this.hunt_say(false, e),
                }
                this.hunt_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// The header's sync control: a discovery sweep now, then a fresh read.
    pub(super) fn hunt_sweep(&mut self, cx: &mut Context<Self>) {
        self.hunt_act(cx, "Sweeping your sources for new matches", |api| api.run_discovery());
    }

    /// "Not for me": asks why (optional), then `hunt_skip` skips for good.
    pub(super) fn hunt_ask_why(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hunter.selected.as_ref().and_then(|s| s.parse::<uuid::Uuid>().ok()).is_none() {
            return self.hunt_say(false, DEMO_NOTE);
        }
        self.hunter.skip = Some(TextEdit::new(false, REASON_MAX_CHARS));
        window.focus(self.hunter.focus_of(HuntField::Reason));
        cx.notify();
    }

    pub(super) fn hunt_cancel_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.skip = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    /// Skipped for good; the queue moves on. The reason, when given, teaches the agent what
    /// you pass on (it becomes a preference note only once you approve it).
    pub(super) fn hunt_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.hunter.selected.clone().and_then(|s| s.parse::<uuid::Uuid>().ok()) else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        let reason = self.hunter.skip.take().map(|r| r.text.trim().to_string()).filter(|r| !r.is_empty());
        window.focus(&self.root_focus);
        if self.hunt_api().is_some() {
            self.hunter.selected = None;
            self.hunter.detail = None;
        }
        self.hunt_act(cx, "Skipped — WorkCat won't show it again", move |api| {
            api.set_status(id, career_protocol::ApplicationStatus::Skipped, reason)
        });
    }

    /// "Save to Tracker": every match already lives in the tracker; this shows it there.
    pub(super) fn hunt_save_to_tracker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.hunter.selected.as_ref().and_then(|s| s.parse::<uuid::Uuid>().ok()) else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        self.show_tracker(Nav::All, window, cx);
        self.select(Some(id), window, cx);
    }

    pub(super) fn hunt_prepare(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.hunter.selected.clone() else { return };
        self.hunt_act(cx, "Agent is drafting your tailored answers", move |api| api.prepare(&id));
    }

    /// "Seed from WorkCat story": your Career Memory story's first paragraph, to edit.
    pub(super) fn hunt_seed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let story = self.story.text.split('\n').map(str::trim).find(|p| !p.is_empty());
        let Some(seed) = story else {
            return self.hunt_say(false, "Write your story in Career Memory first");
        };
        self.hunter.answer = TextEdit::new(false, ANSWER_MAX_CHARS).with_text(seed);
        window.focus(self.hunter.focus_of(HuntField::Answer));
        cx.notify();
    }

    /// Answers the first pending question; an empty answer accepts the agent's proposal.
    pub(super) fn hunt_answer(&mut self, cx: &mut Context<Self>) {
        let Some(q) = self.hunter.detail.as_ref().and_then(|d| first_question(d).cloned()) else { return };
        let typed = self.hunter.answer.text.trim().to_string();
        if typed.is_empty() && q["proposed"].is_null() {
            return self.hunt_say(false, "Type an answer first — WorkCat never invents one");
        }
        let id = id_of(&q);
        if self.hunt_api().is_some() {
            self.hunter.answer = TextEdit::new(false, ANSWER_MAX_CHARS);
        }
        self.hunt_act(cx, "Answer saved", move |api| {
            api.resolve_approval(&id, "approve", (!typed.is_empty()).then_some(typed.as_str()))
        });
    }

    /// "Confirm & Submit via Agent": approves the submit gate if it is still pending, takes
    /// the submit lease and opens the ATS in the browser. You click submit there.
    pub(super) fn hunt_confirm(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(d)) = (self.hunt_api(), self.hunter.detail.clone()) else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        let app = id_of(&d);
        let gate = submit_gate(&d).map(id_of);
        self.hunter.busy = true;
        run(
            cx,
            {
                let app = app.clone();
                move || {
                    let api = source.api().ok_or("Not signed in to the server")?;
                    if let Some(g) = gate {
                        api.resolve_approval(&g, "approve", None)?;
                    }
                    api.apply_session(&app)
                }
            },
            move |this, result, cx| {
                this.hunter.busy = false;
                match result {
                    Ok(v) => {
                        if let Some(url) = v["url"].as_str() {
                            cx.open_url(url);
                        }
                        let sid = v["session_id"].as_str().unwrap_or_default().to_string();
                        this.hunter.session = Some((app, sid));
                        this.hunt_say(true, "Submit in your browser, then tell WorkCat here");
                    }
                    Err(e) => this.hunt_say(false, e),
                }
                this.hunt_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Closes the open apply session: `submitted` reports it sent, else releases the lease.
    pub(super) fn hunt_finish(&mut self, submitted: bool, cx: &mut Context<Self>) {
        let Some((_, sid)) = self.hunter.session.take() else { return };
        if submitted {
            self.hunt_act(cx, "Logged to Tracker", move |api| api.report_submitted(&sid));
        } else {
            self.hunt_act(cx, "Submit cancelled — the draft is kept", move |api| api.abandon(&sid));
        }
    }

    pub(super) fn hunt_open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.rules = None;
        self.hunter.watch_modal = None;
        self.hunter.add = Some((TextEdit::new(false, URL_MAX_CHARS), TextEdit::new(false, NOTE_MAX_CHARS)));
        window.focus(self.hunter.focus_of(HuntField::Url));
        cx.notify();
    }

    pub(super) fn hunt_close_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.add = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    /// "Fit Brief Only" (`prepare` false) or "Analyze & Pre-Fill" (`prepare` true).
    pub(super) fn hunt_submit_url(&mut self, prepare: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((url, note)) = &self.hunter.add else { return };
        let (url, note) = (url.text.trim().to_string(), note.text.trim().to_string());
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return self.hunt_say(false, "Paste a full http(s) job link");
        }
        let Some(source) = self.hunt_api() else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        self.hunt_close_add(window, cx);
        self.hunter.busy = true;
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                api.add_job_url(&url, (!note.is_empty()).then_some(note.as_str()))
            },
            move |this, result, cx| {
                this.hunter.busy = false;
                match result {
                    Ok(v) => {
                        let app = v["application"].as_str().map(str::to_string);
                        if let (true, Some(id)) = (prepare, &app) {
                            this.hunter.auto_prepare.insert(id.clone());
                        }
                        this.hunter.selected = app;
                        this.hunter.detail = None;
                        this.hunter.tab = HuntTab::Brief;
                        this.hunt_say(true, "Added — WorkCat is reading the job post");
                    }
                    Err(e) => this.hunt_say(false, e),
                }
                this.hunt_refresh(cx);
                cx.notify();
            },
        );
    }

    fn hunt_edit(&self, f: HuntField) -> Option<&TextEdit> {
        let h = &self.hunter;
        match f {
            HuntField::Answer => Some(&h.answer),
            HuntField::Url => h.add.as_ref().map(|(u, _)| u),
            HuntField::Note => h.add.as_ref().map(|(_, n)| n),
            HuntField::Tag => h.rules.as_ref().and_then(|r| r.tag.as_ref()),
            HuntField::WatchUrl => h.watch_modal.as_ref().map(|m| &m.url),
            HuntField::WatchTag => h.watch_modal.as_ref().and_then(|m| m.tag.as_ref()),
            HuntField::Reason => h.skip.as_ref(),
        }
    }

    fn hunt_set_edit(&mut self, f: HuntField, next: TextEdit) {
        let h = &mut self.hunter;
        match f {
            HuntField::Answer => h.answer = next,
            HuntField::Url => {
                if let Some((u, _)) = &mut h.add {
                    *u = next;
                }
            }
            HuntField::Note => {
                if let Some((_, n)) = &mut h.add {
                    *n = next;
                }
            }
            HuntField::Tag => {
                if let Some(r) = &mut h.rules {
                    r.tag = Some(next);
                }
            }
            HuntField::WatchUrl => {
                if let Some(m) = &mut h.watch_modal {
                    m.url = next;
                }
            }
            HuntField::WatchTag => {
                if let Some(m) = &mut h.watch_modal {
                    m.tag = Some(next);
                }
            }
            HuntField::Reason => h.skip = Some(next),
        }
    }

    pub(super) fn hunt_type(&mut self, f: HuntField, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.hunt_edit(f) else { return };
        let k = &e.keystroke;
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), k.modifiers.platform || k.modifiers.control) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => {
                    let next = edit.paste(&text);
                    self.hunt_set_edit(f, next);
                    // A pasted link resolves right away.
                    if f == HuntField::WatchUrl {
                        self.hunt_resolve(cx);
                    }
                    cx.stop_propagation();
                    return cx.notify();
                }
                None => return,
            },
            KeyOutcome::Submit => {
                cx.stop_propagation();
                return match f {
                    HuntField::WatchUrl => self.hunt_watch_submit(window, cx),
                    HuntField::WatchTag => self.hunt_watch_add_role(window, cx),
                    HuntField::Answer => self.hunt_answer(cx),
                    HuntField::Url | HuntField::Note => self.hunt_submit_url(true, window, cx),
                    HuntField::Tag => self.hunt_add_tag(window, cx),
                    HuntField::Reason => self.hunt_skip(window, cx),
                };
            }
            KeyOutcome::Cancel => {
                cx.stop_propagation();
                return match f {
                    HuntField::WatchUrl => self.hunt_close_watch(window, cx),
                    HuntField::WatchTag => self.hunt_watch_cancel_role(window, cx),
                    HuntField::Url | HuntField::Note => self.hunt_close_add(window, cx),
                    HuntField::Tag => self.hunt_cancel_tag(window, cx),
                    HuntField::Reason => self.hunt_cancel_skip(window, cx),
                    HuntField::Answer => {
                        window.focus(&self.root_focus);
                        cx.notify();
                    }
                };
            }
            KeyOutcome::Ignore => return,
        };
        self.hunt_set_edit(f, next);
        cx.stop_propagation();
        cx.notify();
    }

    /// The page was just shown, or a new snapshot arrived while it is shown.
    pub(super) fn hunt_shown(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::JobHunter {
            self.hunt_refresh(cx);
        }
    }
}

pub(super) fn id_of(v: &Value) -> String {
    v["id"].as_str().unwrap_or_default().to_string()
}

/// Statuses the hunter still works on; submitted and later live in the tracker.
fn in_queue(status: &str) -> bool {
    matches!(
        status,
        "discovered"
            | "evaluated"
            | "shortlisted"
            | "needs_review"
            | "preparing"
            | "awaiting_approval"
            | "prepared"
            | "ready_to_submit"
            | "submitting"
            | "manual_handoff"
    )
}

pub(super) fn queue_of(apps: &Value) -> Vec<Value> {
    let mut q: Vec<Value> = apps["applications"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["status"].as_str().is_some_and(in_queue))
        .cloned()
        .collect();
    // Best fit first; unscored (still being read) last.
    q.sort_by_key(|a| std::cmp::Reverse(a["score"].as_u64().unwrap_or(0)));
    q
}

/// Matches skipped since midnight UTC, newest first: (company, role).
fn skipped_today(apps: &Value, now: DateTime<Utc>) -> Vec<(String, String)> {
    apps["applications"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["status"] == "skipped")
        .filter(|a| a["updated_at"].as_str().and_then(parse_ts).is_some_and(|t| t.date_naive() == now.date_naive()))
        .map(|a| (a["company"].as_str().unwrap_or("?").to_string(), a["role"].as_str().unwrap_or("").to_string()))
        .collect()
}

pub(super) fn questions_by_app(approvals: &Value) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for a in approvals["approvals"].as_array().into_iter().flatten() {
        if let (Some(app), true) = (a["application_id"].as_str(), a["kind"] != "submit_application") {
            *m.entry(app.to_string()).or_default() += 1;
        }
    }
    m
}

/// The queue card's status line.
pub(super) fn status_line(status: &str, questions: usize) -> (String, Tone) {
    let q = if questions == 1 { "1 question".to_string() } else { format!("{questions} questions") };
    match status {
        "discovered" => ("Reading job post".into(), Tone::Muted),
        "evaluated" | "shortlisted" | "needs_review" => ("New match · Not drafted yet".into(), Tone::Muted),
        "preparing" => ("Agent drafting…".into(), Tone::Accent),
        "awaiting_approval" if questions > 0 => (format!("Agent draft ready · {q}"), Tone::Accent),
        "awaiting_approval" | "prepared" | "ready_to_submit" => ("Ready to submit · 0 gaps".into(), Tone::Good),
        "submitting" => ("Submitting in your browser".into(), Tone::Accent),
        "manual_handoff" => ("Manual handoff kit ready".into(), Tone::Muted),
        other => (other.replace('_', " "), Tone::Muted),
    }
}

/// Pending screening questions for one application, oldest first.
fn pending_questions(d: &Value) -> impl Iterator<Item = &Value> {
    d["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["state"] == "pending" && a["kind"] != "submit_application")
}

pub(super) fn first_question(d: &Value) -> Option<&Value> {
    pending_questions(d).next()
}

pub(super) fn question_count(d: &Value) -> usize {
    pending_questions(d).count()
}

fn submit_gate(d: &Value) -> Option<&Value> {
    d["approvals"]
        .as_array()?
        .iter()
        .find(|a| a["state"] == "pending" && a["kind"] == "submit_application")
}

/// (filled, total) ATS fields in the prepared package.
pub(super) fn filled(d: &Value) -> (usize, usize) {
    let fields = d["package"].as_array().map(Vec::as_slice).unwrap_or_default();
    let done = fields.iter().filter(|f| f["value"].as_str().is_some_and(|v| !v.trim().is_empty())).count();
    (done, fields.len())
}

/// "https://www.vercel.com/careers/" -> "vercel.com/careers".
pub(super) fn url_label(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    rest.trim_end_matches('/')
}

/// "https://jobs.lever.co/acme/1" -> "jobs.lever.co".
pub(super) fn host(url: &str) -> &str {
    let label = url_label(url);
    label.split('/').next().unwrap_or(label)
}

/// The applicant system a link points at, by host.
pub(super) fn ats_of(url: &str) -> &'static str {
    let h = host(url);
    if h.contains("ashbyhq") {
        "Ashby"
    } else if h.contains("greenhouse") {
        "Greenhouse"
    } else if h.contains("lever.co") {
        "Lever"
    } else if h.contains("workable") {
        "Workable"
    } else {
        "Career page"
    }
}

/// A best guess at "Company — Role" from the link alone, before the post is fetched:
/// "linear.app/careers/staff-product-designer" -> "Linear — Staff Product Designer".
pub(super) fn guess_role(url: &str) -> Option<String> {
    let label = url_label(url);
    let mut parts = label.split('/');
    let h = parts.next()?;
    let path: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    let board = ats_of(url) != "Career page";
    let company = if board { *path.first()? } else { h.split('.').find(|p| *p != "jobs" && *p != "careers")? };
    let role = path.last().filter(|r| r.contains('-') && !r.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))?;
    Some(format!("{} — {}", title_case(company), title_case(role)))
}

fn title_case(s: &str) -> String {
    s.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// RFC 3339 (the list) or Postgres text (the detail: "2026-11-28 05:22:01.59+00").
pub(super) fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f%#z"))
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// "just now", "18m", "3h", "2d".
pub(super) fn age(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let mins = (now - since).num_minutes().max(0);
    match mins {
        0 => "just now".into(),
        1..=59 => format!("{mins}m"),
        60..=1439 => format!("{}h", mins / 60),
        _ => format!("{}d", mins / 1440),
    }
}

/// "18m ago", or "just now".
pub(super) fn ago(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    match age(since, now) {
        a if a == "just now" => a,
        a => format!("{a} ago"),
    }
}

/// Pay as the tracker writes it ("$195k"), from the server's `compensation`.
pub(super) fn comp_label(v: &Value) -> Option<String> {
    let c: career_protocol::Compensation = serde_json::from_value(v.clone()).ok()?;
    Some(super::model::comp(&c).short)
}

/// One "why you fit" proof: (title, body, source). Server reasons are plain strings, split
/// at a short "Title: " lead-in; the demo's carry their Career Memory source.
pub(super) fn proof(r: &Value) -> Option<(Option<String>, String, Option<String>)> {
    if let Some(s) = r.as_str() {
        return Some(match s.split_once(": ") {
            Some((head, rest)) if head.len() <= 48 => (Some(head.to_string()), rest.to_string(), None),
            _ => (None, s.to_string(), None),
        });
    }
    Some((
        r["title"].as_str().map(str::to_string),
        r["text"].as_str()?.to_string(),
        r["source"].as_str().map(str::to_string),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(s: &str) -> DateTime<Utc> {
        parse_ts(s).unwrap()
    }

    #[test]
    fn queue_keeps_hunting_states_best_fit_first() {
        let apps = json!({"applications": [
            {"id": "a", "status": "shortlisted", "score": 80},
            {"id": "b", "status": "submitted", "score": 99},
            {"id": "c", "status": "awaiting_approval", "score": 96},
            {"id": "d", "status": "discovered", "score": null},
            {"id": "e", "status": "skipped", "score": 90},
        ]});
        let ids: Vec<String> = queue_of(&apps).iter().map(id_of).collect();
        assert_eq!(ids, ["c", "a", "d"]);
    }

    #[test]
    fn skipped_today_only() {
        let apps = json!({"applications": [
            {"company": "NovaChain", "role": "Eng", "status": "skipped", "updated_at": "2026-11-28T09:00:00Z"},
            {"company": "Old", "role": "Eng", "status": "skipped", "updated_at": "2026-11-27T09:00:00Z"},
            {"company": "Live", "role": "Eng", "status": "shortlisted", "updated_at": "2026-11-28T09:00:00Z"},
        ]});
        assert_eq!(skipped_today(&apps, at("2026-11-28T12:00:00Z")), [("NovaChain".to_string(), "Eng".to_string())]);
    }

    #[test]
    fn questions_skip_the_submit_gate() {
        let ap = json!({"approvals": [
            {"application_id": "a", "kind": "screening_answer"},
            {"application_id": "a", "kind": "screening_answer"},
            {"application_id": "a", "kind": "submit_application"},
            {"application_id": null, "kind": "screening_answer"},
        ]});
        let m = questions_by_app(&ap);
        assert_eq!(m.get("a"), Some(&2));
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn status_line_reads_like_the_design() {
        assert_eq!(status_line("awaiting_approval", 1), ("Agent draft ready · 1 question".into(), Tone::Accent));
        assert_eq!(status_line("awaiting_approval", 0).1, Tone::Good);
        assert_eq!(status_line("ready_to_submit", 0).0, "Ready to submit · 0 gaps");
        assert_eq!(status_line("shortlisted", 0).0, "New match · Not drafted yet");
    }

    #[test]
    fn detail_helpers() {
        let d = json!({
            "package": [{"value": "Alex"}, {"value": " "}, {"value": null}],
            "approvals": [
                {"id": "g", "kind": "submit_application", "state": "pending"},
                {"id": "q1", "kind": "screening_answer", "state": "approved"},
                {"id": "q2", "kind": "screening_answer", "state": "pending"},
            ],
        });
        assert_eq!(filled(&d), (1, 3));
        assert_eq!(question_count(&d), 1);
        assert_eq!(first_question(&d).map(id_of).as_deref(), Some("q2"));
        assert_eq!(submit_gate(&d).map(id_of).as_deref(), Some("g"));
    }

    #[test]
    fn links_read_like_the_design() {
        assert_eq!(url_label("https://www.vercel.com/careers/?x=1"), "vercel.com/careers");
        assert_eq!(host("https://jobs.lever.co/acme/1"), "jobs.lever.co");
        assert_eq!(ats_of("https://jobs.ashbyhq.com/linear/abc"), "Ashby");
        assert_eq!(ats_of("https://linear.app/careers/x"), "Career page");
        assert_eq!(guess_role("https://linear.app/careers/staff-product-designer").as_deref(), Some("Linear — Staff Product Designer"));
        assert_eq!(guess_role("https://jobs.lever.co/acme/senior-designer").as_deref(), Some("Acme — Senior Designer"));
        assert_eq!(guess_role("https://boards.greenhouse.io/acme/jobs/4012345"), None);
    }

    #[test]
    fn times_parse_both_server_formats() {
        let now = at("2026-11-28T12:00:00Z");
        assert_eq!(age(at("2026-11-28 11:41:59.5+00"), now), "18m");
        assert_eq!(ago(at("2026-11-28T09:00:00Z"), now), "3h ago");
        assert_eq!(ago(now, now), "just now");
        assert_eq!(age(at("2026-11-25T12:00:00Z"), now), "3d");
    }

    #[test]
    fn proofs_from_strings_and_objects() {
        assert_eq!(proof(&json!("Scale: 40 engineers")), Some((Some("Scale".into()), "40 engineers".into(), None)));
        assert_eq!(proof(&json!("Strong Rust match")), Some((None, "Strong Rust match".into(), None)));
        assert_eq!(
            proof(&json!({"title": "Hybrid", "text": "Ships SwiftUI", "source": "Story"})),
            Some((Some("Hybrid".into()), "Ships SwiftUI".into(), Some("Story".into())))
        );
        assert_eq!(comp_label(&json!({"annual": 195000, "currency": "USD", "detail": null})).as_deref(), Some("$195k"));
    }
}
