use super::needs_you::{edit, Edit, Editing};
use super::pipeline::card;
use super::rules_form::{BoardForm, Filters};
use super::{theme, PopoverView};
use gpui::{
    div, prelude::*, px, rgb, ClipboardItem, Context, Div, ElementId, FontWeight, KeyDownEvent,
    Length, SharedString, Stateful, Window,
};
use ningyo_core::{Source, Store, Watch, WorkMode};
use std::time::Instant;

type Feedback = Result<&'static str, &'static str>;

#[derive(Default)]
pub(super) struct RulesTab {
    filters: Option<Filters>,
    boards: Option<Vec<Watch>>,
    board_form: Option<BoardForm>,
    filter_feedback: Option<Feedback>,
    board_feedback: Option<Feedback>,
    field: Option<Field>,
    select_all: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Roles,
    Locations,
    Skipped,
    Amount,
    Currency,
    AbroadAmount,
    AbroadCurrency,
    Name,
    Slug,
}

impl Field {
    fn prompt(self) -> (&'static str, &'static str) {
        match self {
            Self::Roles => ("Role keywords", "Any role"),
            Self::Locations => ("Locations", "Any location"),
            Self::Skipped => ("Skip companies", "None"),
            Self::Amount => ("Min salary in Indonesia (per month)", "Amount"),
            Self::Currency => ("Currency", "e.g. IDR"),
            Self::AbroadAmount => ("Min salary outside Indonesia (per year)", "Amount"),
            Self::AbroadCurrency => ("Abroad currency", "e.g. USD"),
            Self::Name => ("Company name", "e.g. Acme"),
            Self::Slug => ("Board slug (last part of the URL)", "e.g. acme"),
        }
    }

    fn text(self, tab: &mut RulesTab) -> Option<&mut String> {
        match self {
            Self::Roles => Some(&mut tab.filters.as_mut()?.roles),
            Self::Locations => Some(&mut tab.filters.as_mut()?.locations),
            Self::Skipped => Some(&mut tab.filters.as_mut()?.skipped),
            Self::Amount => Some(&mut tab.filters.as_mut()?.amount),
            Self::Currency => Some(&mut tab.filters.as_mut()?.currency),
            Self::AbroadAmount => Some(&mut tab.filters.as_mut()?.abroad_amount),
            Self::AbroadCurrency => Some(&mut tab.filters.as_mut()?.abroad_currency),
            Self::Name => Some(&mut tab.board_form.as_mut()?.name),
            Self::Slug => Some(&mut tab.board_form.as_mut()?.token),
        }
    }

    fn is_board(self) -> bool {
        matches!(self, Self::Name | Self::Slug)
    }
}

impl RulesTab {
    pub(super) fn load(&mut self, store: &Store) {
        if self.filters.is_none() {
            self.filters = store.rules().ok().map(Filters::from);
        }
        self.boards = store.watch_list().ok();
    }

    pub(super) fn end_edit(&mut self) {
        self.field = None;
        self.select_all = false;
    }
}

impl PopoverView {
    pub(super) fn rules_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(self.discovery_status(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(10.))
                    .child(self.filters_card(window, cx))
                    .child(self.boards_card(window, cx)),
            )
    }

    fn discovery_status(&self, cx: &mut Context<Self>) -> Div {
        if !self.store.rules().is_ok_and(|rules| rules.has_filter()) {
            return row()
                .h(px(21.))
                .flex_none()
                .child(muted("Not checking: set a job filter first"));
        }
        let checking = self
            .signals
            .discovery
            .as_ref()
            .is_some_and(|w| w.checking.load(std::sync::atomic::Ordering::Relaxed));
        let result = self.store.setting(crate::discovery::RESULT).ok().flatten();
        let values: Vec<u64> = result
            .as_deref()
            .unwrap_or("")
            .split(',')
            .filter_map(|s| s.parse().ok())
            .collect();
        let (text, errors) = match values.as_slice() {
            [finished, new, matched, errors] => (
                format!(
                    "Checked {} · {new} new, {matched} matched",
                    crate::discovery::elapsed_label(
                        (super::snapshot::now_secs().max(0) as u64).saturating_sub(*finished)
                    )
                ),
                *errors,
            ),
            _ => ("Not checked yet".into(), 0),
        };
        row()
            .flex_none()
            .child(muted(if checking { "Checking…".into() } else { text }))
            .when(errors > 0 && !checking, |r| {
                r.child(muted(format!("{errors} companies failed")).text_color(rgb(theme::BAD)))
            })
            .child(
                button("check-now", "Check now", false).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(worker) = &this.signals.discovery {
                        worker.wake(true);
                    }
                    cx.notify();
                })),
            )
    }

    fn filters_card(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let panel = settings_card()
            .p(px(7.))
            .gap(px(2.))
            .w(px(370.))
            .flex_none();
        let Some(form) = &self.rules.filters else {
            return panel
                .child(heading("Job filters"))
                .child(self.rules_retry("Could not load filters.", cx));
        };
        let mode = right_column(labeled("Work mode")).child(
            row().gap(px(3.)).children(
                [
                    (WorkMode::Any, "Any"),
                    (WorkMode::Remote, "Remote"),
                    (WorkMode::Onsite, "On-site"),
                    (WorkMode::Hybrid, "Hybrid"),
                ]
                .into_iter()
                .map(|(mode, label)| {
                    button(("mode", mode as usize), label, mode == form.mode).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(form) = &mut this.rules.filters {
                                form.mode = mode;
                                this.rules.filter_feedback = None;
                                cx.notify();
                            }
                        },
                    ))
                }),
            ),
        );
        panel
            .child(row().justify_between().child(heading("Job filters")).child(
                if self.rules.filter_feedback.is_some() {
                    feedback(self.rules.filter_feedback)
                } else {
                    muted("Separate list items with ;")
                },
            ))
            .child(
                row()
                    .child(self.rule_field(Field::Roles, &form.roles, window, cx))
                    .child(right_column(self.rule_field(
                        Field::Locations,
                        &form.locations,
                        window,
                        cx,
                    ))),
            )
            .child(
                row()
                    .child(self.rule_field(Field::Skipped, &form.skipped, window, cx))
                    .child(mode),
            )
            .child(self.salary_row(false, form, window, cx))
            .child(self.salary_row(true, form, window, cx))
            .child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .gap(px(3.))
                            .child(muted("Show first:"))
                            .child(
                                button("prefer-remote", "Remote", form.prefer_remote).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(form) = &mut this.rules.filters {
                                            form.prefer_remote = !form.prefer_remote;
                                            this.rules.filter_feedback = None;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                button("prefer-relocation", "Relocation", form.prefer_relocation)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(form) = &mut this.rules.filters {
                                            form.prefer_relocation = !form.prefer_relocation;
                                            this.rules.filter_feedback = None;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(button("save-filters", "Save filters", true).on_click(
                        cx.listener(|this, _, window, cx| this.save_filters(window, cx)),
                    )),
            )
    }

    fn salary_row(
        &self,
        abroad: bool,
        form: &Filters,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (amount_field, currency_field, amount, currency) = if abroad {
            (
                Field::AbroadAmount,
                Field::AbroadCurrency,
                &form.abroad_amount,
                &form.abroad_currency,
            )
        } else {
            (Field::Amount, Field::Currency, &form.amount, &form.currency)
        };
        row()
            .gap(px(4.))
            .child(muted(amount_field.prompt().0).flex_1())
            .child(
                self.rule_field(amount_field, amount, window, cx)
                    .flex_none()
                    .flex_basis(px(78.))
                    .w(px(78.)),
            )
            .child(
                self.rule_field(currency_field, currency, window, cx)
                    .flex_none()
                    .flex_basis(px(44.))
                    .w(px(44.)),
            )
    }

    fn boards_card(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let panel = settings_card().flex_1().min_w_0();
        let heading = heading("Company watch list");
        let Some(boards) = &self.rules.boards else {
            return panel
                .child(heading)
                .child(self.rules_retry("Could not load company boards.", cx));
        };

        if let Some(form) = &self.rules.board_form {
            return panel
                .child(row().justify_between().child(heading).child(
                    button("cancel-board", "Cancel", false).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.stop_editing(window);
                            this.rules.board_form = None;
                            this.rules.board_feedback = None;
                            cx.notify();
                        },
                    )),
                ))
                .child(
                    row().gap(px(4.)).children(
                        [(Source::Greenhouse, "Greenhouse"), (Source::Lever, "Lever")]
                            .into_iter()
                            .map(|(source, label)| {
                                button(("source", source as usize), label, source == form.source)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(form) = &mut this.rules.board_form {
                                            form.source = source;
                                            this.rules.board_feedback = None;
                                            cx.notify();
                                        }
                                    }))
                            }),
                    ),
                )
                .child(
                    self.rule_field(Field::Name, &form.name, window, cx)
                        .flex_none()
                        .flex_basis(Length::Auto),
                )
                .child(
                    self.rule_field(Field::Slug, &form.token, window, cx)
                        .flex_none()
                        .flex_basis(Length::Auto),
                )
                .child(
                    row()
                        .justify_between()
                        .child(feedback(self.rules.board_feedback))
                        .child(button("add-board", "Add board", true).on_click(
                            cx.listener(|this, _, window, cx| this.add_board(window, cx)),
                        )),
                );
        }

        panel
            .child(row().justify_between().child(heading).child(
                button("new-board", "+ Board", false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.stop_editing(window);
                        this.rules.board_form = Some(BoardForm::default());
                        this.rules.board_feedback = None;
                        cx.notify();
                    },
                )),
            ))
            .child(
                div()
                    .id("company-boards")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(boards.is_empty(), |list| {
                        list.py(px(8.))
                            .child(muted("No boards yet. Add a Greenhouse or Lever board."))
                    })
                    .children(boards.iter().map(|watch| self.board_row(watch, cx))),
            )
            .when(self.rules.board_feedback.is_some(), |panel| {
                panel.child(
                    feedback(self.rules.board_feedback)
                        .flex_none()
                        .flex_basis(Length::Auto),
                )
            })
    }

    fn board_row(&self, watch: &Watch, cx: &mut Context<Self>) -> Div {
        let source = watch.source;
        let token = watch.token.clone();
        let id = SharedString::from(format!("remove-{}-{token}", source.as_str()));
        let source_name = match source {
            Source::Greenhouse => "Greenhouse",
            Source::Lever => "Lever",
        };
        row()
            .border_b_1()
            .border_color(rgb(theme::DIVIDER))
            .py(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .line_clamp(1)
                            .text_ellipsis()
                            .text_size(px(12.))
                            .child(watch.name.clone()),
                    )
                    .child(
                        muted(format!("{source_name} · {token}"))
                            .text_ellipsis()
                            .line_clamp(1),
                    ),
            )
            .child(
                button(id, "Remove", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.rules.board_feedback =
                        Some(match this.store.remove_watch(source, &token) {
                            Ok(()) => {
                                if let Some(worker) = &this.signals.discovery {
                                    worker.wake(false);
                                }
                                if let Some(boards) = &mut this.rules.boards {
                                    boards.retain(|watch| {
                                        watch.source != source || watch.token != token
                                    });
                                }
                                Ok("Board removed")
                            }
                            Err(_) => Err("Could not remove board. Try again."),
                        });
                    cx.notify();
                })),
            )
    }

    fn rules_retry(&self, message: &'static str, cx: &mut Context<Self>) -> Div {
        row()
            .child(muted(message))
            .child(
                button(message, "Retry", false).on_click(cx.listener(|this, _, _, cx| {
                    this.rules.load(&this.store);
                    cx.notify();
                })),
            )
    }

    fn save_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window);
        if let Some(form) = &mut self.rules.filters {
            self.rules.filter_feedback = Some(form.save(&self.store).map(|()| {
                self.signals.refresh.set(true);
                if let Some(worker) = &self.signals.discovery {
                    worker.wake(true);
                }
                "Filters saved"
            }));
        }
        cx.notify();
    }

    fn add_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window);
        if let Some(form) = &self.rules.board_form {
            self.rules.board_feedback = Some(match self.store.watch_list() {
                Ok(mut boards) => match form.add(&self.store, &boards) {
                    Ok(watch) => {
                        if let Some(worker) = &self.signals.discovery {
                            worker.wake(true);
                        }
                        boards.push(watch);
                        self.rules.boards = Some(boards);
                        self.rules.board_form = None;
                        Ok("Board added")
                    }
                    Err(message) => Err(message),
                },
                Err(_) => Err("Could not read existing boards. Try again."),
            });
        }
        cx.notify();
    }

    fn rule_field(
        &self,
        field: Field,
        value: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (label, placeholder) = field.prompt();
        let nonempty = !value.is_empty();
        let focused = self.rules.field == Some(field)
            && self.signals.editing.get().is_some()
            && self.field_focus.is_focused(window);
        let selected = focused && self.rules.select_all;
        let input = div()
            .id(label)
            .h(px(if field.is_board() { 21. } else { 18. }))
            .min_w_0()
            .flex()
            .items_center()
            .px(px(6.))
            .rounded(px(5.))
            .bg(rgb(theme::BG))
            .border_1()
            .border_color(rgb(if focused { theme::ACCENT } else { theme::CHIP }))
            .cursor_text()
            .text_size(px(11.))
            .overflow_hidden()
            .whitespace_nowrap()
            .when(self.rules.field == Some(field), |input| {
                input.track_focus(&self.field_focus)
            })
            .when(focused && !selected && !value.is_empty(), |input| {
                input.justify_end()
            })
            .child(
                div()
                    .flex_none()
                    .when(!focused, |text| {
                        text.flex_shrink().min_w_0().text_ellipsis().line_clamp(1)
                    })
                    .when(value.is_empty(), |text| text.text_color(rgb(theme::FAINT)))
                    .when(selected, |text| {
                        text.bg(rgb(theme::ACCENT))
                            .text_color(rgb(theme::ON_ACCENT))
                    })
                    .child(if value.is_empty() && !focused {
                        placeholder.to_owned()
                    } else {
                        value.to_owned()
                    }),
            )
            .when(focused && !selected, |input| {
                input.child(
                    div()
                        .w(px(1.))
                        .h(px(12.))
                        .flex_none()
                        .bg(rgb(theme::ACCENT)),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.rules.select_all = nonempty && this.rules.field != Some(field);
                this.rules.field = Some(field);
                this.start_editing(window, cx);
            }))
            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                if this.rules.field == Some(field) {
                    this.stop_editing(window);
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, event, window, cx| {
                this.edit_rule_field(field, event, window, cx);
            }));
        if matches!(
            field,
            Field::Amount | Field::Currency | Field::AbroadAmount | Field::AbroadCurrency
        ) {
            div().flex().flex_col().flex_1().min_w_0().child(input)
        } else {
            labeled(label).child(input)
        }
    }

    fn edit_rule_field(
        &mut self,
        field: Field,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = self.signals.editing.get() else {
            return;
        };
        if self.rules.field != Some(field) {
            return;
        }
        let key = &event.keystroke;
        let mut selected = self.rules.select_all;
        let Some(text) = field.text(&mut self.rules) else {
            return;
        };
        let existing = if selected { "" } else { text.as_str() };
        let next = if key.modifiers.platform {
            match key.key.as_str() {
                "a" => {
                    selected = true;
                    None
                }
                "c" | "x" if selected => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    (key.key == "x").then(String::new)
                }
                "v" => cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .map(|value| {
                        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                        format!("{existing}{value}")
                    }),
                _ => return,
            }
        } else {
            match edit(
                existing,
                &key.key,
                key.key_char.as_deref(),
                key.modifiers.control,
            ) {
                Edit::Text(value) => Some(value),
                Edit::Send | Edit::Cancel => {
                    self.stop_editing(window);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                Edit::Ignore => return,
            }
        };
        if let Some(next) = next {
            *text = next;
            selected = false;
            if field.is_board() {
                self.rules.board_feedback = None;
            } else {
                self.rules.filter_feedback = None;
            }
        }
        self.rules.select_all = selected;
        self.signals.editing.set(Some(Editing {
            last_key: Instant::now(),
            ..editing
        }));
        cx.stop_propagation();
        cx.notify();
    }
}

fn settings_card() -> Div {
    card().flex().flex_col().gap(px(5.))
}

fn row() -> Div {
    div().flex().items_center().gap(px(7.))
}

fn right_column(col: Div) -> Div {
    col.flex_none().flex_basis(px(174.))
}

fn heading(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(theme::MUTED))
        .text_size(px(10.))
        .line_height(px(12.))
        .child(text.into())
}

fn labeled(label: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(muted(label))
}

fn feedback(value: Option<Feedback>) -> Div {
    div().flex_1().min_w_0().children(value.map(|status| {
        let (message, color) = match status {
            Ok(message) => (message, theme::GOOD),
            Err(message) => (message, theme::BAD),
        };
        muted(message).text_color(rgb(color))
    }))
}

fn button(id: impl Into<ElementId>, label: &'static str, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(21.))
        .flex()
        .items_center()
        .px(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .bg(rgb(if selected { theme::ACCENT } else { theme::CHIP }))
        .text_color(rgb(if selected {
            theme::ON_ACCENT
        } else {
            theme::TEXT
        }))
        .hover(|button| button.opacity(0.84))
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}
