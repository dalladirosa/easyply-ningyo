//! Shell-side effects of settings changed in the popover.

use crate::hotkey::Hotkey;
use crate::dashboard::{self, DashboardPage};
use crate::popover::Signals;
use gpui::AsyncApp;
use career_core::{Settings, Store};
use std::rc::Rc;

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

/// One tick of the open-dashboard decision: `(close_popover, open_now, still_pending)`.
/// The dashboard window is never opened while the popover is up (see `main.rs`).
pub fn dashboard_step(
    popover_open: bool,
    pending: Option<DashboardPage>,
    requested: Option<DashboardPage>,
) -> (bool, Option<DashboardPage>, Option<DashboardPage>) {
    match (requested.or(pending), popover_open) {
        (target, true) => (target.is_some(), None, target),
        (target, false) => (false, target, None),
    }
}

/// Opens (or focuses) the dashboard window on the main thread, reporting failures.
pub fn open_dashboard(cx: &AsyncApp, page: DashboardPage, store: &Rc<Store>, signals: &Rc<Signals>) {
    let (store, signals) = (store.clone(), signals.clone());
    match cx.update(|cx| dashboard::open_or_focus(cx, page, store, signals)) {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => eprintln!("dashboard: cannot open window: {e}"),
        Err(e) => eprintln!("dashboard: app is gone: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_closes_popover_first_and_opens_next_tick() {
        let p = Some(DashboardPage::Connection);
        assert_eq!(dashboard_step(true, None, p), (true, None, p));
        assert_eq!(dashboard_step(false, p, None), (false, p, None));
    }

    #[test]
    fn request_with_popover_closed_opens_now() {
        let p = Some(DashboardPage::Connection);
        assert_eq!(dashboard_step(false, None, p), (false, p, None));
        assert_eq!(dashboard_step(true, None, None), (false, None, None));
    }
}
