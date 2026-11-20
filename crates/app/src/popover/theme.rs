//! Colours from the design spec, as 0xRRGGBB.

use ningyo_core::Tone;

pub const ACCENT: u32 = 0xff9a3c;
pub const GOOD: u32 = 0x34d399;
pub const BAD: u32 = 0xf87171;
pub const BG: u32 = 0x050506;
pub const CARD: u32 = 0x101014;
pub const CHIP: u32 = 0x26262b;
pub const TEXT: u32 = 0xf4f4f5;
pub const MUTED: u32 = 0x9a9aa3;
pub const FAINT: u32 = 0x6b6b73;
pub const RUN_PILL: u32 = 0x14141a;
pub const STAT_TILE: u32 = 0x17171c;
pub const DIVIDER: u32 = 0x1a1a1f;
pub const RING_TRACK: u32 = 0x22222a;
pub const ON_ACCENT: u32 = 0x1a0f05;

/// Chip text colour for a tone.
pub fn tone_color(tone: Tone) -> u32 {
    match tone {
        Tone::Accent => ACCENT,
        Tone::Good => GOOD,
        Tone::Bad => BAD,
        Tone::Neutral => CHIP,
    }
}

/// Chip background for a tone (a dark tint of its colour, as in the mockup).
pub fn tone_bg(tone: Tone) -> u32 {
    match tone {
        Tone::Accent => 0x3a2410,
        Tone::Good => 0x14301f,
        Tone::Bad => 0x2a1515,
        Tone::Neutral => 0x22222a,
    }
}

/// Chip label colour: the tone colour, except neutral chips use light grey text.
pub fn tone_text(tone: Tone) -> u32 {
    match tone {
        Tone::Neutral => 0xd4d4d8,
        other => tone_color(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_colours_match_spec() {
        assert_eq!(tone_color(Tone::Accent), 0xff9a3c);
        assert_eq!(tone_color(Tone::Good), 0x34d399);
        assert_eq!(tone_color(Tone::Bad), 0xf87171);
        assert_eq!(tone_color(Tone::Neutral), 0x26262b);
    }
}
