//! A global hotkey that opens the island when the menu bar icon is hidden behind the notch.

use crate::hover::Zone;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// For the README and logs.
pub const LABEL: &str = "Control+Option+P";

pub struct Hotkey {
    _manager: GlobalHotKeyManager,
    id: u32,
}

impl Hotkey {
    /// `None` (with a log line) when registration fails, for example the combination is taken.
    /// Must run on the main thread.
    pub fn register() -> Option<Hotkey> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| eprintln!("career-island: hotkey unavailable: {e}"))
            .ok()?;
        let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyP);
        manager
            .register(key)
            .map_err(|e| eprintln!("career-island: cannot register {LABEL}: {e}"))
            .ok()?;
        Some(Hotkey {
            _manager: manager,
            id: key.id(),
        })
    }

    /// True if the key was pressed since the last call.
    pub fn pressed(&self) -> bool {
        let mut hit = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            hit |= event.id == self.id && event.state == HotKeyState::Pressed;
        }
        hit
    }
}

/// Registers or drops the global hotkey to match the stored setting. Dropping the `Hotkey`
/// unregisters it (global-hotkey's manager unregisters on drop). Must run on the main thread.
pub fn sync(enabled: bool, current: Option<Hotkey>) -> Option<Hotkey> {
    match (enabled, current) {
        (true, None) => Hotkey::register(),
        (true, held) => held,
        (false, _) => None,
    }
}

/// Stand-in icon rectangle at the right end of the menu bar, used to place the island when the
/// real icon's position is unknown (it has never been hovered).
pub fn fallback_icon(screen_width: Option<f32>) -> Zone {
    let right = screen_width.unwrap_or(1440.0) - 24.0;
    Zone {
        x0: right - 36.0,
        y0: 0.0,
        x1: right,
        y1: 33.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_sits_at_the_right_end_under_the_menu_bar() {
        let z = fallback_icon(Some(1512.0));
        assert_eq!((z.x1, z.y0, z.y1), (1488.0, 0.0, 33.0));
        assert!(z.x0 < z.x1);
    }

    #[test]
    fn fallback_has_a_default_when_the_width_is_unknown() {
        assert!(fallback_icon(None).x1 > 0.0);
    }
}
