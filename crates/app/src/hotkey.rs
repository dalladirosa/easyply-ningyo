//! A global hotkey that opens the popover when the menu bar icon is hidden behind the notch.

use crate::hover::Zone;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::time::{Duration, Instant};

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

/// A popover opened by the hotkey stays put this long unless the pointer enters it first.
pub const PEEK: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy)]
pub struct Peek {
    pub opened: Instant,
    pub entered: bool,
}

/// True once a hotkey-opened popover should obey the normal hover rules: the pointer has been
/// inside it, or the peek ran out.
pub fn peek_over(peek: Peek, now: Instant) -> bool {
    peek.entered || now.saturating_duration_since(peek.opened) >= PEEK
}

/// Stand-in icon rectangle at the right end of the menu bar, used to place the popover when the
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
    fn peek_ends_when_entered_or_timed_out() {
        let opened = Instant::now();
        let fresh = Peek {
            opened,
            entered: false,
        };
        assert!(!peek_over(fresh, opened + Duration::from_secs(1)));
        assert!(peek_over(fresh, opened + PEEK));
        assert!(peek_over(
            Peek {
                entered: true,
                ..fresh
            },
            opened
        ));
    }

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
