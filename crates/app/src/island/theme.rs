//! Career Island palette, as 0xRRGGBB: the light "Solar Sand" theme from the pen.dev design.

pub const BG: u32 = 0xfffbf2;
pub const SURFACE: u32 = 0xfbf7ee;
pub const RAISED: u32 = 0xf2ede5;
pub const ACCENT: u32 = 0xea580c;
pub const SUCCESS: u32 = 0x0d9488;
pub const WARNING: u32 = 0xd97706;
pub const ERROR: u32 = 0xdc2626;
pub const TEXT: u32 = 0x2c221e;
/// Row labels: between `TEXT` and `MUTED`.
pub const SECONDARY: u32 = 0x6b564c;
pub const MUTED: u32 = 0x9c8478;

/// Hairline between rows and around badges.
pub const DIVIDER: u32 = 0xf0ece3;
/// The card's outline.
pub const BORDER: u32 = 0xe9e5dc;
/// Text on accent-coloured fills.
pub const ON_ACCENT: u32 = 0xffffff;

/// Funnel stage and goal colours.
pub const INDIGO: u32 = 0x4f46e5;
pub const TEAL_INK: u32 = 0x0f766e;

/// Quick Log inputs at rest: a sand fill inside a faint ink outline (0xRRGGBBAA).
pub const FIELD: u32 = 0xf6efe0;
pub const FIELD_LINE: u32 = 0x2c221e18;
/// Quick Log's header/footer rules, shortcut keycaps and footer wash (0xRRGGBBAA).
pub const HAIRLINE: u32 = 0x2c221e12;
pub const KEYCAP: u32 = 0x2c221e0c;
pub const FOOTER_WASH: u32 = 0x2c221e06;
/// The ↵ hint on the dark Save button.
pub const CTA_HINT: u32 = 0xe6cfaf;

/// Badge text for a kind; backgrounds are the same colour at ~20% opacity (built inline).
#[allow(dead_code)] // M4-M6 chips use these semantic names.
pub mod badge {
    pub const AI: u32 = super::ACCENT;
    pub const VERIFIED: u32 = super::SUCCESS;
    pub const SAVED: u32 = super::MUTED;
    pub const WARN: u32 = super::WARNING;
}
