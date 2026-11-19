//! Menu bar icon art: per-pixel signed-distance drawing, no image crates.
//! Everything is computed in unit space (0..1, y down) and scaled by `size_px`.

use crate::island::title::TrayVisual;
use std::f32::consts::TAU;

const ORANGE: [f32; 3] = [255.0, 154.0, 60.0];
const GREEN: [f32; 3] = [52.0, 211.0, 153.0];
const RED: [f32; 3] = [225.0, 29.0, 72.0];
/// Idle is a template image: black, alpha only; macOS tints it for the menu bar.
const TEMPLATE_BLACK: [f32; 3] = [0.0, 0.0, 0.0];
const DARK_GREY: [f32; 3] = [60.0, 60.0, 67.0];
const INK: [f32; 3] = [26.0, 15.0, 5.0];

/// Paper plane: tip, left wing, bottom, fold notch.
const PLANE: [(f32, f32); 4] = [(0.90, 0.12), (0.10, 0.46), (0.46, 0.58), (0.52, 0.90)];
const RING_STEPS: u32 = 12;
const RING_SWEEP: f32 = 0.75 * TAU;

/// Straight-alpha RGBA, `size_px * size_px * 4` bytes.
pub fn render_icon(state: TrayVisual, size_px: u32, frame: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size_px * size_px * 4) as usize);
    for y in 0..size_px {
        for x in 0..size_px {
            let p = (
                (x as f32 + 0.5) / size_px as f32,
                (y as f32 + 0.5) / size_px as f32,
            );
            out.extend_from_slice(&pixel(state, p, size_px as f32, frame));
        }
    }
    out
}

fn pixel(state: TrayVisual, p: (f32, f32), px: f32, frame: u32) -> [u8; 4] {
    let mut c = [0.0_f32; 4];
    match state {
        TrayVisual::Idle => paint(
            &mut c,
            outline(plane_sd(p, 0.9), 2.0 / px),
            TEMPLATE_BLACK,
            px,
        ),
        TrayVisual::Working => {
            let start = (frame % RING_STEPS) as f32 / RING_STEPS as f32 * TAU;
            paint(&mut c, plane_sd(p, 0.55), DARK_GREY, px);
            paint(&mut c, ring_sd(p, start), ORANGE, px);
        }
        TrayVisual::NeedsYou(n) => {
            paint(&mut c, square_sd(p), ORANGE, px);
            paint(&mut c, outline(plane_sd(p, 0.6), 2.0 / px), INK, px);
            if n > 0 {
                // Pulse: the badge breathes over the same 12-frame cycle as the working ring.
                let phase = (frame % RING_STEPS) as f32 / RING_STEPS as f32 * TAU;
                paint(
                    &mut c,
                    dist(p, (0.76, 0.24)) - (0.17 + 0.03 * phase.cos()),
                    RED,
                    px,
                );
            }
        }
        TrayVisual::Good => {
            paint(&mut c, square_sd(p), GREEN, px);
            paint(&mut c, outline(plane_sd(p, 0.6), 2.0 / px), INK, px);
        }
        TrayVisual::Error => {
            paint(&mut c, square_sd(p), RED, px);
            // A black "!" : stem plus dot.
            let stem = (p.0 - 0.5).abs() - 0.045
                + ((p.1 - 0.44).abs() - 0.16).max(0.0)
                + if p.1 > 0.60 { 1.0 } else { 0.0 };
            paint(&mut c, stem, INK, px);
            paint(&mut c, dist(p, (0.5, 0.70)) - 0.05, INK, px);
        }
    }
    [
        c[0] as u8,
        c[1] as u8,
        c[2] as u8,
        (c[3] * 255.0).round() as u8,
    ]
}

/// Composite `rgb` over `c` (straight alpha) with antialiased coverage from a unit-space distance.
fn paint(c: &mut [f32; 4], sd_unit: f32, rgb: [f32; 3], px: f32) {
    let cov = (0.5 - sd_unit * px).clamp(0.0, 1.0);
    let a = cov + c[3] * (1.0 - cov);
    if a <= 0.0 {
        return;
    }
    for i in 0..3 {
        c[i] = (rgb[i] * cov + c[i] * c[3] * (1.0 - cov)) / a;
    }
    c[3] = a;
}

fn outline(sd: f32, width: f32) -> f32 {
    sd.abs() - width / 2.0
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn square_sd(p: (f32, f32)) -> f32 {
    let (half, r) = (0.47, 0.22);
    let q = (
        (p.0 - 0.5).abs() - (half - r),
        (p.1 - 0.5).abs() - (half - r),
    );
    (q.0.max(0.0).powi(2) + q.1.max(0.0).powi(2)).sqrt() + q.0.max(q.1).min(0.0) - r
}

/// Orange ring around the centre, drawn only over a 270 degree arc starting at `start`.
fn ring_sd(p: (f32, f32), start: f32) -> f32 {
    let angle = (p.1 - 0.5).atan2(p.0 - 0.5);
    if (angle - start).rem_euclid(TAU) > RING_SWEEP {
        return f32::MAX;
    }
    (dist(p, (0.5, 0.5)) - 0.43).abs() - 0.04
}

/// Signed distance to the plane scaled about the centre; negative inside.
fn plane_sd(p: (f32, f32), scale: f32) -> f32 {
    let pts = PLANE.map(|(x, y)| (0.5 + (x - 0.5) * scale, 0.5 + (y - 0.5) * scale));
    let mut d = f32::MAX;
    let mut inside = false;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        d = d.min(segment_dist(p, a, b));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            inside = !inside;
        }
    }
    if inside {
        -d
    } else {
        d
    }
}

fn segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (ab, ap) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((ap.0 * ab.0 + ap.1 * ab.1) / (ab.0 * ab.0 + ab.1 * ab.1)).clamp(0.0, 1.0);
    dist(p, (a.0 + ab.0 * t, a.1 + ab.1 * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [TrayVisual; 4] = [
        TrayVisual::Idle,
        TrayVisual::Working,
        TrayVisual::NeedsYou(2),
        TrayVisual::Good,
    ];

    fn px(buf: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn buffer_length_matches_size() {
        for state in ALL {
            assert_eq!(render_icon(state, 36, 0).len(), 36 * 36 * 4, "{state:?}");
        }
    }

    #[test]
    fn needs_you_has_orange_centre_and_badge() {
        let buf = render_icon(TrayVisual::NeedsYou(2), 36, 0);
        let centre = px(&buf, 36, 18, 18);
        assert_eq!(centre[0], 255);
        assert!(centre[1].abs_diff(154) <= 20, "centre {centre:?}");
        let badge = px(&buf, 36, 28, 8);
        assert!(
            badge[0] > 200 && badge[1] < 80 && badge[2] < 100,
            "badge {badge:?}"
        );
    }

    #[test]
    fn good_news_centre_is_green() {
        let buf = render_icon(TrayVisual::Good, 36, 0);
        let c = px(&buf, 36, 18, 18);
        assert!(c[1] > c[0] && c[1] > c[2] && c[3] == 255, "centre {c:?}");
    }

    #[test]
    fn idle_corners_are_transparent() {
        let buf = render_icon(TrayVisual::Idle, 36, 0);
        for (x, y) in [(0, 0), (35, 0), (0, 35), (35, 35)] {
            assert_eq!(px(&buf, 36, x, y)[3], 0, "corner ({x},{y})");
        }
    }

    #[test]
    fn idle_has_an_opaque_pixel() {
        let buf = render_icon(TrayVisual::Idle, 36, 0);
        assert!(buf.chunks(4).any(|p| p[3] == 255), "no opaque pixel");
    }

    #[test]
    fn needs_you_frames_differ() {
        assert_ne!(
            render_icon(TrayVisual::NeedsYou(1), 36, 0),
            render_icon(TrayVisual::NeedsYou(1), 36, 6)
        );
    }

    #[test]
    fn needs_you_centre_orange_every_frame() {
        for frame in 0..12 {
            let c = px(&render_icon(TrayVisual::NeedsYou(1), 36, frame), 36, 18, 18);
            assert!(
                c[0] == 255 && c[1].abs_diff(154) <= 20 && c[3] == 255,
                "frame {frame}: {c:?}"
            );
        }
    }

    #[test]
    fn working_frames_differ() {
        assert_ne!(
            render_icon(TrayVisual::Working, 36, 0),
            render_icon(TrayVisual::Working, 36, 3)
        );
    }
}
