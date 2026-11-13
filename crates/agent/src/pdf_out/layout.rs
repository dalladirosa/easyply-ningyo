//! Text measuring and wrapping by the embedded font's glyph advances.

use ttf_parser::Face;

pub struct Measure<'a> {
    face: Face<'a>,
}

impl<'a> Measure<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        Face::parse(bytes, 0).ok().map(|face| Self { face })
    }

    /// True when every non-space character has a glyph; the PDF writer silently drops the rest.
    pub fn covers(&self, text: &str) -> bool {
        text.chars()
            .all(|c| c.is_whitespace() || self.face.glyph_index(c).is_some())
    }

    /// Width in points of `text` at `size` pt. Callers check `covers` first; a char without a
    /// glyph here would only be measured as glyph 0, never drawn.
    fn width(&self, text: &str, size: f32) -> f32 {
        let units = f32::from(self.face.units_per_em());
        text.chars().map(|c| self.advance(c)).sum::<f32>() / units * size
    }

    fn advance(&self, c: char) -> f32 {
        let glyph = self.face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
        f32::from(self.face.glyph_hor_advance(glyph).unwrap_or(0))
    }

    /// Greedy word wrap into lines no wider than `max` pt. A word wider than `max` is broken
    /// by characters.
    pub fn wrap(&self, text: &str, size: f32, max: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let joined = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if self.width(&joined, size) <= max {
                current = joined;
                continue;
            }
            // An overlong word starts on the current line, so a lone bullet is not stranded.
            if self.width(word, size) > max {
                current = self.break_word(&joined, size, max, &mut lines);
                continue;
            }
            lines.push(std::mem::replace(&mut current, word.to_string()));
        }
        if !current.is_empty() || lines.is_empty() {
            lines.push(current);
        }
        lines
    }

    /// Pushes full-width pieces of `word` onto `lines`; returns the remainder that fits.
    fn break_word(&self, word: &str, size: f32, max: f32, lines: &mut Vec<String>) -> String {
        let mut piece = String::new();
        for c in word.chars() {
            let mut next = piece.clone();
            next.push(c);
            if !piece.is_empty() && self.width(&next, size) > max {
                lines.push(std::mem::take(&mut piece));
            }
            piece.push(c);
        }
        piece
    }
}
