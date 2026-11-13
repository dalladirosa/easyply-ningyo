//! Shell-side effects of settings changed in the popover.

use crate::hotkey::Hotkey;
use ningyo_core::{Settings, Store};

/// Registers or drops the global hotkey to match the stored setting. Dropping the `Hotkey`
/// unregisters it (global-hotkey's manager unregisters on drop). Must run on the main thread.
pub fn sync_hotkey(store: &Store, current: Option<Hotkey>) -> Option<Hotkey> {
    let enabled = Settings::load(store).map_or(true, |s| s.hotkey_enabled);
    match (enabled, current) {
        (true, None) => Hotkey::register(),
        (true, held) => held,
        (false, _) => None,
    }
}
