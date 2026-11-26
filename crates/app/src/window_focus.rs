//! Bringing a normal window to the front from a menu-bar (accessory) app.
//!
//! GPUI 0.2.2 deadlocks when a window becomes key while the app is inactive: its
//! `windowDidBecomeKey` handler calls `resignKeyWindow` while holding the window's state lock,
//! and the `windowDidResignKey` that follows re-enters the same handler on the same lock
//! (`platform/mac/window.rs`, `window_did_change_key_status`). Clicks on the tray icon or in
//! the non-activating island panel leave the app inactive, so windows open unfocused and are
//! made key only once AppKit reports the app active.

use gpui::{App, WindowHandle};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(10);
/// About one second; AppKit normally activates within a frame or two.
const ATTEMPTS: u32 = 100;

fn app_is_active() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    // Only called from the foreground executor; off the main thread, report inactive.
    MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive())
}

/// Activates the app, then makes `handle` key once activation has landed.
pub fn bring_to_front<V: 'static>(handle: WindowHandle<V>, cx: &mut App) {
    cx.activate(true);
    cx.spawn(async move |cx| {
        for _ in 0..ATTEMPTS {
            if app_is_active() {
                // Err: the window closed meanwhile; nothing to focus.
                let _ = handle.update(cx, |_, window, _| window.activate_window());
                return;
            }
            cx.background_executor().timer(POLL).await;
        }
        eprintln!("window: the app did not activate; leaving the window unfocused");
    })
    .detach();
}
