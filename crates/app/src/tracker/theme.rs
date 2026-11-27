//! "Solar Sand": the tracker window's palette and type, from the WorkCat design.

use super::model::Tone;
use gpui::{rgba, Rgba};

/// Main workspace and raised cards.
pub const SURFACE: u32 = 0xfffbf2;
pub const SIDEBAR: u32 = 0xf7efe0;
/// Inspector and table header.
pub const PANEL: u32 = 0xfaf3e6;
/// Inactive chips and the view switch track.
pub const CHIP: u32 = 0xf4ebd9;
pub const INK: u32 = 0x2c221e;
pub const INK_2: u32 = 0x6b564c;
pub const INK_3: u32 = 0x9c8478;
/// Body copy on the Career Memory page: story paragraphs after the first, facts.
pub const INK_BODY: u32 = 0x443731;
pub const ACCENT: u32 = 0xea580c;
pub const INDIGO: u32 = 0x4f46e5;
pub const AMBER: u32 = 0xd97706;
pub const TEAL: u32 = 0x0d9488;
/// Teal text on teal tints.
pub const TEAL_INK: u32 = 0x0f766e;
pub const RED: u32 = 0xdc2626;

pub const SANS: &str = crate::island::ISLAND_FONT;
pub const MONO: &str = crate::island::MONO_FONT;

/// `color` (0xRRGGBB) at `alpha`.
pub fn tint(color: u32, alpha: u8) -> Rgba {
    rgba(color << 8 | alpha as u32)
}

/// Ink at `alpha`: hairlines, empty dots and heat cells.
pub fn ink(alpha: u8) -> Rgba {
    tint(INK, alpha)
}

pub fn tone(t: Tone) -> u32 {
    match t {
        Tone::Muted => INK_3,
        Tone::Indigo => INDIGO,
        Tone::Amber => AMBER,
        Tone::Orange => ACCENT,
        Tone::Teal => TEAL,
        Tone::Red => RED,
    }
}

/// Text on a `tone` tint; teal darkens for contrast.
pub fn tone_text(t: Tone) -> u32 {
    match t {
        Tone::Teal => TEAL_INK,
        t => tone(t),
    }
}
