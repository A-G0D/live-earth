//! Screen-space markers (planes, POIs) rasterised onto a BGRA frame buffer.
//!
//! Drawn in one pass with no per-marker allocation, so tens of thousands are cheap.

use crate::earth::EarthCam;
use crate::geo::{lla_to_xyz, xyz_to_ll, DVec3, EARTH_RADIUS_KM};

#[derive(Clone, Copy, Debug)]
pub struct Marker {
    /// Render-frame position in kilometres.
    pub pos: DVec3,
    pub color: [u8; 3],
    /// Glyph radius in pixels.
    pub size: f32,
    /// Screen heading in degrees clockwise from north; `None` draws a disc.
    pub heading_deg: Option<f64>,
}
#[inline]
fn put(buf: &mut [u8], w: usize, h: usize, x: i32, y: i32, c: [u8; 3]) {
    if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
        return;
    }
    let i = (y as usize * w + x as usize) * 4;
    buf[i] = c[2];
    buf[i + 1] = c[1];
    buf[i + 2] = c[0];
    buf[i + 3] = 255;
}

fn disc(buf: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: f64, c: [u8; 3]) {
    let (x0, y0) = (cx.round() as i32, cy.round() as i32);
    let ri = r.ceil() as i32;
    let r2 = r * r;
    for y in y0 - ri..=y0 + ri {
        for x in x0 - ri..=x0 + ri {
            let (dx, dy) = ((x - x0) as f64, (y - y0) as f64);
            if dx * dx + dy * dy <= r2 {
                put(buf, w, h, x, y, c);
            }
        }
    }
}

fn tri(buf: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, size: f64, a: f64, c: [u8; 3]) {
    let tip = (cx + size * 1.6 * a.cos(), cy + size * 1.6 * a.sin());
    let b0 = (cx + size * (a + 2.443_461).cos(), cy + size * (a + 2.443_461).sin());
    let b1 = (cx + size * (a - 2.443_461).cos(), cy + size * (a - 2.443_461).sin());
    let (ax, ay, bx, by) = (tip.0, tip.1, b0.0, b0.1);
    // Third corner is b1; scanning bbox yields no allocation.
    let x0 = ax.min(bx).min(b1.0).floor() as i32;
    let x1 = ax.max(bx).max(b1.0).ceil() as i32;
    let y0 = ay.min(by).min(b1.1).floor() as i32;
    let y1 = ay.max(by).max(b1.1).ceil() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = (x as f64, y as f64);
            let d1 = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
            let d2 = (b1.0 - bx) * (py - by) - (b1.1 - by) * (px - bx);
            let d3 = (ax - b1.0) * (py - b1.1) - (ay - b1.1) * (px - b1.0);
            let inside = (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0);
            if inside {
                put(buf, w, h, x, y, c);
            }
        }
    }
}

/// Screen heading angle, or 0 if the 1 km look-ahead point is not projectable.
fn screen_heading(cam: &EarthCam, w: usize, h: usize, pos: DVec3, x: f64, y: f64, heading_deg: f64) -> f64 {
    let (lat, lon) = xyz_to_ll(pos);
    let alt = pos.length() - EARTH_RADIUS_KM;
    let step_n = 1.0 / EARTH_RADIUS_KM; // radians of latitude per km
    let cl = lat.to_radians().cos();
    let step_e = if cl.abs() > 1e-9 { step_n / cl } else { 0.0 };
    let hd = heading_deg.to_radians();
    let lat2 = lat + (step_n * hd.cos()).to_degrees();
    let lon2 = lon + (step_e * hd.sin()).to_degrees();
    let ahead = lla_to_xyz(lat2, lon2, alt);
    match cam.project(ahead, w, h) {
        Some((ax, ay)) => (ay - y).atan2(ax - x),
        None => 0.0,
    }
}

/// Draw every marker that projects onto the frame. Returns how many were drawn.
pub fn draw_markers(buf: &mut [u8], w: usize, h: usize, cam: &EarthCam, m: &[Marker]) -> usize {
    let mut drawn = 0;
    for mk in m {
        let Some((x, y)) = cam.project(mk.pos, w, h) else {
            continue;
        };
        if !(0.0..w as f64).contains(&x) || !(0.0..h as f64).contains(&y) {
            continue;
        }
        let size = mk.size as f64;
        if size <= 0.0 {
            continue;
        }
        match mk.heading_deg {
            None => disc(buf, w, h, x, y, size, mk.color),
            Some(hd) => {
                let a = screen_heading(cam, w, h, mk.pos, x, y, hd);
                tri(buf, w, h, x, y, size, a, mk.color);
            }
        }
        drawn += 1;
    }
    drawn
}

/// Index of the nearest visible marker within `max(8, size + 4)` pixels of
/// `(x, y)`, if any.
pub fn pick(cam: &EarthCam, w: usize, h: usize, m: &[Marker], x: f64, y: f64) -> Option<usize> {
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for (i, mk) in m.iter().enumerate() {
        let Some((mx, my)) = cam.project(mk.pos, w, h) else {
            continue;
        };
        let d = ((mx - x) * (mx - x) + (my - y) * (my - y)).sqrt();
        let limit = (mk.size as f64 + 4.0).max(8.0);
        if d <= limit && d < best_d {
            best_d = d;
            best = Some(i);
        }
    }
    best
}
