//! Menu bar tray icon: creation, repaint, and physical-pixel to point conversion.

use crate::hover::Zone;
use crate::tray_icon_art::render_icon;
use career_core::IconState;
use tray_icon::{Icon, Rect, TrayIcon, TrayIconBuilder};

/// Rendered at 2x so it stays sharp on Retina menu bars.
const ICON_PX: u32 = 36;

fn icon(state: IconState, frame: u32) -> Result<Icon, tray_icon::BadIcon> {
    Icon::from_rgba(render_icon(state, ICON_PX, frame), ICON_PX, ICON_PX)
}

/// Must be called on the main thread. Without a tray icon the app has no UI, so a failure
/// prints one line and exits 1.
pub fn build_tray(state: IconState) -> TrayIcon {
    let built = icon(state, 0).map_err(|e| e.to_string()).and_then(|first| {
        let builder = TrayIconBuilder::new();
        // Only Idle is a template (alpha-only, tinted by macOS); coloured states keep their colours.
        let builder = if state == IconState::Idle {
            builder.with_icon_templated(first)
        } else {
            builder.with_icon(first)
        };
        builder
            .with_tooltip("Career Island")
            .build()
            .map_err(|e| e.to_string())
    });
    built.unwrap_or_else(|e| {
        eprintln!("career-island: cannot create the menu bar icon: {e}");
        std::process::exit(1);
    })
}

/// A frame that cannot be built is skipped; the next tick tries again.
pub fn set_state(tray: &TrayIcon, state: IconState, frame: u32) {
    let icon = match icon(state, frame) {
        Ok(icon) => Some(icon),
        Err(e) => {
            eprintln!("tray: cannot build icon frame: {e}");
            return;
        }
    };
    let result = if state == IconState::Idle {
        tray.set_icon_templated(icon)
    } else {
        tray.set_icon(icon)
    };
    if let Err(e) = result {
        eprintln!("tray: set_icon failed: {e}");
    }
}

/// Tray event rects are physical pixels; zones are points. A non-positive scale is treated as 1.0.
pub fn icon_zone(rect: &Rect, scale: f32) -> Zone {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (x0, y0) = (
        rect.position.x as f32 / scale,
        rect.position.y as f32 / scale,
    );
    Zone {
        x0,
        y0,
        x1: x0 + rect.size.width as f32 / scale,
        y1: y0 + rect.size.height as f32 / scale,
    }
}

/// Pixels per point; 1.0 unless both widths are positive.
fn scale_from(pixel_width: f64, point_width: f64) -> f32 {
    if pixel_width > 0.0 && point_width > 0.0 {
        (pixel_width / point_width) as f32
    } else {
        1.0
    }
}

/// Main-display backing scale. `pixels_wide()` reports points on macOS, so read the mode's real pixel width.
pub fn display_scale() -> f32 {
    let display = core_graphics::display::CGDisplay::main();
    let pixels = display
        .display_mode()
        .map_or(0.0, |m| m.pixel_width() as f64);
    scale_from(pixels, display.bounds().size.width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect {
            size: tray_icon::dpi::PhysicalSize::new(48, 48),
            position: tray_icon::dpi::PhysicalPosition::new(2000.0, 0.0),
        }
    }

    #[test]
    fn icon_zone_converts_physical_to_points() {
        let z = icon_zone(&rect(), 2.0);
        assert_eq!((z.x0, z.y0, z.x1, z.y1), (1000.0, 0.0, 1024.0, 24.0));
    }

    #[test]
    fn icon_zone_halves_at_scale_two() {
        let z = icon_zone(&rect(), 2.0);
        assert_eq!((z.x0, z.x1, z.y1), (1000.0, 1024.0, 24.0));
    }

    #[test]
    fn icon_zone_survives_bad_scale() {
        for scale in [0.0, -2.0, f32::NAN] {
            let z = icon_zone(&rect(), scale);
            assert!(
                [z.x0, z.y0, z.x1, z.y1].iter().all(|v| v.is_finite()),
                "scale {scale}"
            );
        }
    }

    #[test]
    fn scale_from_pixels_and_points() {
        assert_eq!(scale_from(3024.0, 1512.0), 2.0);
        assert_eq!(scale_from(1512.0, 0.0), 1.0);
        assert_eq!(scale_from(0.0, 1512.0), 1.0);
    }
}
