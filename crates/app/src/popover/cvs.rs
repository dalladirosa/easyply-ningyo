use super::{theme, PopoverView};
use gpui::{div, prelude::*, px, rgb, Context, Div, ElementId, FontWeight, SharedString, Stateful};
use ningyo_core::{
    cv::Cv,
    store::TailoredRecord,
    tailor::{Requirements, TailoredCv, TailoredLine},
    Application, Store,
};

#[derive(Default)]
pub(super) struct CvsTab {
    records: Vec<TailoredRecord>,
    apps: Vec<Application>,
    selected: Option<i64>,
    error: Option<String>,
}

fn next_index(index: usize, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        None
    } else if forward {
        Some((index % len + 1) % len)
    } else {
        Some((index % len + len - 1) % len)
    }
}

pub(super) fn changed(profile: &Cv, line: &TailoredLine) -> bool {
    profile.bullet(line.source) != Some(line.text.as_str())
}

fn requirement_rows(requirements: &Requirements, cv: &TailoredCv) -> Vec<(String, bool)> {
    requirements
        .items
        .iter()
        .map(|item| {
            (
                item.clone(),
                cv.coverage
                    .iter()
                    .any(|c| c.requirement == *item && !c.sources.is_empty())
                    && !cv.gaps.contains(item),
            )
        })
        .collect()
}

impl CvsTab {
    pub fn load(store: &Store) -> Self {
        let mut tab = Self::default();
        tab.refresh(store);
        tab
    }
    pub fn refresh(&mut self, store: &Store) {
        match store
            .tailored_list()
            .and_then(|records| Ok((records, store.list()?)))
        {
            Ok((records, apps)) => {
                if !records
                    .iter()
                    .any(|r| Some(r.application_id) == self.selected)
                {
                    self.selected = records.first().map(|r| r.application_id);
                }
                self.records = records;
                self.apps = apps;
            }
            Err(_) => self.error = Some("Could not load CVs. Try reopening this tab.".into()),
        }
    }
    fn pick(&mut self, forward: bool) {
        let index = self
            .records
            .iter()
            .position(|r| Some(r.application_id) == self.selected)
            .unwrap_or(0);
        self.selected =
            next_index(index, self.records.len(), forward).map(|i| self.records[i].application_id);
        self.error = None;
    }
}

impl PopoverView {
    pub(super) fn cvs_section(&self, cx: &mut Context<Self>) -> Div {
        let working = self
            .signals
            .tailoring
            .as_ref()
            .is_some_and(|w| w.working.load(std::sync::atomic::Ordering::Relaxed));
        let Some(profile) = &self.profile.imported else {
            return empty(
                "Import your CV in Profile",
                "Your experience is the source of every tailored line.",
            );
        };
        let Some(index) = self
            .cvs
            .records
            .iter()
            .position(|r| Some(r.application_id) == self.cvs.selected)
        else {
            return empty(
                "Pip tailors a CV for each matched job",
                &self.cvs.error.clone().unwrap_or_else(|| {
                    if working {
                        "Tailoring…".into()
                    } else if !self.snap.running {
                        "Pip is paused".into()
                    } else {
                        self.store
                            .setting("tailoring_result")
                            .ok()
                            .flatten()
                            .unwrap_or_else(|| "Waiting for matched jobs".into())
                    }
                }),
            );
        };
        let record = &self.cvs.records[index];
        let title = self
            .cvs
            .apps
            .iter()
            .find(|a| a.id == record.application_id)
            .map(|a| format!("{} · {}", a.company, a.role))
            .unwrap_or_else(|| format!("Application {}", record.application_id));
        let path = record.pdf_path.clone();
        let mut preview = div()
            .id(("cv-preview", record.application_id as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(heading(profile.cv.name.clone()))
            .child(label(profile.cv.headline.clone()));
        for contact in &profile.cv.contact {
            preview = preview.child(label(contact.clone()).text_size(px(9.)));
        }
        if let Some(summary) = &record.cv.summary {
            preview = preview.child(preview_line(&profile.cv, summary, false));
        }
        for section in &record.cv.sections {
            if let Some(source) = profile.cv.sections.get(section.source) {
                preview = preview.child(
                    heading(ningyo_tailor::section_title(
                        &source.title,
                        record.cv.language,
                    ))
                    .mt(px(5.))
                    .text_size(px(11.)),
                );
                for entry in &section.entries {
                    if let Some(original) = source.entries.get(entry.source) {
                        if !original.heading.is_empty() {
                            preview = preview.child(
                                label(original.heading.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::TEXT)),
                            );
                        }
                        for line in &entry.bullets {
                            preview = preview.child(preview_line(
                                &profile.cv,
                                line,
                                !original.heading.is_empty(),
                            ));
                        }
                    }
                }
            }
        }
        let rows = requirement_rows(&record.requirements, &record.cv);
        let fallback = self
            .store
            .setting(&ningyo_tailor::fallback_key(record.application_id))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
        let sample = self
            .store
            .setting(crate::seed::SAMPLE_APPLICATION)
            .ok()
            .flatten()
            == Some(record.application_id.to_string());
        let engine = format!(
            "{}{}",
            if sample {
                "sample (seed)"
            } else {
                &record.engine
            },
            fallback.map(|s| format!(" · {s}")).unwrap_or_default()
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button("cv-prev", "‹").on_click(cx.listener(|this, _, _, cx| {
                            this.cvs.pick(false);
                            cx.notify();
                        })),
                    )
                    .child(
                        heading(title)
                            .flex_1()
                            .min_w_0()
                            .line_clamp(1)
                            .text_ellipsis(),
                    )
                    .child(label(format!(
                        "{} of {}",
                        index + 1,
                        self.cvs.records.len()
                    )))
                    .child(
                        button("cv-next", "›").on_click(cx.listener(|this, _, _, cx| {
                            this.cvs.pick(true);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(8.))
                    .child(
                        panel()
                            .w(px(206.))
                            .flex_none()
                            .child(heading("Job asks for"))
                            .child(
                                div()
                                    .id("cv-requirements")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .children(rows.iter().map(|(text, covered)| {
                                        div()
                                            .flex()
                                            .items_start()
                                            .gap(px(5.))
                                            .mb(px(5.))
                                            .child(
                                                label(if *covered { "✓" } else { "gap" })
                                                    .text_color(rgb(if *covered {
                                                        theme::GOOD
                                                    } else {
                                                        theme::ACCENT
                                                    }))
                                                    .when(!covered, |d| {
                                                        d.bg(rgb(theme::CHIP))
                                                            .rounded(px(3.))
                                                            .px(px(3.))
                                                    }),
                                            )
                                            .child(label(text.clone()).flex_1().min_w_0())
                                    }))
                                    .when(rows.is_empty(), |d| {
                                        d.child(label("No explicit requirements found"))
                                    }),
                            ),
                    )
                    .child(panel().flex_1().min_w_0().child(preview)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                label("Nothing invented — every line comes from your profile")
                                    .text_size(px(10.)),
                            )
                            .child(
                                label(self.cvs.error.clone().unwrap_or(engine))
                                    .text_size(px(9.))
                                    .line_clamp(2),
                            ),
                    )
                    .child(button("open-cv-pdf", "Open PDF").on_click(cx.listener(
                        move |this, _, _, cx| {
                            if !std::path::Path::new(&path).is_file() {
                                this.cvs.error = Some(
                                    "PDF is missing. It may have been moved or deleted.".into(),
                                );
                            } else if std::process::Command::new("/usr/bin/open")
                                .arg("--")
                                .arg(&path)
                                .spawn()
                                .is_err()
                            {
                                this.cvs.error = Some("Could not open PDF".into());
                            }
                            cx.notify();
                        },
                    ))),
            )
    }
}

fn preview_line(profile: &Cv, line: &TailoredLine, bullet: bool) -> Div {
    let is_changed = changed(profile, line);
    div()
        .flex()
        .gap(px(4.))
        .when(bullet, |d| d.child(label("•")))
        .child(
            label(line.text.clone())
                .flex_1()
                .min_w_0()
                .text_color(rgb(if is_changed {
                    theme::ACCENT
                } else {
                    theme::TEXT
                })),
        )
}

pub(super) fn panel() -> Div {
    super::pipeline::card()
        .flex()
        .flex_col()
        .min_h_0()
        .gap(px(5.))
}
pub(super) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
pub(super) fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.))
        .line_height(px(13.))
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}
pub(super) fn button(id: impl Into<ElementId>, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(8.))
        .h(px(22.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(rgb(theme::CHIP))
        .cursor_pointer()
        .hover(|d| d.opacity(0.8))
        .text_size(px(11.))
        .child(text)
}
fn empty(title: &str, subtitle: &str) -> Div {
    panel()
        .flex_1()
        .items_center()
        .justify_center()
        .child(heading(title.to_owned()))
        .child(label(subtitle.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ningyo_core::{
        cv::{parse_cv_text, BulletRef},
        tailor::{offline_tailor, Lang},
    };
    #[test]
    fn picker_wraps_and_handles_empty_or_stale_index() {
        assert_eq!(next_index(0, 0, false), None);
        assert_eq!(next_index(0, 1, true), Some(0));
        assert_eq!(next_index(0, 3, false), Some(2));
        assert_eq!(next_index(2, 3, true), Some(0));
        assert_eq!(next_index(9, 3, true), Some(1));
    }
    #[test]
    fn changed_lines_and_coverage_rows() {
        let cv = parse_cv_text("Sari\nEngineer\nSkills\nRust");
        let req = Requirements {
            language: Lang::En,
            items: vec!["Rust".into(), "Kubernetes".into()],
        };
        let tailored = offline_tailor(&cv, &req);
        let mut line = tailored.sections[0].entries[0].bullets[0].clone();
        assert!(!changed(&cv, &line));
        line.text.push('!');
        assert!(changed(&cv, &line));
        line.source = BulletRef {
            section: 999,
            entry: 0,
            bullet: 0,
        };
        assert!(changed(&cv, &line));
        assert_eq!(
            requirement_rows(&req, &tailored),
            vec![("Rust".into(), true), ("Kubernetes".into(), false)]
        );
        assert!(requirement_rows(
            &Requirements {
                language: Lang::En,
                items: vec![]
            },
            &tailored
        )
        .is_empty());
    }
}
