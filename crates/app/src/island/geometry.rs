//! Where the panel goes: which screen holds the tray icon, and where on it the window's
//! top-left origin lands. Pure except `screens()`, which reads AppKit once per call.

use crate::hover::Zone;

/// Panel content sizes in points; the window is always `WINDOW`-sized and transparent, the
/// visible rounded rect animates between them.
pub const COMPACT: (f32, f32) = (306.0, 388.0);
/// Quick Log card, including the compensation and work arrangement controls.
pub const LOG: (f32, f32) = (348.0, 644.0);
/// The transparent window: LOG is the largest card in both directions.
pub const WINDOW: (f32, f32) = LOG;

const GAP: f32 = 6.0;
const EDGE: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// Top-centre of the panel under the icon (default).
    #[default]
    Icon,
    /// Centre of the screen, below the notch when there is one.
    TopCenter,
    /// 8 pt from the right edge.
    TopRight,
}

/// One display in points, top-left origin; mirrors the AppKit query.
#[derive(Clone, Copy, Debug)]
pub struct ScreenInfo {
    /// `visibleFrame` (excludes menu bar and dock), top-left origin.
    pub visible: Zone,
    /// Full frame; used to find which screen the icon is on.
    pub frame: Zone,
    /// `safeAreaInsets.top` — the notch/menu-bar cut on this display (0 when none).
    pub notch_top: f32,
    /// `backingScaleFactor` — physical pixels per point (2.0 on Retina).

#[allow(dead_code)] // M6's per-screen pixel scaling consults this.
    pub scale: f32,
    /// True for the primary display.
    pub main: bool,
}

/// The screen whose frame contains the icon's centre; falls back to the main screen.
pub fn screen_of<'a>(screens: &'a [ScreenInfo], icon: Option<&Zone>) -> Option<&'a ScreenInfo> {
    if let Some(icon) = icon {
        let centre = ((icon.x0 + icon.x1) / 2.0, (icon.y0 + icon.y1) / 2.0);
        if let Some(s) = screens.iter().find(|s| s.frame.contains(centre)) {
            return Some(s);
        }
    }
    screens.iter().find(|s| s.main).or_else(|| screens.first())
}

/// Top-left origin for a `width`×`height` panel given the icon rect and the placement setting.
/// `icon = None` (never hovered, hidden behind the notch) behaves as `TopCenter` on main.
pub fn origin(
    screens: &[ScreenInfo],
    icon: Option<&Zone>,
    placement: Placement,
    size: (f32, f32),
) -> Option<(f32, f32)> {
    let screen = screen_of(screens, icon)?;
    let v = &screen.visible;
    let (w, h) = size;
    let (x, y) = match (placement, icon) {
        (Placement::Icon, Some(icon)) => {
            let centre = (icon.x0 + icon.x1) / 2.0;
            (
                (centre - w / 2.0).clamp(v.x0 + EDGE, (v.x1 - w - EDGE).max(v.x0 + EDGE)),
                v.y0 + GAP,
            )
        }
        (Placement::Icon, None) | (Placement::TopCenter, _) => {
            let top = v.y0 + screen.notch_top.max(0.0) + GAP;
            ((v.x0 + v.x1 - w) / 2.0, top)
        }
        (Placement::TopRight, _) => (v.x1 - w - EDGE, v.y0 + GAP),
    };
    // Keep the whole panel on its screen's visible frame.
    let x = x.clamp(v.x0 + EDGE, (v.x1 - w - EDGE).max(v.x0 + EDGE));
    let y = y.clamp(v.y0, (v.y1 - h).max(v.y0));
    Some((x, y))
}

/// The panel's on-screen zone (points) for hover/hide logic.
pub fn zone(origin: (f32, f32), size: (f32, f32)) -> Zone {
    Zone {
        x0: origin.0,
        y0: origin.1,
        x1: origin.0 + size.0,
        y1: origin.1 + size.1,
    }
}

#[cfg(target_os = "macos")]
pub mod appkit {
    //! Reads `NSScreen` geometry once per open; the only impure part of this module.

    use super::{ScreenInfo, Zone};
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use objc2_foundation::NSRect;

    fn zone(r: NSRect) -> Zone {
        Zone {
            x0: r.origin.x as f32,
            y0: r.origin.y as f32,
            x1: (r.origin.x + r.size.width) as f32,
            y1: (r.origin.y + r.size.height) as f32,
        }
    }

    /// All screens in top-left-origin points. `visibleFrame` is bottom-left, so it is flipped
    /// against each screen's full frame: top_in_points = frame.height - (visible.y + visible.h).
    pub fn screens() -> Vec<ScreenInfo> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let mut main: Option<Zone> = None;
        let mut out = Vec::new();
        for screen in NSScreen::screens(mtm).iter() {
            let frame = screen.frame();
            let visible = screen.visibleFrame();
            let f = zone(frame);
            let v_raw = zone(visible);
            let v = Zone {
                x0: v_raw.x0,
                y0: f.y1 - v_raw.y1, // bottom-left → top-left
                x1: v_raw.x1,
                y1: f.y1 - v_raw.y0,
            };
            let safe = screen.safeAreaInsets();
            let scale = screen.backingScaleFactor() as f32;
            out.push(ScreenInfo {
                visible: v,
                frame: f,
                notch_top: safe.top as f32,
                scale: if scale > 0.0 { scale } else { 1.0 },
                main: main.is_none(),
            });
            main = Some(f);
        }
        // `main` above marks the first screen; NSScreen.mainScreen is the focused one, not the
        // primary — with a status bar the first screen is the one the icon lives on.
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any panel size; the expectations below are worked out for this one.
    const PANEL: (f32, f32) = (640.0, 420.0);

    fn screen(x: f32, w: f32, h: f32, menubar: f32, notch: f32, main: bool) -> ScreenInfo {
        ScreenInfo {
            frame: Zone { x0: x, y0: 0.0, x1: x + w, y1: h },
            visible: Zone { x0: x, y0: menubar, x1: x + w, y1: h },
            notch_top: notch,
            scale: 2.0,
            main,
        }
    }

    fn icon(cx: f32) -> Zone {
        Zone { x0: cx - 18.0, y0: 0.0, x1: cx + 18.0, y1: 33.0 }
    }

    #[test]
    fn notched_built_in_screen() {
        // MacBookPro18,3: 1512x982, menu bar 37 pt, notch eats ~37.
        let s = vec![screen(0.0, 1512.0, 982.0, 37.0, 37.0, true)];
        let at = icon(1300.0);
        let (x, y) = origin(&s, Some(&at), Placement::Icon, PANEL).unwrap();
        // Icon-centred would overflow the right edge; the panel clamps flush inside.
        assert_eq!(x, 1512.0 - 640.0 - 8.0);
        assert_eq!(y, 43.0); // 37 + 6 gap, below the menu bar
        let (x, y) = origin(&s, Some(&at), Placement::TopCenter, PANEL).unwrap();
        assert_eq!((x, y), (436.0, 80.0)); // (1512-640)/2, 37+37+6
        let (x, y) = origin(&s, Some(&at), Placement::TopRight, PANEL).unwrap();
        assert_eq!((x, y), (1512.0 - 640.0 - 8.0, 43.0));
    }

    #[test]
    fn icon_centre_clamped_inside_visible_frame() {
        let s = vec![screen(0.0, 1920.0, 1080.0, 24.0, 0.0, true)];
        let at = icon(8.0); // far left
        let (x, y) = origin(&s, Some(&at), Placement::Icon, PANEL).unwrap();
        assert_eq!((x, y), (8.0, 30.0));
        let at = icon(1918.0); // far right
        let (x, _) = origin(&s, Some(&at), Placement::Icon, PANEL).unwrap();
        assert_eq!(x, 1920.0 - 640.0 - 8.0);
    }

    #[test]
    fn second_screen_at_negative_x_and_scale_one() {
        let s = vec![
            screen(0.0, 1512.0, 982.0, 37.0, 37.0, true),
            screen(-1920.0, 1920.0, 1080.0, 24.0, 0.0, false),
        ];
        let at = icon(-1000.0);
        let (x, y) = origin(&s, Some(&at), Placement::Icon, PANEL).unwrap();
        assert_eq!((x, y), (-1000.0 - 320.0, 30.0));
        assert_eq!(screen_of(&s, Some(&at)).unwrap().frame.x0, -1920.0);
    }

    #[test]
    fn hidden_icon_falls_back_to_top_center_of_main() {
        let s = vec![
            screen(0.0, 1512.0, 982.0, 37.0, 37.0, true),
            screen(-1920.0, 1920.0, 1080.0, 24.0, 0.0, false),
        ];
        let (x, y) = origin(&s, None, Placement::Icon, PANEL).unwrap();
        assert_eq!((x, y), (436.0, 80.0));
        assert!(screen_of(&s, None).unwrap().main);
    }
}
