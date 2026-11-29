//! Career Memory: the base CV, the career story and the verified building blocks every
//! tailored CV is cut from. Data is the server's profile: the newest upload in
//! `/v1/documents` is the base CV, `/v1/profile/facts` holds the blocks, and the story is one
//! `told` fact with source `story`, so the agent drafts from it like any other fact.
//! "Update CV" uploads a file and applies what the server extracts from it; the story saves
//! itself shortly after typing stops. In demo mode the page shows the design's fixture and
//! nothing is saved.

use super::hunter::run;
use super::{Page, TrackerWindow};
use crate::api::ApiSource;
use career_protocol::facts::{FactDto, FactKind, NewFactDto};
use crate::text_field::{apply_key, KeyOutcome, TextEdit};
use gpui::{Context, KeyDownEvent, PathPromptOptions, SharedString, Window};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Longest story the editor accepts, in chars.
pub const STORY_MAX_CHARS: usize = 4000;
/// The fact source that marks the story among the profile's facts.
const STORY_SOURCE: &str = "story";
/// The fact source of everything extracted from an uploaded CV.
const IMPORT_SOURCE: &str = "import";
/// The server refuses larger uploads (`profile_routes::DOC_MAX_BYTES`).
const CV_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Quiet time after the last keystroke before the story is saved.
const SAVE_DELAY: Duration = Duration::from_millis(1200);
const IMPORT_POLL: Duration = Duration::from_secs(2);
/// Extraction is one model call; past this the page stops waiting (the server keeps going).
const IMPORT_TIMEOUT: Duration = Duration::from_secs(300);
/// Kinds listed as building blocks; contact details, role headings and skills stay off.
const BLOCK_KINDS: [FactKind; 5] =
    [FactKind::Bullet, FactKind::Project, FactKind::Certification, FactKind::Education, FactKind::Told];
/// Longest preference note, in chars (the server's limit).
pub const NOTE_MAX_CHARS: usize = 200;
pub(super) const MEMORY_DEMO_NOTE: &str = "Demo data — connect a server to save your Career Memory";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseCv {
    pub file: String,
    pub roles: u32,
    pub bullets: u32,
    /// The upload's server id, for Preview; `None` in demo.
    pub doc: Option<String>,
}

/// Where a building block came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    BaseCv,
    Story,
    Both,
    /// Added by the user outside the CV (an answer to the agent, for example).
    Told,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::BaseCv => "Base CV",
            Source::Story => "Story",
            Source::Both => "Base CV + Story",
            Source::Told => "Told by you",
        }
    }
}

/// One fact a tailored CV may use, under the organisation it happened at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The fact's server id, for Remove; `None` in demo.
    pub id: Option<i64>,
    pub org: String,
    pub fact: String,
    pub source: Source,
}

/// A preference note the agent learned from your skips, edits and replies. Only approved
/// notes steer scoring and drafting, and none is ever a CV fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The server's id; `None` in demo.
    pub id: Option<String>,
    pub text: String,
    pub approved: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CareerMemory {
    pub demo: bool,
    pub cv: Option<BaseCv>,
    /// Paragraphs separated by `\n`. The last text the server confirmed.
    pub story: String,
    /// The story's fact id once it exists on the server.
    pub story_id: Option<i64>,
    pub blocks: Vec<Block>,
    /// Pending and approved preference notes, newest first (rejected ones stay on the server).
    pub notes: Vec<Note>,
    /// Skips, edits and replies the agent has not learned from yet.
    pub new_signals: u32,
    /// New signals after which the agent learns on its own.
    pub distil_after: u32,
}

impl CareerMemory {
    /// The design's fixture in demo mode; empty until the server answers otherwise.
    pub fn new(demo: bool) -> CareerMemory {
        if demo {
            CareerMemory::demo()
        } else {
            CareerMemory::default()
        }
    }

    fn demo() -> CareerMemory {
        let block = |org: &str, fact: &str, source| Block { id: None, org: org.into(), fact: fact.into(), source };
        CareerMemory {
            demo: true,
            cv: Some(BaseCv { file: "CV_Master_2026.pdf".into(), roles: 3, bullets: 11, doc: None }),
            story: "I've spent 6 years working between product design and engineering. At Acme Corp, \
                I led the Checkout redesign (+18% conversion, -12% mobile drop-off) working \
                side-by-side with backend engineers, and built a Figma-to-React/SwiftUI design \
                system adopted by 40 engineers.\n\
                Outside my day job, I built WorkCat — a native macOS menu bar utility in SwiftUI \
                that grew organically to 12,000 weekly active users. Before Acme, I spent 3 years \
                at Studio K shipping 0→1 mobile apps and web onboarding flows."
                .into(),
            story_id: None,
            blocks: vec![
                block("Acme Corp", "Checkout redesign → +18% conversion, -12% mobile drop-off", Source::Both),
                block("Acme Corp", "Cross-platform Figma/React/SwiftUI design system (40 engineers)", Source::BaseCv),
                block("WorkCat", "Native SwiftUI macOS menu bar app → 12,000 weekly active users", Source::Story),
                block("Studio K", "0→1 mobile design language & onboarding across 3 web apps", Source::BaseCv),
            ],
            notes: vec![
                Note { id: None, text: "Prefers product teams under 50 people over large agencies.".into(), approved: false },
                Note { id: None, text: "Keep drafted answers short and concrete, without buzzwords.".into(), approved: false },
                Note { id: None, text: "Skips roles that are mostly on-call or support.".into(), approved: true },
            ],
            new_signals: 2,
            distil_after: 5,
        }
    }

    /// The page as the server holds it: `docs` is `GET /v1/documents` (oldest first, so the
    /// last one is the base CV), `facts` the live profile facts.
    pub fn from_server(facts: &[FactDto], docs: &Value, feedback: &Value) -> CareerMemory {
        let story = facts.iter().find(|f| f.source == STORY_SOURCE);
        let imported = |kind| facts.iter().filter(|f| f.kind == kind && f.source == IMPORT_SOURCE).count() as u32;
        let cv = docs["documents"].as_array().and_then(|d| d.last()).map(|d| BaseCv {
            file: d["filename"].as_str().unwrap_or("CV").to_string(),
            roles: imported(FactKind::Role),
            bullets: imported(FactKind::Bullet),
            doc: d["id"].as_str().map(String::from),
        });
        let blocks = facts
            .iter()
            .filter(|f| f.source != STORY_SOURCE && BLOCK_KINDS.contains(&f.kind))
            .map(|f| Block {
                id: Some(f.id),
                org: f
                    .role_meta
                    .as_ref()
                    .and_then(|m| m.org.as_deref())
                    .map(str::trim)
                    .filter(|o| !o.is_empty())
                    .unwrap_or_else(|| kind_label(f.kind))
                    .to_string(),
                fact: f.text.clone(),
                source: if f.source == IMPORT_SOURCE { Source::BaseCv } else { Source::Told },
            })
            .collect();
        CareerMemory {
            demo: false,
            cv,
            story: story.map(|f| f.text.clone()).unwrap_or_default(),
            story_id: story.map(|f| f.id),
            blocks,
            notes: feedback["notes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| {
                    let approved = match n["state"].as_str()? {
                        "approved" => true,
                        "pending" => false,
                        _ => return None,
                    };
                    Some(Note { id: n["id"].as_str().map(String::from), text: n["text"].as_str()?.to_string(), approved })
                })
                .collect(),
            new_signals: feedback["new_signals"].as_u64().unwrap_or(0) as u32,
            distil_after: feedback["distil_after"].as_u64().unwrap_or(0) as u32,
        }
    }
}

/// The org column for a block without one.
fn kind_label(kind: FactKind) -> &'static str {
    match kind {
        FactKind::Project => "Project",
        FactKind::Certification => "Certification",
        FactKind::Education => "Education",
        FactKind::Told => "You",
        _ => "Experience",
    }
}

/// The upload's content type by extension; `None` for files the server cannot read.
fn cv_content_type(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "txt" | "md" => "text/plain",
        _ => return None,
    })
}

/// Where the story stands against the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StorySave {
    #[default]
    Saved,
    /// Edited since the last save; a save is scheduled.
    Pending,
    Saving,
    Failed,
}

/// The page's server traffic: story saves, the CV import and the last result.
#[derive(Default)]
pub struct MemorySync {
    pub save: StorySave,
    /// Bumped on every story edit; a save marks `Saved` only if no edit followed it.
    rev: u64,
    /// A story save is on the wire; another waits for it so the story is created once.
    in_flight: bool,
    /// A CV upload and import is running.
    pub busy: bool,
    /// Last action's result: (ok, message).
    pub note: Option<(bool, SharedString)>,
}

/// Uploads the CV, waits for the server to extract it and applies the result. Returns how
/// many facts were new. Blocking: runs on the background executor.
fn import_cv(source: &ApiSource, path: &Path, file: &str, content_type: &str) -> Result<i64, String> {
    let len = std::fs::metadata(path).map_err(|e| format!("cannot read the file: {e}"))?.len();
    if len > CV_MAX_BYTES {
        return Err("the file is over 10 MB".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read the file: {e}"))?;
    let api = source.api().ok_or("Not signed in to the server")?;
    let doc = api.upload_document(file, content_type, &bytes)?;
    let batch = api.start_import(&doc)?;
    let deadline = Instant::now() + IMPORT_TIMEOUT;
    loop {
        std::thread::sleep(IMPORT_POLL);
        let import = &api.get_import(&batch)?["import"];
        match import["status"].as_str() {
            Some("extracted" | "reviewed") => return api.apply_import(&batch),
            Some("failed") => return Err(import["error"].as_str().unwrap_or("extraction failed").to_string()),
            _ if Instant::now() >= deadline => {
                return Err("the server is still reading it; try again in a few minutes".into())
            }
            _ => {}
        }
    }
}

impl TrackerWindow {
    /// The session for a server call; `None` in demo mode or without a session source.
    fn memory_api(&self) -> Option<ApiSource> {
        (!self.memory.demo && self.source.settings.is_some()).then(|| self.source.clone())
    }

    /// Whether the story can be saved at all (not demo, a session source exists).
    pub(super) fn memory_saves(&self) -> bool {
        self.memory_api().is_some()
    }

    pub(super) fn memory_say(&mut self, ok: bool, msg: impl Into<SharedString>) {
        self.memory_sync.note = Some((ok, msg.into()));
    }

    /// Re-reads the base CV, story and blocks; runs whenever the page is shown.
    pub(super) fn memory_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.memory_api() else { return };
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                Ok::<_, String>(CareerMemory::from_server(
                    &api.list_facts()?,
                    &api.list_documents()?,
                    &api.list_feedback_notes()?,
                ))
            },
            |this, result, cx| {
                match result {
                    Ok(mut fresh) => {
                        let sync = &this.memory_sync;
                        if sync.in_flight || sync.save != StorySave::Saved {
                            // Unsaved typing wins over what the server last had.
                            fresh.story = std::mem::take(&mut this.memory.story);
                            fresh.story_id = fresh.story_id.or(this.memory.story_id);
                        } else if this.story.text != fresh.story {
                            this.story = this.story.with_text(&fresh.story);
                        }
                        this.memory = fresh;
                    }
                    Err(e) => this.memory_say(false, format!("Could not load Career Memory: {e}")),
                }
                cx.notify();
            },
        );
    }

    /// The story editor changed its text: save once typing pauses.
    pub(super) fn memory_story_edited(&mut self, cx: &mut Context<Self>) {
        if !self.memory_saves() {
            return;
        }
        let sync = &mut self.memory_sync;
        sync.rev += 1;
        sync.save = StorySave::Pending;
        let rev = sync.rev;
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = view.update(cx, |this, cx| {
                // A later edit scheduled its own save.
                if this.memory_sync.rev == rev {
                    this.memory_save(cx);
                }
            });
        })
        .detach();
    }

    /// Editing ended (Esc, ⌘↩): save now instead of after the pause.
    pub(super) fn memory_flush(&mut self, cx: &mut Context<Self>) {
        if matches!(self.memory_sync.save, StorySave::Pending | StorySave::Failed) && self.memory_saves() {
            self.memory_save(cx);
        }
    }

    /// Sends the editor's story: an update, the first create, or a delete once emptied.
    fn memory_save(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.memory_api() else { return };
        if self.memory_sync.in_flight {
            // The save on the wire re-checks `rev` when it lands.
            return;
        }
        let text = self.story.text.clone();
        let id = self.memory.story_id;
        let rev = self.memory_sync.rev;
        self.memory_sync.in_flight = true;
        self.memory_sync.save = StorySave::Saving;
        let sent = text.clone();
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                match id {
                    Some(id) if text.trim().is_empty() => api.delete_fact(id).map(|()| None),
                    Some(id) => api.set_fact_text(id, &text).map(|()| Some(id)),
                    None if text.trim().is_empty() => Ok(None),
                    None => api
                        .create_fact(&NewFactDto::new(FactKind::Told, text).source(STORY_SOURCE))
                        .map(|f| Some(f.id)),
                }
            },
            move |this, result, cx| {
                this.memory_sync.in_flight = false;
                let edited_since = this.memory_sync.rev != rev;
                match result {
                    Ok(id) => {
                        this.memory.story_id = id;
                        this.memory.story = sent;
                        this.memory_sync.save = if edited_since { StorySave::Pending } else { StorySave::Saved };
                    }
                    Err(e) => {
                        this.memory_sync.save = StorySave::Failed;
                        this.memory_say(false, format!("Story not saved: {e}"));
                    }
                }
                if edited_since {
                    this.memory_save(cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// "Update CV": pick a file, then upload and index it.
    pub(super) fn memory_update_cv(&mut self, cx: &mut Context<Self>) {
        if self.memory_sync.busy {
            return;
        }
        if self.memory_api().is_none() {
            self.memory_say(false, MEMORY_DEMO_NOTE);
            return cx.notify();
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as Base CV".into()),
        });
        cx.spawn(async move |view, cx| {
            // Cancelled, or the picker failed to open: nothing to do.
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = view.update(cx, |this, cx| this.memory_import(path, cx));
        })
        .detach();
    }

    fn memory_import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(source) = self.memory_api() else { return };
        let Some(content_type) = cv_content_type(&path) else {
            self.memory_say(false, "Choose a PDF, Word (.docx) or text file");
            return cx.notify();
        };
        let file = path.file_name().map_or_else(|| "CV".into(), |n| n.to_string_lossy().into_owned());
        self.memory_sync.busy = true;
        self.memory_say(true, format!("Indexing {file} — this takes a minute"));
        run(
            cx,
            move || import_cv(&source, &path, &file, content_type),
            |this, result, cx| {
                this.memory_sync.busy = false;
                match result {
                    Ok(0) => this.memory_say(true, "CV indexed — nothing new to add"),
                    Ok(1) => this.memory_say(true, "CV indexed — 1 new fact"),
                    Ok(n) => this.memory_say(true, format!("CV indexed — {n} new facts")),
                    Err(e) => this.memory_say(false, format!("CV not indexed: {e}")),
                }
                this.memory_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// "Preview": the uploaded file, opened in its default app from a temporary copy.
    pub(super) fn memory_preview(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(cv)) = (self.memory_api(), self.memory.cv.as_ref()) else {
            self.memory_say(false, MEMORY_DEMO_NOTE);
            return cx.notify();
        };
        let Some(doc) = cv.doc.clone() else { return };
        // The upload's own name, never a path out of the preview folder.
        let name = Path::new(&cv.file).file_name().map_or_else(|| "CV".into(), |n| n.to_os_string());
        run(
            cx,
            move || {
                let bytes = source.api().ok_or("Not signed in to the server")?.download_document(&doc)?;
                let dir = std::env::temp_dir().join("career-island-preview");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join(name);
                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                Ok::<_, String>(path)
            },
            |this, result, cx| {
                match result {
                    Ok(path) => cx.open_with_system(&path),
                    Err(e) => this.memory_say(false, format!("Could not open the CV: {e}")),
                }
                cx.notify();
            },
        );
    }

    /// Removes a block for good: the server tombstones it, so a re-import skips it too.
    pub(super) fn memory_remove(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(source) = self.memory_api() else {
            self.memory_say(false, MEMORY_DEMO_NOTE);
            return cx.notify();
        };
        self.memory.blocks.retain(|b| b.id != Some(id));
        run(
            cx,
            move || source.api().ok_or("Not signed in to the server".to_string())?.delete_fact(id),
            |this, result, cx| {
                match result {
                    Ok(()) => this.memory_say(true, "Removed — tailored CVs won't use it"),
                    Err(e) => this.memory_say(false, format!("Could not remove it: {e}")),
                }
                this.memory_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Runs a note change against the server, says `done_msg`, then re-reads the page.
    fn memory_note_act(
        &mut self,
        cx: &mut Context<Self>,
        done_msg: &'static str,
        work: impl FnOnce(&crate::api::Api) -> Result<(), String> + Send + 'static,
    ) {
        let Some(source) = self.memory_api() else {
            self.memory_say(false, MEMORY_DEMO_NOTE);
            return cx.notify();
        };
        run(
            cx,
            move || work(&source.api().ok_or("Not signed in to the server")?),
            move |this, result, cx| {
                match result {
                    Ok(()) => this.memory_say(true, done_msg),
                    Err(e) => this.memory_say(false, e),
                }
                this.memory_refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Approve (`approved`) or reject a pending note. Approved notes start steering the next
    /// score and draft; a rejected one is kept server-side so it is not proposed again.
    pub(super) fn memory_note_decide(&mut self, id: String, approved: bool, cx: &mut Context<Self>) {
        if self.memory_api().is_some() {
            if approved {
                self.memory.notes.iter_mut().filter(|n| n.id.as_deref() == Some(&id)).for_each(|n| n.approved = true);
            } else {
                self.memory.notes.retain(|n| n.id.as_deref() != Some(&id));
            }
        }
        let (state, msg) = if approved {
            ("approved", "Approved — scoring and drafting will use it")
        } else {
            ("rejected", "Rejected — WorkCat won't propose it again")
        };
        self.memory_note_act(cx, msg, move |api| api.update_feedback_note(&id, &json!({ "state": state })));
    }

    pub(super) fn memory_note_delete(&mut self, id: String, cx: &mut Context<Self>) {
        if self.memory_api().is_some() {
            self.memory.notes.retain(|n| n.id.as_deref() != Some(&id));
        }
        self.memory_note_act(cx, "Note deleted", move |api| api.delete_feedback_note(&id));
    }

    /// "Learn now": distil the new signals into pending notes in the background.
    pub(super) fn memory_learn(&mut self, cx: &mut Context<Self>) {
        self.memory_note_act(cx, "Learning from your recent choices — new notes appear here", |api| api.distil_feedback());
    }

    /// Opens a note's text for editing; saving keeps its approval state.
    pub(super) fn memory_note_edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.memory.notes.iter().find(|n| n.id.as_deref() == Some(&id)) else { return };
        self.note_edit = Some((id, TextEdit::new(false, NOTE_MAX_CHARS).with_text(&note.text)));
        window.focus(&self.note_focus);
        cx.notify();
    }

    pub(super) fn memory_note_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note_edit = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    pub(super) fn memory_note_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, edit)) = self.note_edit.take() else { return };
        window.focus(&self.root_focus);
        let text = edit.text.trim().to_string();
        if text.is_empty() {
            self.memory_say(false, "A note needs some text — delete it instead");
            return cx.notify();
        }
        self.memory.notes.iter_mut().filter(|n| n.id.as_deref() == Some(&id)).for_each(|n| n.text = text.clone());
        self.memory_note_act(cx, "Note updated", move |api| api.update_feedback_note(&id, &json!({ "text": text })));
    }

    /// Keys typed into the note being edited: Enter saves, Esc cancels.
    pub(super) fn type_note(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, edit)) = &self.note_edit else { return };
        let k = &e.keystroke;
        let next = match apply_key(edit, &k.key, k.key_char.as_deref(), k.modifiers.platform || k.modifiers.control) {
            KeyOutcome::Changed(next) => next,
            KeyOutcome::Paste => match cx.read_from_clipboard().and_then(|c| c.text()) {
                Some(text) => edit.paste(&text),
                None => return,
            },
            KeyOutcome::Submit => {
                cx.stop_propagation();
                return self.memory_note_save(window, cx);
            }
            KeyOutcome::Cancel => {
                cx.stop_propagation();
                return self.memory_note_cancel(window, cx);
            }
            KeyOutcome::Ignore => return,
        };
        if let Some((_, edit)) = &mut self.note_edit {
            *edit = next;
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Page switches land here; only Career Memory reads anything.
    pub(super) fn memory_shown(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::CareerMemory {
            self.memory_refresh(cx);
        }
    }
}

/// One story paragraph, and the caret's byte offset in it when the caret sits there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoryLine<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
}

/// Splits `text` into its `\n`-separated paragraphs. `cursor` is a char index into the whole
/// text (`None` while the editor is unfocused); exactly one paragraph gets the caret.
pub fn story_lines(text: &str, cursor: Option<usize>) -> Vec<StoryLine<'_>> {
    let mut start = 0;
    text.split('\n')
        .map(|line| {
            let len = line.chars().count();
            let caret = cursor.filter(|c| (start..=start + len).contains(c)).map(|c| {
                line.char_indices().nth(c - start).map_or(line.len(), |(b, _)| b)
            });
            start += len + 1;
            StoryLine { text: line, caret }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_protocol::facts::RoleMeta;
    use serde_json::json;

    fn fact(id: i64, kind: FactKind, text: &str, source: &str, org: Option<&str>) -> FactDto {
        FactDto {
            id,
            section: kind.section(),
            kind,
            text: text.into(),
            role_meta: org.map(|o| RoleMeta { org: Some(o.into()), ..RoleMeta::default() }),
            source: source.into(),
            user_owned: false,
            differs: false,
            answers: None,
        }
    }

    #[test]
    fn server_profile_becomes_cv_story_and_blocks() {
        let facts = [
            fact(1, FactKind::Role, "Staff Engineer", "import", Some("Meridian")),
            fact(2, FactKind::Bullet, "Cut incidents 60%", "import", Some("Meridian")),
            fact(3, FactKind::Skill, "Rust", "import", None),
            fact(4, FactKind::Told, "Line one\nLine two", "story", None),
            fact(5, FactKind::Told, "Fine with relocation", "user", None),
            fact(6, FactKind::Project, "Built a menu bar app", "import", Some("  ")),
        ];
        let docs = json!({ "documents": [
            { "id": "old", "filename": "old.pdf" },
            { "id": "new", "filename": "CV_2026.pdf" },
        ] });
        let feedback = json!({ "new_signals": 3, "distil_after": 5, "notes": [
            { "id": "n1", "text": "Prefers remote.", "state": "approved" },
            { "id": "n2", "text": "Likes small teams.", "state": "pending" },
            { "id": "n3", "text": "Dropped.", "state": "rejected" },
        ] });
        let m = CareerMemory::from_server(&facts, &docs, &feedback);
        assert_eq!(
            m.cv,
            Some(BaseCv { file: "CV_2026.pdf".into(), roles: 1, bullets: 1, doc: Some("new".into()) })
        );
        assert_eq!((m.story.as_str(), m.story_id), ("Line one\nLine two", Some(4)));
        // Rejected notes stay on the server; the page lists pending and approved ones.
        let notes: Vec<_> = m.notes.iter().map(|n| (n.id.as_deref(), n.approved)).collect();
        assert_eq!(notes, [(Some("n1"), true), (Some("n2"), false)]);
        assert_eq!((m.new_signals, m.distil_after), (3, 5));
        // Roles, skills and the story itself are not blocks; a blank org falls back to the kind.
        let blocks: Vec<_> = m.blocks.iter().map(|b| (b.id, b.org.as_str(), b.source)).collect();
        assert_eq!(
            blocks,
            [
                (Some(2), "Meridian", Source::BaseCv),
                (Some(5), "You", Source::Told),
                (Some(6), "Project", Source::BaseCv),
            ]
        );
    }

    #[test]
    fn no_upload_means_no_base_cv_even_with_facts() {
        let facts = [fact(1, FactKind::Bullet, "x", "import", None)];
        let m = CareerMemory::from_server(&facts, &json!({ "documents": [] }), &json!({}));
        assert_eq!((m.cv, m.story_id, m.blocks.len()), (None, None, 1));
    }

    #[test]
    fn only_files_the_server_reads_are_accepted() {
        assert_eq!(cv_content_type(Path::new("/a/CV.PDF")), Some("application/pdf"));
        assert!(cv_content_type(Path::new("cv.docx")).is_some_and(|t| t.contains("wordprocessingml")));
        assert_eq!(cv_content_type(Path::new("cv.md")), Some("text/plain"));
        assert_eq!(cv_content_type(Path::new("cv.pages")), None);
        assert_eq!(cv_content_type(Path::new("cv")), None);
    }

    #[test]
    fn caret_lands_on_one_paragraph_at_a_byte_offset() {
        // "→" is three bytes: the caret after it must not split it.
        let text = "0→1\nab";
        let carets = |c| story_lines(text, Some(c)).iter().map(|l| l.caret).collect::<Vec<_>>();
        assert_eq!(carets(0), [Some(0), None]);
        assert_eq!(carets(2), [Some(4), None]);
        // The end of the first line and the start of the second are different chars.
        assert_eq!(carets(3), [Some(5), None]);
        assert_eq!(carets(4), [None, Some(0)]);
        assert_eq!(carets(6), [None, Some(2)]);
        assert_eq!(story_lines(text, None).iter().filter(|l| l.caret.is_some()).count(), 0);
    }

    #[test]
    fn empty_lines_stay_as_paragraphs() {
        let lines = story_lines("a\n\nb", Some(2));
        assert_eq!(lines.iter().map(|l| l.text).collect::<Vec<_>>(), ["a", "", "b"]);
        assert_eq!(lines[1].caret, Some(0));
    }
}
