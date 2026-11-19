//! Pure hover geometry: a screen-point rectangle. Coordinates are screen points,
//! top-left origin, and may be negative.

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

    /// Bounding box of this zone and `other` (icon ∪ panel is "inside" while the pointer is there).
    pub fn union(&self, other: &Zone) -> Zone {
        union_zones(self, other)
    }
}

/// Bounding box of both zones.
pub fn union_zones(a: &Zone, b: &Zone) -> Zone {
    Zone {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_includes_edges() {
        let z = Zone { x0: 0.0, y0: 0.0, x1: 10.0, y1: 10.0 };
        assert!(z.contains((0.0, 0.0)));
        assert!(z.contains((10.0, 10.0)));
        assert!(!z.contains((10.1, 5.0)));
    }

    #[test]
    fn union_covers_both() {
        let a = Zone { x0: 0.0, y0: 0.0, x1: 10.0, y1: 10.0 };
        let b = Zone { x0: 20.0, y0: 5.0, x1: 30.0, y1: 25.0 };
        let u = union_zones(&a, &b);
        assert_eq!((u.x0, u.y0, u.x1, u.y1), (0.0, 0.0, 30.0, 25.0));
        assert!(u.contains((15.0, 7.0)));
    }
}
