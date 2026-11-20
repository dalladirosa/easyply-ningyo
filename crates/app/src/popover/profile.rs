use super::{
    cvs::{button, heading, label, panel},
    needs_you::{edit, Edit, Editing},
    snapshot::now_secs,
    theme, PopoverView,
};
use gpui::{
    div, prelude::*, px, rgb, ClipboardItem, Context, Div, KeyDownEvent, PathPromptOptions, Window,
};
use ningyo_core::{store::Profile, Store};
use ningyo_tailor::{Claude, Model};
use std::time::Instant;

#[derive(Default)]
pub(super) struct ProfileTab {
    pub imported: Option<Profile>,
    pub editing: bool,
    draft: String,
    selected: bool,
    has_key: bool,
    model: String,
    error: Option<String>,
    importing: bool,
}

pub(super) fn status_text(has_key: bool, model: &str) -> String {
    if has_key {
        format!("Claude key saved — tailoring with {model}")
    } else {
        "No key — offline tailoring (reorders your own lines only)".into()
    }
}

fn counts(profile: &Profile) -> (usize, usize) {
    let roles = profile
        .cv
        .sections
        .iter()
        .filter(|s| {
            matches!(
                s.title.to_lowercase().as_str(),
                "experience" | "work experience" | "pengalaman" | "pengalaman kerja"
            )
        })
        .flat_map(|s| &s.entries)
        .filter(|e| !e.heading.is_empty())
        .count();
    let bullets = profile
        .cv
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .map(|e| e.bullets.len())
        .sum();
    (roles, bullets)
}

fn import_date(timestamp: i64) -> String {
    unsafe {
        let time = timestamp as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() {
            return "unknown date".into();
        }
        format!(
            "{:04}-{:02}-{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        )
    }
}

impl ProfileTab {
    pub fn load(store: &Store) -> Self {
        let mut tab = Self::default();
        tab.reload_cv(store);
        tab.reload_key(store);
        tab
    }
    pub fn reload_cv(&mut self, store: &Store) {
        match store.profile() {
            Ok(profile) => self.imported = profile,
            Err(_) => self.error = Some("Could not load your profile".into()),
        }
    }
    fn reload_key(&mut self, store: &Store) {
        match crate::credentials::key() {
            Ok(key) => self.has_key = key.is_some(),
            Err(error) => self.error = Some(error),
        }
        match Claude::from_store(store, String::new()) {
            Ok(model) => self.model = model.name(),
            Err(_) => self.error = Some("Could not read model setting".into()),
        }
    }
}

impl PopoverView {
    pub(super) fn profile_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut summary = panel().flex_1().min_w_0().child(heading("Your source CV"));
        if let Some(profile) = &self.profile.imported {
            let (roles, bullets) = counts(profile);
            summary = summary
                .child(heading(profile.cv.name.clone()))
                .child(label(profile.cv.headline.clone()).line_clamp(2))
                .child(label(format!("{roles} roles · {bullets} bullets")))
                .child(
                    label(format!(
                        "{} · Imported {}",
                        profile.source_name,
                        import_date(profile.imported_at)
                    ))
                    .text_size(px(9.))
                    .line_clamp(2),
                );
        } else {
            summary = summary.child(label("Import your CV to get started. Pip uses only your own experience — never invented claims."));
        }
        summary = summary
            .child(
                label(format!(
                    "{} saved answers",
                    self.store.answer_count().unwrap_or(0)
                ))
                .text_size(px(9.)),
            )
            .child(div().flex_1())
            .child(
                button(
                    "import-cv",
                    if self.profile.importing {
                        "Importing…"
                    } else {
                        "Import CV…"
                    },
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.import_profile(window, cx);
                })),
            );
        let focused = self.profile.editing && self.field_focus.is_focused(window);
        let input = div()
            .id("claude-key")
            .h(px(25.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(7.))
            .rounded(px(5.))
            .bg(rgb(theme::BG))
            .border_1()
            .border_color(rgb(if focused { theme::ACCENT } else { theme::CHIP }))
            .cursor_text()
            .text_size(px(12.))
            .track_focus(&self.field_focus)
            .child(if self.profile.draft.is_empty() {
                if self.profile.has_key {
                    "•••"
                } else {
                    "Paste Claude API key"
                }
            } else {
                "•••"
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.profile.editing = true;
                this.profile.selected = !this.profile.draft.is_empty();
                this.start_editing(window, cx);
            }))
            .on_key_down(cx.listener(|this, event, window, cx| this.edit_key(event, window, cx)));
        let key_card = panel()
            .flex_1()
            .min_w_0()
            .child(heading("Claude API key"))
            .child(label("Stored securely in your macOS Keychain").text_size(px(9.)))
            .child(input)
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(button("save-claude-key", "Save key").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.stop_editing(window);
                            match crate::credentials::save(&this.profile.draft) {
                                Ok(()) => {
                                    this.profile.draft.clear();
                                    this.profile.error = None;
                                    this.profile.reload_key(&this.store);
                                    if let Some(worker) = &this.signals.tailoring {
                                        worker.wake(true);
                                    }
                                }
                                Err(error) => this.profile.error = Some(error),
                            }
                            cx.notify();
                        },
                    )))
                    .child(
                        button("remove-claude-key", "Remove key").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.stop_editing(window);
                                match crate::credentials::remove() {
                                    Ok(()) => {
                                        this.profile.draft.clear();
                                        this.profile.error = None;
                                        this.profile.reload_key(&this.store);
                                        if let Some(worker) = &this.signals.tailoring {
                                            worker.wake(true);
                                        }
                                    }
                                    Err(error) => this.profile.error = Some(error),
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(label(status_text(
                self.profile.has_key,
                &self.profile.model,
            )))
            .when(crate::credentials::env_key().is_some(), |d| {
                d.child(
                    label("ANTHROPIC_API_KEY overrides the saved key")
                        .text_size(px(9.))
                        .text_color(rgb(theme::ACCENT)),
                )
            })
            .children(self.profile.error.as_ref().map(|error| {
                label(error.clone())
                    .text_color(rgb(theme::BAD))
                    .text_size(px(9.))
            }));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(px(10.))
            .child(summary)
            .child(key_card)
    }

    fn import_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profile.importing {
            return;
        }
        self.stop_editing(window);
        window.activate_window();
        self.profile.importing = true;
        self.profile.error = None;
        self.signals.modal.set(true);
        let signals = self.signals.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import CV (txt, md, pdf, docx, rtf, doc)".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        Some(
                            cx.background_executor()
                                .spawn(async move { ningyo_tailor::import_cv(&path) })
                                .await,
                        )
                    } else {
                        None
                    }
                }
                Ok(Ok(None)) => None,
                _ => Some(Err("Could not open the file picker".into())),
            };
            signals.modal.set(false);
            let _ = this.update(cx, |this, cx| {
                this.profile.importing = false;
                if let Some(result) = result {
                    let saved = result.and_then(|(cv, source_name)| {
                        this.store
                            .set_profile(&Profile {
                                cv,
                                source_name,
                                imported_at: now_secs(),
                            })
                            .map_err(|e| e.to_string())
                    });
                    match saved {
                        Ok(()) => {
                            this.profile.reload_cv(&this.store);
                            this.signals.refresh.set(true);
                            if let Some(worker) = &this.signals.tailoring {
                                worker.wake(true);
                            }
                        }
                        Err(error) => this.profile.error = Some(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.profile.editing {
            return;
        }
        let Some(editing) = self.signals.editing.get() else {
            return;
        };
        let key = &event.keystroke;
        let existing = if self.profile.selected {
            ""
        } else {
            &self.profile.draft
        };
        let next = if key.modifiers.platform {
            match key.key.as_str() {
                "a" => {
                    self.profile.selected = true;
                    None
                }
                "v" => cx
                    .read_from_clipboard()
                    .and_then(|item: ClipboardItem| item.text())
                    .map(|text| format!("{existing}{}", text.trim())),
                _ => return,
            }
        } else {
            match edit(
                existing,
                &key.key,
                key.key_char.as_deref(),
                key.modifiers.control,
            ) {
                Edit::Text(text) => Some(text),
                Edit::Cancel | Edit::Send => {
                    self.stop_editing(window);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                Edit::Ignore => return,
            }
        };
        if let Some(text) = next {
            self.profile.draft = text;
            self.profile.selected = false;
        }
        self.signals.editing.set(Some(Editing {
            last_key: Instant::now(),
            ..editing
        }));
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_counts_and_status() {
        assert_eq!(
            status_text(false, "ignored"),
            "No key — offline tailoring (reorders your own lines only)"
        );
        assert_eq!(
            status_text(true, "model"),
            "Claude key saved — tailoring with model"
        );
        let profile = Profile {
            cv: ningyo_core::cv::parse_cv_text(
                "Sari\nEngineer\nExperience\nEngineer, Contoh\n- Built Rust\nSkills\nRust",
            ),
            source_name: "cv.md".into(),
            imported_at: 0,
        };
        assert_eq!(counts(&profile), (1, 2));
        let empty = Profile {
            cv: Default::default(),
            ..profile
        };
        assert_eq!(counts(&empty), (0, 0));
    }
}
