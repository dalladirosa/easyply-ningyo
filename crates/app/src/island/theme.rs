//! Career Island palette, as 0xRRGGBB. The island dark theme from the design spec.

pub const BG: u32 = 0x0b0b0f;
pub const SURFACE: u32 = 0x17171c;
pub const RAISED: u32 = 0x202027;
pub const ACCENT: u32 = 0x8b7cf6;
pub const SUCCESS: u32 = 0x34c77b;
pub const WARNING: u32 = 0xf5a524;
pub const ERROR: u32 = 0xf2555a;
pub const TEXT: u32 = 0xf4f4f6;
pub const MUTED: u32 = 0xa1a1aa;

/// Hairline between rows and around badges.
pub const DIVIDER: u32 = 0x26262e;
/// Text on accent-coloured fills.
pub const ON_ACCENT: u32 = 0x12101f;

/// Badge text for a kind; backgrounds are the same colour at ~20% opacity (built inline).
#[allow(dead_code)] // M4-M6 chips use these semantic names.
pub mod badge {
    pub const AI: u32 = super::ACCENT;
    pub const VERIFIED: u32 = super::SUCCESS;
    pub const SAVED: u32 = super::MUTED;
    pub const WARN: u32 = super::WARNING;
}
