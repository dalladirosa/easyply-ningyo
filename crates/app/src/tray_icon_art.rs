//! Menu bar icon art, as designed in pen.dev ("Work Cat Trigger"): the WorkCat mark
//! (`brand/workcat.svg`) and a status dot whose colour is the state, without the design's pill.
//! Coloured, not a template image: a light and a dark menu bar each get their own palette
//! ("10 — Solar Sand" and "01 — Obsidian Frost" in the design).

use crate::island::title::TrayVisual;
use std::f32::consts::TAU;

/// Icon size in design points; the cat sits at (0, 3), the dot centre at (20.96, 11.5).
/// The 3 pt above and below keep the cat at menu bar glyph size once macOS caps the height.
const W: f32 = 22.96;
const H: f32 = 23.0;
const CAT: &str = r##"<path d="M.836 .005c.083 .036 .336 .204 .421 .26l.776 .503 2.857 1.859c1.889-.525 3.298-.515 5.179-.003 .373-.217 .889-.576 1.263-.819 .925-.608 1.855-1.209 2.787-1.805 .017 1.316 .005 2.665 .004 3.984l-.002 .99c-.001 .108-.007 .532 .016 .612 .069 .246 .281 .576 .38 .832 .165 .427 .277 .82 .356 1.268 .266 1.521-.086 3.086-.978 4.347-1.182 1.67-2.79 2.346-4.722 2.674-.029-.267-.084-.586-.129-.853 .882-.14 1.603-.323 2.402-.766 1.192-.65 2.076-1.75 2.456-3.054 .435-1.53 .115-2.815-.639-4.161 .016-.304 .004-.696 .004-1.005l.001-1.78c.003-.497 .001-.995-.006-1.492-.259 .136-.776 .492-1.04 .663l-2.027 1.315c-2.161-.629-3.239-.647-5.434 0-1.025-.647-2.036-1.343-3.062-1.984l-.002 4.293c-.384 .67-.625 1.193-.758 1.973-.218 1.302 .091 2.638 .86 3.712 1.022 1.434 2.446 2.005 4.112 2.286-.048 .274-.087 .575-.128 .852-1.563-.267-2.886-.718-4.048-1.879-1.549-1.533-2.118-3.8-1.474-5.882 .115-.385 .271-.761 .463-1.114 .161-.295 .114-.63 .114-.964v-1.147l-.002-3.715z" fill="#111827"/><path transform="translate(2.405 6.0968)" d="M5.747 0l4.396 .001v2.781c-.007 .957-.527 .969-1.298 .958l-1.594 .002c-.399 0-.97 .077-1.268-.215-.097-.097-.167-.218-.202-.352-.056-.214-.035-1.322-.035-1.606-.449-.002-.898-.003-1.347 0 .003 .391 .006 .782 .007 1.173 .002 .289-.019 .564-.237 .777-.244 .239-.506 .224-.821 .223-.193 0-.388 0-.582 0l-1.875-.001c-.419-.004-.79-.147-.859-.621-.05-.349-.026-.758-.026-1.115-.002-.668 0-1.336 .005-2.004h4.39c.005 .274 0 .558-.001 .833l1.348 .005-.001-.839z" fill="#111827"/><path transform="translate(3.145 6.8346)" d="M0 .004c.973-.006 1.947-.005 2.92 .001l-.002 2.257c-.961 .014-1.949 .003-2.913 .003l-.005-2.261z" fill="#e5e7eb"/><path transform="translate(8.8898 6.8293)" d="M.003 .009c.951-.02 1.96-.002 2.916 0l-.003 2.257c-.949 .02-1.957 .004-2.911 .002-.01-.748-.003-1.509-.002-2.259z" fill="#e5e7eb"/><path transform="translate(6.6371 13.9157)" d="M0 0l1.684 .001c-.154 .291-.311 .629-.458 .927 .142 .398 .287 .932 .421 1.349-.128 .125-.257 .258-.384 .386-.138 .142-.278 .282-.419 .421l-.808-.809c.144-.449 .285-.899 .423-1.349-.156-.302-.308-.621-.459-.926z" fill="#111827"/>"##;

/// Cat ink, cat eyes, idle dot.
const LIGHT_BAR: [&str; 3] = ["#111827", "#e5e7eb", "#0D9488"];
const DARK_BAR: [&str; 3] = ["#F8FAFC", "#1F232C", "#10B981"];
const ORANGE: &str = "#EA580C";
const GREEN: &str = "#16A34A";
const RED: &str = "#E11D48";
const DOT_R: f32 = 2.0;
/// Animated states breathe the dot over this many 100 ms frames.
const PULSE_STEPS: u32 = 12;

/// The icon at `height_px` tall for a light or `dark` menu bar: straight-alpha RGBA and its
/// width in pixels.
pub fn render_icon(state: TrayVisual, height_px: u32, frame: u32, dark: bool) -> (Vec<u8>, u32) {
    use resvg::{tiny_skia, usvg};
    let [ink, eye, idle] = if dark { DARK_BAR } else { LIGHT_BAR };
    let cat = CAT.replace("#111827", ink).replace("#e5e7eb", eye);
    let (fill, pulses) = match state {
        TrayVisual::Idle => (idle, false),
        TrayVisual::Working => (ORANGE, true),
        TrayVisual::NeedsYou(n) => (RED, n > 0),
        TrayVisual::Good => (GREEN, false),
        TrayVisual::Error => (RED, false),
    };
    let phase = (frame % PULSE_STEPS) as f32 / PULSE_STEPS as f32 * TAU;
    let r = if pulses {
        DOT_R + 0.6 * phase.cos()
    } else {
        DOT_R
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><g transform="translate(0 3)">{cat}</g><circle cx="20.96" cy="11.5" r="{r}" fill="{fill}"/></svg>"##
    );
    let scale = height_px as f32 / H;
    let width_px = (W * scale).round() as u32;
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())
        .expect("the icon SVG is built from constants");
    let mut pixmap = tiny_skia::Pixmap::new(width_px, height_px).expect("non-zero icon size");
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    (rgba, width_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [TrayVisual; 5] = [
        TrayVisual::Idle,
        TrayVisual::Working,
        TrayVisual::NeedsYou(2),
        TrayVisual::Good,
        TrayVisual::Error,
    ];

    fn px(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    /// The dot centre at 46 px tall (2x).
    fn dot(state: TrayVisual, frame: u32) -> [u8; 4] {
        let (buf, w) = render_icon(state, 46, frame, false);
        px(&buf, w, 42, 23)
    }

    #[test]
    fn every_state_is_the_cat_without_background() {
        for state in ALL {
            let (buf, w) = render_icon(state, 46, 0, false);
            assert_eq!((w, buf.len()), (46, 46 * 46 * 4), "{state:?}");
            for (x, y) in [(0, 0), (w - 1, 0), (0, 45), (w - 1, 45), (33, 23)] {
                assert_eq!(px(&buf, w, x, y)[3], 0, "{state:?} background ({x},{y})");
            }
            assert!(
                buf.chunks(4).any(|p| p[..3] == [17, 24, 39] && p[3] == 255),
                "{state:?} has no cat ink"
            );
        }
    }

    #[test]
    fn dot_colour_follows_state() {
        let [r, g, b, a] = dot(TrayVisual::Idle, 0);
        assert!(g > r && b > r && a > 200, "idle teal {:?}", [r, g, b, a]);
        let [r, g, b, _] = dot(TrayVisual::Working, 0);
        assert!(
            r > 200 && g < 120 && b < 40,
            "working orange {:?}",
            [r, g, b]
        );
        let [r, g, b, _] = dot(TrayVisual::NeedsYou(2), 0);
        assert!(r > 200 && g < 60 && b > 50, "needs-you red {:?}", [r, g, b]);
        let [r, g, b, _] = dot(TrayVisual::Good, 0);
        assert!(g > r && g > b, "good green {:?}", [r, g, b]);
        assert_eq!(dot(TrayVisual::Error, 0), dot(TrayVisual::NeedsYou(0), 0));
    }

    #[test]
    fn only_busy_states_animate() {
        let frames = |s| {
            (
                render_icon(s, 46, 0, false).0,
                render_icon(s, 46, 6, false).0,
            )
        };
        for state in [TrayVisual::Working, TrayVisual::NeedsYou(1)] {
            let (a, b) = frames(state);
            assert_ne!(a, b, "{state:?}");
        }
        for state in [
            TrayVisual::Idle,
            TrayVisual::Good,
            TrayVisual::Error,
            TrayVisual::NeedsYou(0),
        ] {
            let (a, b) = frames(state);
            assert_eq!(a, b, "{state:?}");
        }
    }

    #[test]
    fn dark_bar_gets_the_light_cat() {
        let (buf, w) = render_icon(TrayVisual::Idle, 46, 0, true);
        assert!(
            buf.chunks(4)
                .any(|p| p[..3] == [248, 250, 252] && p[3] == 255),
            "no light cat ink"
        );
        assert!(
            !buf.chunks(4).any(|p| p[..3] == [17, 24, 39]),
            "dark ink left over"
        );
        let dot = px(&buf, w, 42, 23);
        assert!(dot[1] > dot[0] && dot[1] > dot[2], "idle green {dot:?}");
    }
}
