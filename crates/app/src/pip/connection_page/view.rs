//! Drawing of the Connection page.

use super::{ConnectionPage, Field, FIELD_COLS};
use crate::popover::theme;
use crate::text_field;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, KeyDownEvent, Stateful, Window};

fn label(text: &'static str) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::FAINT))
        .child(text)
}

fn boxed(id: &'static str, focused: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .px(px(10.))
        .py(px(7.))
        .overflow_hidden()
        .rounded(px(10.))
        .bg(rgb(0x000000))
        .border_1()
        .border_color(rgb(if focused { theme::ACCENT } else { theme::CHIP }))
        .text_size(px(13.))
}

fn button(id: &'static str, text: &'static str, primary: bool) -> Stateful<Div> {
    let (bg, fg) = if primary {
        (theme::ACCENT, theme::ON_ACCENT)
    } else {
        (theme::CHIP, 0xd4d4d8)
    };
    div()
        .id(id)
        .flex_none()
        .px(px(14.))
        .py(px(6.))
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

impl ConnectionPage {
    fn text_box(
        &self,
        id: &'static str,
        field: Field,
        placeholder: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (edit, handle) = match field {
            Field::Url => (&self.url, &self.url_focus),
            Field::Model => (&self.model, &self.model_focus),
        };
        let focused = handle.is_focused(window);
        let target = handle.clone();
        boxed(id, focused)
            .track_focus(handle)
            .child(text_field::view(
                edit,
                focused,
                placeholder,
                self.font.clone(),
                FIELD_COLS,
                1,
            ))
            .on_click(cx.listener(move |_, _, window, _| window.focus(&target)))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                this.type_into(field, e, window, cx)
            }))
    }

    fn key_box(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let focused = self.key_focus.is_focused(window);
        let (text, colour) = match self.key_saved {
            Some(true) => ("Key saved", theme::GOOD),
            Some(false) => ("No key", theme::MUTED),
            None => ("Checking\u{2026}", theme::MUTED),
        };
        let hint = if focused {
            "Press \u{2318}V to paste your key"
        } else {
            "Click here, then paste your key"
        };
        let target = self.key_focus.clone();
        boxed("key", focused)
            .track_focus(&self.key_focus)
            .gap(px(10.))
            .child(div().text_color(rgb(colour)).child(text))
            .child(
                div()
                    .flex_1()
                    .text_right()
                    .text_color(rgb(theme::FAINT))
                    .child(hint),
            )
            .on_click(cx.listener(move |_, _, window, _| window.focus(&target)))
            .on_key_down(
                cx.listener(|this, e: &KeyDownEvent, window, cx| this.key_pressed(e, window, cx)),
            )
    }
}

impl Render for ConnectionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let login = self.auth_json.then(|| {
            div()
                .mt(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(12.))
                .child(div().flex_1().text_color(rgb(theme::MUTED)).child(
                    "Found a Command Code login on this Mac. The button reads ~/.commandcode/auth.json and keeps the key in the Keychain.",
                ))
                .child(
                    button("use-login", "Use key from Command Code", false)
                        .on_click(cx.listener(|this, _, _, cx| this.use_command_code_key(cx))),
                )
        });
        let remove = (self.key_saved == Some(true)).then(|| {
            button("remove-key", "Remove key", false)
                .on_click(cx.listener(|this, _, _, cx| this.remove_key(cx)))
        });
        let test_label = if self.busy {
            "Working\u{2026}"
        } else {
            "Test connection"
        };
        let status = self.status.clone().map(|(good, text)| {
            div()
                .flex_1()
                .text_size(px(12.5))
                .text_color(rgb(if good { theme::GOOD } else { theme::BAD }))
                .child(text)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(
                div()
                    .bg(rgb(theme::CARD))
                    .rounded(px(16.))
                    .p(px(16.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Command Code"))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(12.))
                            .text_color(rgb(theme::MUTED))
                            .child("Uses your subscription through its Provider API."),
                    )
                    .children(login),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().flex_1().flex().flex_col().gap(px(5.)).child(label("MODEL")).child(
                        self.text_box("model", Field::Model, "Model name", window, cx),
                    ))
                    .child(div().flex_1().flex().flex_col().gap(px(5.)).child(label("API ADDRESS")).child(
                        self.text_box("url", Field::Url, "https://", window, cx),
                    )),
            )
            .child(div().flex().flex_col().gap(px(5.)).child(label("KEY")).child(self.key_box(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        button("test", test_label, true)
                            .on_click(cx.listener(|this, _, _, cx| this.test_clicked(cx))),
                    )
                    .child(
                        button("save", "Save", false)
                            .on_click(cx.listener(|this, _, _, cx| this.save_clicked(cx))),
                    )
                    .children(remove)
                    .children(status),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child("Your CV is sent to this provider to be read and tailored. Pip never logs its contents."),
            )
    }
}
