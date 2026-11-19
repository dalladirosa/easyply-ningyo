//! Export of the open tailoring as a PDF through the system save panel.

use super::cvs_page::CvsPage;
use super::cvs_state::export_file_name;
use super::jobs;
use gpui::Context;
use career_agent::pdf_out::{render_cv, PdfError};
use career_core::profile::{Fact, FactKind};
use career_core::tailoring_store::recheck;
use std::path::{Path, PathBuf};

pub(super) const UNSUPPORTED_CHARS: &str = "This CV has characters the PDF font cannot show (for example emoji). Edit those facts and export again.";

impl CvsPage {
    pub(super) fn can_export(&self) -> bool {
        !self.busy() && !self.exporting && self.current.as_ref().is_some_and(|t| t.cv.is_some())
    }

    /// Asks where to save, then renders and writes on the background executor. Messages never
    /// hold the path or the CV text.
    pub(super) fn export(&mut self, cx: &mut Context<Self>) {
        if !self.can_export() {
            return;
        }
        // The profile as it is now: lines it no longer backs stay out of the PDF.
        self.reload();
        let Some(t) = self.current.as_ref() else {
            return;
        };
        let Some((cv, _)) = recheck(t, &self.facts) else {
            return;
        };
        let name = export_file_name(&t.role, &t.company);
        let contact: Vec<Fact> = self
            .facts
            .iter()
            .filter(|f| f.kind == FactKind::Contact)
            .cloned()
            .collect();
        self.exporting = true;
        self.status = None;
        let asked = cx.prompt_for_new_path(&export_dir(), Some(&name));
        cx.spawn(async move |this, cx| {
            // A cancelled, failed or dropped panel all mean "no file".
            let path = match asked.await {
                Ok(Ok(Some(p))) => Some(p),
                _ => None,
            };
            // Err: the window closed while the panel was open.
            let _ = this.update(cx, |this, cx| match path {
                Some(p) => this.write_pdf(cv, contact, p, cx),
                None => {
                    this.exporting = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn write_pdf(
        &mut self,
        cv: career_core::tailored::TailoredCv,
        contact: Vec<Fact>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        jobs::run(
            cx,
            move || -> Result<(), String> {
                let bytes = render_cv(&cv, &contact).map_err(|e| match e {
                    PdfError::UnsupportedCharacters => UNSUPPORTED_CHARS.to_string(),
                    _ => "Could not make the PDF.".to_string(),
                })?;
                std::fs::write(&path, bytes).map_err(|_| "Could not save the PDF.".to_string())
            },
            |this, result, cx| {
                this.exporting = false;
                match result {
                    Ok(()) => this.say(true, "PDF saved."),
                    Err(e) => this.say(false, e),
                }
                cx.notify();
            },
        );
    }
}

/// The user's Documents folder if there is one, else the home folder.
fn export_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let docs = home.join("Documents");
    if Path::is_dir(&docs) {
        docs
    } else {
        home
    }
}
