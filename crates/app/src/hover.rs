//! Pure hover logic: time and pointer are passed in, so it is deterministic.
//! Coordinates are screen points, top-left origin, and may be negative.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Zone {
    /// Edges are inclusive.
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x0 && p.0 <= self.x1 && p.1 >= self.y0 && p.1 <= self.y1
    }

    /// Bounding box of both zones.
    pub fn union(&self, other: &Zone) -> Zone {
        Zone {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverAction {
    None,
    Open,
    Close,
}

/// The pointer matters only while the popover is open (to close it) or just after an `Enter`
/// (to open it); reading it every tick otherwise is wasted work.
pub fn needs_pointer(window_open: bool, entered: bool) -> bool {
    window_open || entered
}

#[derive(Debug)]
pub struct HoverTracker {
    grace: Duration,
    open: bool,
    outside_since: Option<Instant>,
}

impl HoverTracker {
    pub fn new(grace: Duration) -> HoverTracker {
        HoverTracker {
            grace,
            open: false,
            outside_since: None,
        }
    }

    /// Back to the closed state, for when the window went away without the tracker closing it.
    pub fn reset(&mut self) {
        self.open = false;
        self.outside_since = None;
    }

    /// `popover` is only passed while the popover is open; `None` while open means icon-only.
    pub fn update(
        &mut self,
        now: Instant,
        pointer: (f32, f32),
        icon: &Zone,
        popover: Option<&Zone>,
    ) -> HoverAction {
        if !self.open {
            if let Some(popover) = popover {
                if icon.union(popover).contains(pointer) {
                    self.open = true;
                    self.outside_since = None;
                }
                return HoverAction::None;
            }
            if icon.contains(pointer) {
                self.open = true;
                self.outside_since = None;
                return HoverAction::Open;
            }
            return HoverAction::None;
        }
        let hot = popover.map_or(*icon, |p| icon.union(p));
        if hot.contains(pointer) {
            self.outside_since = None;
            return HoverAction::None;
        }
        let since = *self.outside_since.get_or_insert(now);
        if now.duration_since(since) >= self.grace {
            self.open = false;
            self.outside_since = None;
            HoverAction::Close
        } else {
            HoverAction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_not_polled_when_idle() {
        assert!(!needs_pointer(false, false));
    }

    #[test]
    fn restored_popover_waits_for_pointer_entry_then_closes_normally() {
        let mut tracker = HoverTracker::new(GRACE);
        let now = Instant::now();
        assert_eq!(
            tracker.update(now, AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            tracker.update(ms(now, 5000), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            tracker.update(ms(now, 5010), (100., 100.), &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            tracker.update(ms(now, 5020), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            tracker.update(ms(now, 5420), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::Close
        );
        tracker.reset();
        assert_eq!(
            tracker.update(ms(now, 6000), ON_ICON, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
    }

    #[test]
    fn pointer_polled_when_window_open() {
        assert!(needs_pointer(true, false));
    }

    #[test]
    fn pointer_polled_right_after_enter() {
        assert!(needs_pointer(false, true));
    }

    const GRACE: Duration = Duration::from_millis(400);
    const ICON: Zone = Zone {
        x0: 100.0,
        y0: 0.0,
        x1: 130.0,
        y1: 24.0,
    };
    const POPOVER: Zone = Zone {
        x0: 40.0,
        y0: 24.0,
        x1: 200.0,
        y1: 300.0,
    };
    const AWAY: (f32, f32) = (500.0, 500.0);
    const ON_ICON: (f32, f32) = (110.0, 10.0);

    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }

    fn opened() -> (HoverTracker, Instant) {
        let base = Instant::now();
        let mut t = HoverTracker::new(GRACE);
        assert_eq!(t.update(base, ON_ICON, &ICON, None), HoverAction::Open);
        (t, base)
    }

    #[test]
    fn opens_when_pointer_enters_icon() {
        let mut t = HoverTracker::new(GRACE);
        assert_eq!(
            t.update(Instant::now(), ON_ICON, &ICON, None),
            HoverAction::Open
        );
    }

    #[test]
    fn none_when_pointer_far_away() {
        let mut t = HoverTracker::new(GRACE);
        assert_eq!(
            t.update(Instant::now(), AWAY, &ICON, None),
            HoverAction::None
        );
    }

    #[test]
    fn stays_open_inside_popover_below_icon() {
        let (mut t, base) = opened();
        for n in (30..=5000).step_by(30) {
            let a = t.update(ms(base, n), (60.0, 100.0), &ICON, Some(&POPOVER));
            assert_eq!(a, HoverAction::None, "at {n} ms");
        }
    }

    #[test]
    fn closes_only_after_grace() {
        let (mut t, base) = opened();
        assert_eq!(
            t.update(ms(base, 100), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 499), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 500), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::Close
        );
    }

    #[test]
    fn returning_inside_cancels_close() {
        let (mut t, base) = opened();
        assert_eq!(
            t.update(ms(base, 100), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 400), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 450), ON_ICON, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 500), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 800), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::None
        );
    }

    #[test]
    fn edge_jitter_does_not_flap() {
        let mut t = HoverTracker::new(GRACE);
        let base = Instant::now();
        let (mut opens, mut closes) = (0, 0);
        for i in 0..=66u64 {
            let x = if i % 2 == 0 { ICON.x1 } else { ICON.x1 + 0.5 };
            // The popover zone is only passed once the tracker has opened.
            let popover = (opens > 0).then_some(&POPOVER);
            match t.update(ms(base, i * 30), (x, 12.0), &ICON, popover) {
                HoverAction::Open => opens += 1,
                HoverAction::Close => closes += 1,
                HoverAction::None => {}
            }
        }
        assert!(opens <= 1, "opens = {opens}");
        assert_eq!(closes, 0);
    }

    #[test]
    fn edge_jitter_with_icon_only_zone_is_absorbed_by_grace() {
        let (mut t, base) = opened();
        for i in 1..=66u64 {
            let x = if i % 2 == 0 { ICON.x1 } else { ICON.x1 + 0.5 };
            assert_eq!(
                t.update(ms(base, i * 30), (x, 12.0), &ICON, None),
                HoverAction::None
            );
        }
    }

    #[test]
    fn negative_coordinates_work() {
        let icon = Zone {
            x0: -1400.0,
            y0: -20.0,
            x1: -1370.0,
            y1: 4.0,
        };
        let base = Instant::now();
        let mut t = HoverTracker::new(GRACE);
        assert_eq!(
            t.update(base, (-1385.0, -8.0), &icon, None),
            HoverAction::Open
        );
        assert_eq!(
            t.update(ms(base, 10), (-900.0, 300.0), &icon, None),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 410), (-900.0, 300.0), &icon, None),
            HoverAction::Close
        );
    }

    #[test]
    fn reopens_after_close() {
        let (mut t, base) = opened();
        t.update(ms(base, 100), AWAY, &ICON, Some(&POPOVER));
        assert_eq!(
            t.update(ms(base, 500), AWAY, &ICON, Some(&POPOVER)),
            HoverAction::Close
        );
        assert_eq!(
            t.update(ms(base, 600), AWAY, &ICON, None),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 700), ON_ICON, &ICON, None),
            HoverAction::Open
        );
    }

    #[test]
    fn reset_allows_reopen_after_external_close() {
        let (mut t, base) = opened();
        t.reset();
        assert_eq!(
            t.update(ms(base, 100), ON_ICON, &ICON, None),
            HoverAction::Open
        );
    }

    #[test]
    fn reset_clears_outside_timer() {
        let (mut t, base) = opened();
        assert_eq!(
            t.update(ms(base, 100), AWAY, &ICON, None),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 400), AWAY, &ICON, None),
            HoverAction::None
        );
        t.reset();
        assert_eq!(
            t.update(ms(base, 410), ON_ICON, &ICON, None),
            HoverAction::Open
        );
        // A stale timer from 100 ms would fire here; a fresh one started at 700 ms does not.
        assert_eq!(
            t.update(ms(base, 700), AWAY, &ICON, None),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 1000), AWAY, &ICON, None),
            HoverAction::None
        );
        assert_eq!(
            t.update(ms(base, 1100), AWAY, &ICON, None),
            HoverAction::Close
        );
    }

    #[test]
    fn zone_edges_are_inclusive_and_union_bounds_both() {
        assert!(ICON.contains((100.0, 0.0)) && ICON.contains((130.0, 24.0)));
        assert!(!ICON.contains((130.1, 12.0)));
        let u = ICON.union(&POPOVER);
        assert_eq!((u.x0, u.y0, u.x1, u.y1), (40.0, 0.0, 200.0, 300.0));
    }
}
