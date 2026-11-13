//! The Needs you tab: the open question, its inline answer field, Send and Skip.

use super::needs_you::{banner_title, skip, submit_answer, AnswerError, Editing};
use super::snapshot::now_secs;
use super::{theme, PopoverView};
use crate::text_field::{self, apply_key, KeyOutcome};
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba, Context,
    Div, FontWeight, KeyDownEvent, PathBuilder, Stateful, Window,
};
use std::time::Instant;

/// Chars of the answer shown at once; fits the field beside Send and Skip.
const ANSWER_COLS: usize = 52;

impl PopoverView {
    /// The Needs you tab: the oldest open question with room to read it, the answer field, Send and Skip.
    pub(super) fn needs_you_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(item) = self.snap.needs.first.as_ref() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(rgb(theme::MUTED))
                .child("Nothing needs you right now.");
        };
        let (question, context) = banner_title(item);
        let more =
            (self.snap.needs.queued > 0).then(|| format!("+{} more", self.snap.needs.queued));
        let error = self.error.clone().map(|e| {
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::BAD))
                .child(e)
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(0xff9a3c80))
            .bg(linear_gradient(
                100.,
                linear_color_stop(rgb(0x3a2108), 0.),
                linear_color_stop(rgb(0x1d1308), 0.7),
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(tile())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(question),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(0xa8987f))
                                    .child(context),
                            ),
                    )
                    .children(more.map(|m| {
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(rgb(theme::ACCENT))
                            .child(m)
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(self.field(
                        item.question.key == "salary",
                        window,
                        cx,
                    )))
                    .child(
                        button("send", "Send", true)
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    )
                    .child(
                        button("skip", "Skip", false)
                            .on_click(cx.listener(|this, _, window, cx| this.skip(window, cx))),
                    ),
            )
            .children(error)
    }

    fn field(&self, rupiah: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.field_focus.is_focused(window);
        div()
            .id("answer")
            .track_focus(&self.field_focus)
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(9.))
            .py(px(5.))
            .overflow_hidden()
            .rounded(px(10.))
            .bg(rgb(0x000000))
            .border_1()
            .border_color(rgb(if focused { theme::ACCENT } else { 0x4a3a28 }))
            .text_size(px(13.))
            .when(rupiah, |f| {
                f.child(div().text_color(rgb(theme::MUTED)).child("Rp"))
            })
            .child(text_field::view(
                &self.draft,
                focused,
                "Answer",
                self.font.clone(),
                ANSWER_COLS,
                1,
            ))
            .on_click(cx.listener(|this, _, window, cx| this.start_editing(window, cx)))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if this.field_focus.is_focused(window) {
                    this.stop_editing(window);
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if let Some(editing) = this.signals.editing.get() {
                    this.signals.editing.set(Some(Editing {
                        last_key: Instant::now(),
                        ..editing
                    }));
                }
                let k = &e.keystroke;
                let shortcut = k.modifiers.platform || k.modifiers.control;
                match apply_key(&this.draft, &k.key, k.key_char.as_deref(), shortcut) {
                    KeyOutcome::Changed(next) => {
                        this.draft = next;
                        this.error = None;
                    }
                    KeyOutcome::Paste => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            this.draft = this.draft.paste(&text);
                            this.error = None;
                        }
                    }
                    KeyOutcome::Submit => this.send(window, cx),
                    KeyOutcome::Cancel => this.stop_editing(window),
                    KeyOutcome::Ignore => return,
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
        let now = Instant::now();
        self.signals.editing.set(Some(Editing {
            started: now,
            last_key: now,
        }));
        dev_log!("field focused");
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, window: &mut Window) {
        if self.field_focus.is_focused(window) {
            window.blur();
        }
        self.signals.editing.set(None);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.snap.needs.first.clone() else {
            return;
        };
        match submit_answer(&self.store, &item, &self.draft.text, now_secs()) {
            Ok(()) => {
                dev_log!("answer saved for {}", item.app_id);
                self.done(window);
            }
            Err(AnswerError::Empty) => self.error = Some(AnswerError::Empty.to_string().into()),
            Err(e) => {
                self.refresh_if_stale(&e);
                eprintln!("needs you: cannot save answer for {}: {e}", item.app_id);
                self.error = Some(format!("Could not save: {e}").into());
            }
        }
        cx.notify();
    }

    fn skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.snap.needs.first.clone() else {
            return;
        };
        match skip(&self.store, &item, now_secs()) {
            Ok(()) => {
                dev_log!("skipped {}", item.app_id);
                self.done(window);
            }
            Err(e) => {
                self.refresh_if_stale(&e);
                eprintln!("needs you: cannot skip {}: {e}", item.app_id);
                self.error = Some(format!("Could not skip: {e}").into());
            }
        }
        cx.notify();
    }

    /// A question that is no longer open means this banner is stale: reload now, not in 5 s.
    fn refresh_if_stale(&self, e: &AnswerError) {
        if matches!(e, AnswerError::NotWaiting) {
            self.signals.refresh.set(true);
        }
    }

    /// Clears the field and asks the shell to reload the store, tray icon and this view.
    fn done(&mut self, window: &mut Window) {
        self.draft = self.draft.with_text("");
        self.error = None;
        self.stop_editing(window);
        self.signals.refresh.set(true);
    }
}

fn button(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded_full()
        .text_size(px(12.))
        .when(primary, |b| {
            b.bg(rgb(theme::ACCENT))
                .text_color(rgb(theme::ON_ACCENT))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!primary, |b| {
            b.bg(rgb(theme::CHIP))
                .text_color(rgb(0xe4e4e7))
                .font_weight(FontWeight::MEDIUM)
        })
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
            let points: Vec<_> = GLYPH
                .iter()
                .map(|&(x, y)| point(left + px(x * scale), top + px(y * scale)))
                .collect();
            let mut path = PathBuilder::fill();
            path.add_polygon(&points, true);
            match path.build() {
                Ok(p) => window.paint_path(p, rgb(theme::ON_ACCENT)),
                Err(e) => eprintln!("needs you: cannot draw glyph: {e}"),
            }
        },
    )
    .size_full();
    div()
        .size(px(28.))
        .flex_none()
        .rounded(px(9.))
        .bg(rgb(theme::ACCENT))
        .child(glyph)
}
