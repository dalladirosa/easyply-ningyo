//! A reusable text field: edit logic (pure, immutable) plus a GPUI render helper.

use crate::popover::theme;
use gpui::{div, prelude::*, px, rgb, Div, SharedString};

const ROW_HEIGHT: f32 = 18.;

#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    pub text: String,
    /// Caret position as a char index (0..=char count).
    pub cursor: usize,
    pub multiline: bool,
    pub max_chars: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeyOutcome {
    Changed(TextEdit),
    Submit,
    Cancel,
    Paste,
    Ignore,
}

impl TextEdit {
    pub fn new(multiline: bool, max_chars: usize) -> TextEdit {
        TextEdit {
            text: String::new(),
            cursor: 0,
            multiline,
            max_chars,
        }
    }

    /// Same settings with `text` (cut to `max_chars`) and the caret at its end.
    pub fn with_text(&self, text: &str) -> TextEdit {
        let text: String = text.chars().take(self.max_chars).collect();
        TextEdit {
            cursor: text.chars().count(),
            text,
            ..self.clone()
        }
    }

    /// Inserts `s` at the caret. Newlines are normalised to `\n` (spaces when single-line)
    /// and the insert is cut so the text never exceeds `max_chars`.
    pub fn paste(&self, s: &str) -> TextEdit {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let room = self.max_chars.saturating_sub(self.text.chars().count());
        let inserted: Vec<char> = s
            .chars()
            .filter_map(|c| match c {
                '\n' if self.multiline => Some('\n'),
                '\n' | '\t' => Some(' '),
                c if c.is_control() => None,
                c => Some(c),
            })
            .take(room)
            .collect();
        let mut chars: Vec<char> = self.text.chars().collect();
        let at = self.cursor.min(chars.len());
        let cursor = at + inserted.len();
        chars.splice(at..at, inserted);
        TextEdit {
            text: chars.into_iter().collect(),
            cursor,
            ..self.clone()
        }
    }

    fn with_cursor(&self, cursor: usize) -> TextEdit {
        TextEdit {
            cursor,
            ..self.clone()
        }
    }

    fn backspace(&self) -> TextEdit {
        let Some(at) = self.cursor.checked_sub(1) else {
            return self.clone();
        };
        let mut chars: Vec<char> = self.text.chars().collect();
        if at < chars.len() {
            chars.remove(at);
        }
        TextEdit {
            text: chars.into_iter().collect(),
            cursor: at,
            ..self.clone()
        }
    }

    /// Char index of the start of the line holding the caret.
    fn line_start(&self) -> usize {
        let before: Vec<char> = self.text.chars().take(self.cursor).collect();
        before.iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
    }

    /// Char index of the end of the line holding the caret.
    fn line_end(&self) -> usize {
        let rest = self.text.chars().skip(self.cursor);
        self.cursor + rest.take_while(|&c| c != '\n').count()
    }
}

/// What a key press does. `cmd` is true while cmd or ctrl is held.
pub fn apply_key(edit: &TextEdit, key: &str, key_char: Option<&str>, cmd: bool) -> KeyOutcome {
    let len = edit.text.chars().count();
    match (key, key_char) {
        ("enter", _) if edit.multiline && !cmd => KeyOutcome::Changed(edit.paste("\n")),
        ("enter", _) => KeyOutcome::Submit,
        ("escape", _) => KeyOutcome::Cancel,
        ("v", _) if cmd => KeyOutcome::Paste,
        ("backspace", _) => KeyOutcome::Changed(edit.backspace()),
        ("left", _) => KeyOutcome::Changed(edit.with_cursor(edit.cursor.saturating_sub(1))),
        ("right", _) => KeyOutcome::Changed(edit.with_cursor((edit.cursor + 1).min(len))),
        ("home", _) => KeyOutcome::Changed(edit.with_cursor(edit.line_start())),
        ("end", _) => KeyOutcome::Changed(edit.with_cursor(edit.line_end())),
        (_, Some(c)) if !cmd && !c.chars().any(char::is_control) => {
            KeyOutcome::Changed(edit.paste(c))
        }
        _ => KeyOutcome::Ignore,
    }
}

fn caret() -> Div {
    div()
        .w(px(2.))
        .h(px(14.))
        .flex_none()
        .bg(rgb(theme::ACCENT))
}

fn row(line: &str, caret_at: Option<usize>) -> Div {
    let base = div()
        .h(px(ROW_HEIGHT))
        .flex()
        .items_center()
        .whitespace_nowrap();
    match caret_at {
        Some(i) => {
            let before: String = line.chars().take(i).collect();
            let after: String = line.chars().skip(i).collect();
            base.child(before).child(caret()).child(after)
        }
        None => base.child(line.to_string()),
    }
}

/// Splits `text` into visual rows of at most `cols` chars and maps the char `cursor` to
/// (row, col). Each `\n` line is cut after its last space within `cols`, else hard at `cols`.
pub fn visual_rows(text: &str, cursor: usize, cols: usize) -> (Vec<String>, usize, usize) {
    let cols = cols.max(1);
    let mut rows: Vec<String> = Vec::new();
    let mut caret = (0, 0);
    let mut offset = 0;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut pos = 0;
        loop {
            let rest = chars.len() - pos;
            let take = if rest <= cols {
                rest
            } else {
                let window = &chars[pos..pos + cols];
                window
                    .iter()
                    .rposition(|&c| c == ' ')
                    .map_or(cols, |i| i + 1)
            };
            let start = offset + pos;
            let last = pos + take == chars.len();
            if cursor >= start && (cursor < start + take || (last && cursor == start + take)) {
                caret = (rows.len(), cursor - start);
            }
            rows.push(chars[pos..pos + take].iter().collect());
            pos += take;
            if last {
                break;
            }
        }
        offset += chars.len() + 1;
    }
    (rows, caret.0, caret.1)
}

/// The `cols`-char slice of a single line that ends at the caret (or starts at 0 when the
/// caret fits), with the caret's column inside it.
pub fn single_line_window(text: &str, cursor: usize, cols: usize) -> (String, usize) {
    let start = cursor.saturating_sub(cols);
    let shown = text.chars().skip(start).take(cols).collect();
    (shown, cursor - start)
}

/// Draws the text with a caret at `cursor` when `focused`. Multi-line fields soft-wrap at
/// `cols` chars and show `max_rows` visual rows, the last ones up to the caret's row.
/// Single-line fields show a `cols`-char window that follows the caret.
pub fn view(
    edit: &TextEdit,
    focused: bool,
    placeholder: &str,
    font: SharedString,
    cols: usize,
    max_rows: usize,
) -> Div {
    let base = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .font_family(font)
        .text_color(rgb(theme::TEXT));
    if edit.text.is_empty() && !focused {
        return base.child(
            div()
                .h(px(ROW_HEIGHT))
                .flex()
                .items_center()
                .text_color(rgb(theme::FAINT))
                .child(placeholder.to_string()),
        );
    }
    if !edit.multiline {
        let (shown, col) = single_line_window(&edit.text, edit.cursor, cols);
        return base.child(row(&shown, focused.then_some(col)));
    }
    let (rows, caret_row, caret_col) = visual_rows(&edit.text, edit.cursor, cols);
    let first = (caret_row + 1).saturating_sub(max_rows);
    let shown = rows.iter().enumerate().skip(first).take(max_rows);
    shown.fold(base, |d, (i, line)| {
        d.child(row(line, (focused && i == caret_row).then_some(caret_col)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, cursor: usize, multiline: bool) -> TextEdit {
        TextEdit {
            cursor,
            ..TextEdit::new(multiline, 200).with_text(text)
        }
    }

    fn changed(o: KeyOutcome) -> TextEdit {
        match o {
            KeyOutcome::Changed(e) => e,
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn insert_at_cursor() {
        let e = changed(apply_key(&at("ac", 1, false), "b", Some("b"), false));
        assert_eq!((e.text.as_str(), e.cursor), ("abc", 2));
    }

    #[test]
    fn backspace_at_start_is_noop() {
        let e = at("ab", 0, false);
        assert_eq!(changed(apply_key(&e, "backspace", None, false)), e);
        let e = changed(apply_key(&at("ab", 2, false), "backspace", None, false));
        assert_eq!((e.text.as_str(), e.cursor), ("a", 1));
    }

    #[test]
    fn left_right_clamp() {
        let e = at("ab", 0, false);
        assert_eq!(changed(apply_key(&e, "left", None, false)).cursor, 0);
        let e = at("ab", 2, false);
        assert_eq!(changed(apply_key(&e, "right", None, false)).cursor, 2);
        assert_eq!(changed(apply_key(&e, "left", None, false)).cursor, 1);
    }

    #[test]
    fn home_end_work_per_line() {
        let e = at("ab\ncde\nf", 5, true);
        assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 3);
        assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 6);
        let e = at("ab\ncde", 1, true);
        assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 0);
        assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 2);
    }

    #[test]
    fn enter_inserts_newline_when_multiline() {
        let e = changed(apply_key(&at("ab", 1, true), "enter", Some("\n"), false));
        assert_eq!((e.text.as_str(), e.cursor), ("a\nb", 2));
        assert_eq!(
            apply_key(&at("ab", 1, false), "enter", Some("\n"), false),
            KeyOutcome::Submit
        );
    }

    #[test]
    fn cmd_enter_submits_multiline() {
        assert_eq!(
            apply_key(&at("ab", 1, true), "enter", Some("\n"), true),
            KeyOutcome::Submit
        );
    }

    #[test]
    fn paste_normalises_newlines() {
        let multi = at("ab", 1, true).paste("x\r\ny\rz");
        assert_eq!((multi.text.as_str(), multi.cursor), ("ax\ny\nzb", 6));
        let single = at("ab", 1, false).paste("x\r\ny\nz");
        assert_eq!(single.text, "ax y zb");
    }

    #[test]
    fn max_chars_is_respected() {
        let e = TextEdit::new(false, 3).with_text("abcdef");
        assert_eq!(e.text, "abc");
        let e = changed(apply_key(&e, "d", Some("d"), false));
        assert_eq!(e.text, "abc");
        let e = TextEdit::new(false, 4).with_text("ab").paste("cdefg");
        assert_eq!((e.text.as_str(), e.cursor), ("abcd", 4));
    }

    #[test]
    fn non_ascii_cursor_moves_by_char() {
        let e = TextEdit::new(false, 200).with_text("Café");
        let e = changed(apply_key(&e, "left", None, false));
        let e = changed(apply_key(&e, "backspace", None, false));
        assert_eq!((e.text.as_str(), e.cursor), ("Caé", 2));
    }

    #[test]
    fn other_keys_and_shortcuts() {
        let e = at("ab", 1, false);
        assert_eq!(apply_key(&e, "escape", None, false), KeyOutcome::Cancel);
        assert_eq!(apply_key(&e, "v", Some("v"), true), KeyOutcome::Paste);
        assert_eq!(apply_key(&e, "a", Some("a"), true), KeyOutcome::Ignore);
        assert_eq!(apply_key(&e, "tab", Some("\t"), false), KeyOutcome::Ignore);
    }

    #[test]
    fn visual_rows_wraps_long_line_at_space() {
        let (rows, r, c) = visual_rows("aaa bbb ccc", 11, 8);
        assert_eq!(rows, ["aaa bbb ", "ccc"]);
        assert_eq!((r, c), (1, 3));
    }

    #[test]
    fn visual_rows_hard_breaks_long_word() {
        let (rows, _, _) = visual_rows("abcdefghij", 0, 4);
        assert_eq!(rows, ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn caret_maps_to_wrapped_row_and_col() {
        // "aaa bbb " | "ccc": cursor 8 is the start of row 1, cursor 7 the end of row 0's text.
        let (_, r, c) = visual_rows("aaa bbb ccc", 8, 8);
        assert_eq!((r, c), (1, 0));
        let (_, r, c) = visual_rows("aaa bbb ccc", 7, 8);
        assert_eq!((r, c), (0, 7));
        let (_, r, c) = visual_rows("ab\ncd efgh", 8, 4);
        assert_eq!((r, c), (2, 2));
    }

    #[test]
    fn caret_at_end_of_line_with_newline() {
        let (rows, r, c) = visual_rows("ab\ncd", 2, 10);
        assert_eq!(rows, ["ab", "cd"]);
        assert_eq!((r, c), (0, 2));
        let (rows, r, c) = visual_rows("ab\n", 3, 10);
        assert_eq!(rows, ["ab", ""]);
        assert_eq!((r, c), (1, 0));
    }

    #[test]
    fn single_line_window_follows_caret() {
        assert_eq!(single_line_window("abc", 3, 10), ("abc".into(), 3));
        assert_eq!(single_line_window("abcdefghij", 10, 4), ("ghij".into(), 4));
        assert_eq!(single_line_window("abcdefghij", 2, 4), ("abcd".into(), 2));
    }

    #[test]
    fn visual_rows_multibyte_safe() {
        let (rows, r, c) = visual_rows("Café au lait", 12, 5);
        assert_eq!(rows, ["Café ", "au ", "lait"]);
        assert_eq!((r, c), (2, 4));
        let (rows, r, c) = visual_rows("データ分析です", 7, 3);
        assert_eq!(rows, ["データ", "分析で", "す"]);
        assert_eq!((r, c), (2, 1));
    }

    #[test]
    fn paste_drops_control_chars() {
        let e = at("ab", 1, true).paste("x\ty\u{7}z\u{1b}\n");
        assert_eq!(e.text, "ax yz\nb");
        assert_eq!(at("", 0, false).paste("a\tb\u{0}").text, "a b");
    }

    #[test]
    fn paste_in_middle_of_non_ascii() {
        let e = at("Café日本", 4, false).paste("éü");
        assert_eq!((e.text.as_str(), e.cursor), ("Cafééü日本", 6));
    }

    #[test]
    fn home_end_on_non_ascii() {
        let e = at("日本\nCafé", 7, true);
        assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 3);
        assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 7);
        let e = at("日本\nCafé", 1, true);
        assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 2);
    }

    #[test]
    fn max_chars_caps_enter_newline() {
        let e = TextEdit::new(true, 2).with_text("ab");
        let e = changed(apply_key(&e, "enter", Some("\n"), false));
        assert_eq!(e.text, "ab");
    }
}
