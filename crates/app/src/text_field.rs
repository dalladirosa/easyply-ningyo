//! A reusable single- or multi-line text edit: pure, immutable key handling. Views paint it
//! themselves (`single_line_window` picks the visible slice).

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

/// The `cols`-char slice of a single line that ends at the caret (or starts at 0 when the
/// caret fits), with the caret's column inside it.
pub fn single_line_window(text: &str, cursor: usize, cols: usize) -> (String, usize) {
    let start = cursor.saturating_sub(cols);
    let shown = text.chars().skip(start).take(cols).collect();
    (shown, cursor - start)
}

#[cfg(test)]
mod tests;
