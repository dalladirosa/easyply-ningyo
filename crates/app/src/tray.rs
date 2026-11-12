//! Menu bar tray icon: creation, repaint, and physical-pixel to point conversion.

use crate::hover::Zone;
use crate::tray_icon_art::render_icon;
use ningyo_core::IconState;
use tray_icon::{Icon, Rect, TrayIcon, TrayIconBuilder};

/// Rendered at 2x so it stays sharp on Retina menu bars.
const ICON_PX: u32 = 36;

fn icon(state: IconState, frame: u32) -> Icon {
    Icon::from_rgba(render_icon(state, ICON_PX, frame), ICON_PX, ICON_PX).expect("icon buffer is size*size*4")
}

/// Must be called on the main thread.
pub fn build_tray(state: IconState) -> TrayIcon {
    TrayIconBuilder::new()
        .with_icon(icon(state, 0))
        .with_tooltip("Ningyo")
        .build()
        .expect("create tray icon")
}

pub fn set_state(tray: &TrayIcon, state: IconState, frame: u32) {
    if let Err(e) = tray.set_icon(Some(icon(state, frame))) {
        eprintln!("tray: set_icon failed: {e}");
    }
}

#[allow(dead_code)] // used once tray hover events are wired
/// Tray event rects are physical pixels; zones are points.
pub fn icon_zone(rect: &Rect, scale: f32) -> Zone {
    let (x0, y0) = (rect.position.x as f32 / scale, rect.position.y as f32 / scale);
    Zone {
        x0,
        y0,
        x1: x0 + rect.size.width as f32 / scale,
        y1: y0 + rect.size.height as f32 / scale,
    }
}

#[allow(dead_code)] // used once tray hover events are wired
/// Main-display backing scale (pixels per point); 1.0 if the display reports no width.
pub fn display_scale() -> f32 {
    let display = core_graphics::display::CGDisplay::main();
    let points = display.bounds().size.width as f32;
    if points > 0.0 {
        display.pixels_wide() as f32 / points
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_zone_converts_physical_to_points() {
        let rect = Rect {
            size: tray_icon::dpi::PhysicalSize::new(48, 48),
            position: tray_icon::dpi::PhysicalPosition::new(2000.0, 0.0),
        };
        let z = icon_zone(&rect, 2.0);
        assert_eq!((z.x0, z.y0, z.x1, z.y1), (1000.0, 0.0, 1024.0, 24.0));
    }
}
