//! The tailored CV from `GET /v1/applications/{id}` (`cv`, or `cv_error` when tailoring
//! failed): the card shown in Job Hunter's Review & Apply and on the Tailor CV page. Lines the
//! agent reworded or moved from the profile are marked, the job's gaps listed, the lines the
//! never-invent check took out shown with why; the PDF downloads to ~/Downloads.

use super::hunter::run;
use super::hunter_view::pill;
use super::theme::{self as t, ink, tint};
use super::view::{icon, mono, text};
use super::TrackerWindow;
use gpui::{div, prelude::*, px, rgb, App, ClickEvent, Context, Div, FontWeight, SharedString, Window};
use serde_json::Value;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The Tailor CV page's view of the selected application.
#[derive(Default)]
pub(super) struct CvPane {
    /// The application `detail` belongs to (or is loading for).
    pub id: Option<Uuid>,
    pub detail: Option<Value>,
    /// Last load or download result: (ok, message).
    pub note: Option<(bool, SharedString)>,
}

/// Who shows a download's result.
#[derive(Clone, Copy)]
pub(super) enum Say {
    Hunter,
    TailorPage,
}

fn eyebrow(label: impl Into<SharedString>, color: u32) -> Div {
    mono(8.5, FontWeight::SEMIBOLD, rgb(color)).child(label.into())
}

/// Why the check took a line out, from `RemovedCvLine.reason` and `detail`.
fn reason(r: &Value) -> String {
    let detail = r["detail"].as_str().unwrap_or("");
    match r["reason"].as_str().unwrap_or("") {
        "no_facts" => "cites no profile fact".into(),
        "unknown_fact" => "cites a fact that is not in your profile".into(),
        "not_true_fact" => "claims something you marked not true".into(),
        "number" => format!("“{detail}” is not in the facts it cites"),
        "name" => format!("“{detail}” is not in the facts it cites"),
        "verifier" => "the verifier found it unsupported".into(),
        "misplaced" => "sat under the wrong role".into(),
        "outdated" => "your profile no longer backs it".into(),
        other => other.to_string(),
    }
}

/// One CV line; reworded and moved lines carry a tint and a tag.
fn cv_line(line: &Value, bullet: bool) -> Div {
    let mark = match line["change"].as_str() {
        Some("reworded") => Some(("REWORDED", t::ACCENT)),
        Some("moved") => Some(("MOVED", t::INDIGO)),
        _ => None,
    };
    let body = line["text"].as_str().unwrap_or("");
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .px(px(8.))
        .py(px(3.5))
        .rounded(px(5.))
        .border_l_2()
        .border_color(tint(t::INK, 0))
        .when_some(mark, |d, (_, c)| d.bg(tint(c, 0x12)).border_color(tint(c, 0x90)))
        .child(text(10., FontWeight::NORMAL, rgb(t::INK_BODY)).flex_1().min_w_0().child(if bullet { format!("• {body}") } else { body.to_string() }))
        .when_some(mark, |d, (label, c)| d.child(mono(7.5, FontWeight::SEMIBOLD, rgb(c)).flex_none().pt(px(1.5)).child(label)))
}

fn block(heading: String, lines: &[Value], bullets: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(eyebrow(heading, t::INK_3).pb(px(2.)))
        .children(lines.iter().map(|l| cv_line(l, bullets)))
}

fn lines_of<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

/// "CV - Acme.pdf · 5 verified proofs, 0 invented", for the submission receipt.
pub(super) fn cv_summary(cv: &Value) -> String {
    format!("{} · {} verified proofs, 0 invented", cv["file"].as_str().unwrap_or("CV.pdf"), cv["proofs"].as_u64().unwrap_or(0))
}

/// The tailored CV card, or why there is none; `None` before a package exists.
/// "0 invented" holds by construction: the server drops every line its facts do not back.
pub(super) fn cv_card(d: &Value, on_download: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Option<Div> {
    let cv = &d["cv"];
    if !cv.is_object() {
        let why = d["cv_error"].as_str()?;
        return Some(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(9.))
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x14))
                .child(icon("icons/lucide/triangle-alert.svg", 12., t::AMBER))
                .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).flex_1().min_w_0().child(format!("No tailored CV: {why}."))),
        );
    }
    let sections = lines_of(cv, "sections");
    let all = || lines_of(cv, "summary").iter().chain(sections.iter().flat_map(|s| lines_of(s, "lines")));
    let count = |change: &str| all().filter(|l| l["change"] == change).count();
    let (reworded, moved) = (count("reworded"), count("moved"));
    let gaps = lines_of(cv, "gaps");
    let removed = lines_of(cv, "removed");
    let file = cv["file"].as_str().unwrap_or("CV.pdf").to_string();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon("icons/lucide/file-text.svg", 13., t::TEAL_INK))
                .child(mono(10.5, FontWeight::BOLD, rgb(t::INK)).truncate().child(file)),
        )
        .child(pill("cv-download", Some("icons/lucide/file-text.svg"), "Download PDF", t::INK, t::SURFACE).px(px(12.)).py(px(5.)).on_click(on_download));
    let mut changed = vec![format!("✓ {} PROOFS · 0 INVENTED", cv["proofs"].as_u64().unwrap_or(0))];
    if reworded > 0 {
        changed.push(format!("{reworded} REWORDED"));
    }
    if moved > 0 {
        changed.push(format!("{moved} MOVED"));
    }
    let summary = (!lines_of(cv, "summary").is_empty()).then(|| block("SUMMARY".into(), lines_of(cv, "summary"), false));
    let body = sections.iter().map(|s| {
        let heading = s["heading"].as_str().unwrap_or("");
        block(heading.to_uppercase(), lines_of(s, "lines"), heading == "Experience")
    });
    let gaps = (!gaps.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(tint(t::AMBER, 0x10))
            .border_1()
            .border_color(tint(t::AMBER, 0x30))
            .child(eyebrow(format!("{} GAP{} · NOT IN YOUR PROFILE, LEFT OUT", gaps.len(), if gaps.len() == 1 { "" } else { "S" }), t::AMBER))
            .children(gaps.iter().map(|g| text(10., FontWeight::NORMAL, rgb(t::INK_BODY)).child(format!("– {}", g.as_str().unwrap_or("")))))
    });
    let removed = (!removed.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(eyebrow(format!("REMOVED BY THE NEVER-INVENT CHECK · {}", removed.len()), t::INK_3))
            .children(removed.iter().map(|r| {
                text(9.5, FontWeight::NORMAL, rgb(t::INK_3)).child(format!("{} — {}", r["text"].as_str().unwrap_or(""), reason(r)))
            }))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(9.))
            .bg(rgb(t::PANEL))
            .border_1()
            .border_color(ink(0x14))
            .child(header)
            .child(eyebrow(changed.join(" · "), t::TEAL_INK))
            .children(summary)
            .children(body)
            .children(gaps)
            .children(removed),
    )
}

/// Where a download goes: ~/Downloads, else the temp folder.
fn downloads(home: Option<&Path>) -> PathBuf {
    home.map(|h| h.join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir)
}

impl TrackerWindow {
    /// The Tailor CV page's inspector body: the selected application's CV and the last note.
    pub(super) fn inspector_cv(&self, cx: &mut Context<Self>) -> Div {
        let quiet = |msg: &str| text(10.5, FontWeight::NORMAL, rgb(t::INK_3)).child(msg.to_string());
        let card = match (&self.cv.detail, self.cv.id) {
            (Some(d), Some(id)) => {
                let file = d["cv"]["file"].as_str().unwrap_or("CV.pdf").to_string();
                let download = cx.listener(move |this, _, _, cx| this.cv_download(id.to_string(), file.clone(), Say::TailorPage, cx));
                cv_card(d, download).unwrap_or_else(|| quiet("No package yet. Prepare it from Job Hunter."))
            }
            _ if self.hunt_api().is_none() => quiet("Tailored CVs come from the server; demo data has none."),
            _ if self.cv.note.is_some() => div(),
            _ => quiet("Loading…"),
        };
        let note = self.cv.note.clone().map(|(ok, msg)| text(9.5, FontWeight::MEDIUM, rgb(if ok { t::TEAL_INK } else { t::RED })).child(msg));
        div().flex().flex_col().gap(px(8.)).child(card).children(note)
    }

    fn cv_say(&mut self, say: Say, ok: bool, msg: impl Into<SharedString>) {
        match say {
            Say::Hunter => self.hunt_say(ok, msg),
            Say::TailorPage => self.cv.note = Some((ok, msg.into())),
        }
    }

    /// Loads the selected application for the Tailor CV page; `refresh` reloads it even
    /// when it is the one already shown (a new snapshot may carry a new package).
    pub(super) fn cv_shown(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let want = (self.page == super::Page::Tracker && self.nav == super::model::Nav::TailorCv).then_some(self.selected).flatten();
        if want != self.cv.id {
            self.cv = CvPane { id: want, ..CvPane::default() };
        } else if !refresh {
            return;
        }
        let (Some(id), Some(source)) = (want, self.hunt_api()) else { return };
        run(
            cx,
            move || source.api().ok_or("Not signed in to the server".to_string())?.get_application(&id.to_string()),
            move |this, result, cx| {
                // The selection may have moved on meanwhile.
                if this.cv.id != Some(id) {
                    return;
                }
                match result {
                    Ok(d) => this.cv.detail = Some(d),
                    Err(e) => this.cv.note = Some((false, format!("Could not load the CV: {e}").into())),
                }
                cx.notify();
            },
        );
    }

    /// Saves the application's CV PDF to ~/Downloads under `file` and opens it.
    pub(super) fn cv_download(&mut self, app: String, file: String, say: Say, cx: &mut Context<Self>) {
        let Some(source) = self.hunt_api() else {
            self.cv_say(say, false, super::hunter::DEMO_NOTE);
            return cx.notify();
        };
        // The server's name, never a path out of the folder.
        let name = Path::new(&file).file_name().map_or_else(|| "CV.pdf".into(), |n| n.to_os_string());
        let dir = downloads(source.home.as_deref());
        run(
            cx,
            move || {
                let bytes = source.api().ok_or("Not signed in to the server")?.download_cv(&app)?;
                let path = dir.join(name);
                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                Ok::<_, String>(path)
            },
            move |this, result, cx| {
                match result {
                    Ok(path) => {
                        cx.open_with_system(&path);
                        this.cv_say(say, true, format!("Saved {}", path.display()));
                    }
                    Err(e) => this.cv_say(say, false, format!("Could not download the CV: {e}")),
                }
                cx.notify();
            },
        );
    }
}
