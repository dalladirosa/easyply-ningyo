//! Menu bar tray icon: creation, repaint, the status title, the native menu, and
//! physical-pixel to point conversion.

use crate::hover::Zone;
use crate::island::title::TrayVisual;
use crate::tray_icon_art::render_icon;
use tray_icon::{Icon, Rect, TrayIcon, TrayIconBuilder};

/// Rendered at 2x so it stays sharp on Retina menu bars.
const ICON_PX: u32 = 36;

fn icon(state: TrayVisual, frame: u32, dark: bool) -> Result<Icon, tray_icon::BadIcon> {
    let (rgba, width) = render_icon(state, ICON_PX, frame, dark);
    Icon::from_rgba(rgba, width, ICON_PX)
}

/// Must be called on the main thread. Without a tray icon the app has no UI, so a failure
/// prints one line and exits 1.
pub fn build_tray(state: TrayVisual) -> TrayIcon {
    // The bar's appearance is unknown until the item exists; the first frame tick repaints it.
    let built = icon(state, 0, false)
        .map_err(|e| e.to_string())
        .and_then(|first| {
            TrayIconBuilder::new()
                .with_icon(first)
                // Left-click opens the island; the menu stays on right-click.
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| e.to_string())
        });
    built.unwrap_or_else(|e| {
        eprintln!("career-island: cannot create the menu bar icon: {e}");
        std::process::exit(1);
    })
}

/// A frame that cannot be built is skipped; the next tick tries again.
pub fn set_state(tray: &TrayIcon, state: TrayVisual, frame: u32) {
    let icon = match icon(state, frame, menu_bar_is_dark(tray)) {
        Ok(icon) => Some(icon),
        Err(e) => {
            eprintln!("tray: cannot build icon frame: {e}");
            return;
        }
    };
    if let Err(e) = tray.set_icon(icon) {
        eprintln!("tray: set_icon failed: {e}");
    }
}

/// The status item's own appearance, which follows the real menu bar (wallpaper tint,
/// full-screen apps) rather than the system light/dark setting.
fn menu_bar_is_dark(tray: &TrayIcon) -> bool {
    use objc2_app_kit::{
        NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSAppearanceNameVibrantDark, NSAppearanceNameVibrantLight,
    };
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let Some(button) = tray.ns_status_item().and_then(|item| item.button(mtm)) else {
        return false;
    };
    // SAFETY: AppKit's appearance-name constants are immutable statics.
    let (aqua, dark, light_v, dark_v) = unsafe {
        (
            NSAppearanceNameAqua,
            NSAppearanceNameDarkAqua,
            NSAppearanceNameVibrantLight,
            NSAppearanceNameVibrantDark,
        )
    };
    let names = objc2_foundation::NSArray::from_slice(&[aqua, dark, light_v, dark_v]);
    button
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|best| &*best == dark || &*best == dark_v)
}

/// The menu-bar status title; `None` clears it (setting off or icon-only).
pub fn set_title(tray: &TrayIcon, title: Option<&str>) {
    tray.set_title(title);
}

/// Replace the right-click menu.
pub fn set_menu(tray: &TrayIcon, menu: muda::Menu) {
    tray.set_menu(Some(Box::new(menu)));
}

/// The tray's VoiceOver label. Deliberately not a tooltip: the hover card already shows it.
pub fn set_label(tray: &TrayIcon, label: &str) {
    use objc2_app_kit::NSAccessibility;
    let mtm = objc2::MainThreadMarker::new().expect("tray updates run on the main thread");
    if let Some(button) = tray.ns_status_item().and_then(|item| item.button(mtm)) {
        button.setAccessibilityLabel(Some(&objc2_foundation::NSString::from_str(label)));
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
        let mut r = rect();
        r.size.width = 72;
        let z = icon_zone(&r, 3.0);
        assert_eq!((z.x1 - z.x0), 24.0);
    }

    #[test]
    fn icon_zone_zero_scale_is_one() {
        let z = icon_zone(&rect(), 0.0);
        assert_eq!(z.x1 - z.x0, 48.0);
    }
}
