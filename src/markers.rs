//! Screen-space markers (planes, POIs) rasterised onto a BGRA frame buffer.
//!
//! Drawn in one pass with no per-marker allocation, so tens of thousands are cheap.

use crate::buildings::{raster_triangle, CamView};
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

/// A 3D aircraft model, drawn close to the ground in place of the flat icon.
#[derive(Clone, Copy, Debug)]
pub struct Plane3d {
    /// Render-frame position in kilometres.
    pub pos: DVec3,
    /// Compass heading in degrees clockwise from north (0 = north, 90 = east).
    pub heading_deg: f64,
    pub color: [u8; 3],
}

type LocalTri = [[f64; 3]; 3];

fn quad(dst: &mut Vec<LocalTri>, q: [[f64; 3]; 4]) {
    dst.push([q[0], q[1], q[2]]);
    dst.push([q[0], q[2], q[3]]);
}

/// Aircraft mesh in a local `(forward, starboard, up)` frame in metres, with
/// `l` as the fuselage length. Winding is outward so face normals point away
/// from the body and the up-facing side stays lit.
fn plane_mesh(l: f64) -> Vec<LocalTri> {
    let (hf, hs, hu) = (0.5 * l, 0.05 * l, 0.05 * l);
    let mut t = Vec::with_capacity(20);

    // Fuselage: a long thin box.
    let fbl = [hf, -hs, -hu];
    let fbr = [hf, hs, -hu];
    let ftl = [hf, -hs, hu];
    let ftr = [hf, hs, hu];
    let bbl = [-hf, -hs, -hu];
    let bbr = [-hf, hs, -hu];
    let btl = [-hf, -hs, hu];
    let btr = [-hf, hs, hu];
    quad(&mut t, [ftl, ftr, btr, btl]); // top
    quad(&mut t, [fbl, bbl, bbr, fbr]); // bottom
    quad(&mut t, [fbl, fbr, ftr, ftl]); // nose
    quad(&mut t, [bbr, bbl, btl, btr]); // tail face
    quad(&mut t, [fbl, ftl, btl, bbl]); // port
    quad(&mut t, [fbr, bbr, btr, ftr]); // starboard

    // Swept wings, 0.7 L span, at mid-fuselage, with a small dihedral so the
    // upper faces catch a slightly different light than the fuselage top.
    let dy = 0.35 * l;
    let du = (dy - hs) * (8f64).to_radians().tan();
    quad(
        &mut t,
        [
            [0.20 * l, hs, 0.0],
            [-0.08 * l, dy, du],
            [-0.28 * l, dy, du],
            [-0.20 * l, hs, 0.0],
        ],
    );
    quad(
        &mut t,
        [
            [0.20 * l, -hs, 0.0],
            [-0.20 * l, -hs, 0.0],
            [-0.28 * l, -dy, du],
            [-0.08 * l, -dy, du],
        ],
    );

    // Horizontal tail, 0.35 L span, at the rear.
    quad(
        &mut t,
        [
            [-0.35 * l, -0.175 * l, 0.0],
            [-0.35 * l, 0.175 * l, 0.0],
            [-0.50 * l, 0.175 * l, 0.0],
            [-0.50 * l, -0.175 * l, 0.0],
        ],
    );

    // Vertical fin, 0.2 L tall, at the rear.
    quad(
        &mut t,
        [
            [-0.30 * l, 0.0, hu],
            [-0.50 * l, 0.0, hu],
            [-0.55 * l, 0.0, hu + 0.2 * l],
            [-0.40 * l, 0.0, hu + 0.2 * l],
        ],
    );

    t
}

/// Draw 3D aircraft models over an existing BGRA frame, depth-tested. `pos` is
/// the aircraft's reported position; the mesh is sized so it stays at least
/// 18 pixels long on screen. Returns how many planes were drawn.
pub fn draw_planes_3d(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cam: &EarthCam,
    p: &[Plane3d],
) -> usize {
    if w == 0 || h == 0 || buf.len() < w * h * 4 {
        return 0;
    }
    let Some(view) = CamView::new(cam, w, h) else {
        return 0;
    };
    let eye = cam.eye();
    let tan_half = (cam.fov_y_deg.to_radians() * 0.5).tan();
    let mut depth = vec![f32::INFINITY; w * h];
    let mut drawn = 0;

    for plane in p {
        // Same visibility test as `draw_markers`: behind the camera or the globe.
        if cam.project(plane.pos, w, h).is_none() {
            continue;
        }
        let dist_m = (plane.pos - eye).length() * 1000.0;
        let mpp = dist_m * 2.0 * tan_half / h as f64;
        let l = (36.0 * mpp).max(60.0);
        let tris = plane_mesh(l);

        let (lat, lon) = xyz_to_ll(plane.pos);
        let up = plane.pos.normalize();
        let (sl, cl) = lat.to_radians().sin_cos();
        let (so, co) = lon.to_radians().sin_cos();
        let north = DVec3::new(-sl * so, cl, -sl * co);
        let east = DVec3::new(co, 0.0, -so);
        let hd = plane.heading_deg.to_radians();
        let fwd = north * hd.cos() + east * hd.sin();
        let side = fwd.cross(up);

        let mut any = false;
        for tri in &tris {
            // Face normal in local coordinates; local up is +z there.
            let a = [tri[1][0] - tri[0][0], tri[1][1] - tri[0][1], tri[1][2] - tri[0][2]];
            let b = [tri[2][0] - tri[0][0], tri[2][1] - tri[0][1], tri[2][2] - tri[0][2]];
            let n = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let nlen = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let nz = if nlen > 0.0 { n[2] / nlen } else { 0.0 };
            let light = 0.45 + 0.55 * nz.max(0.0);
            let color = [
                (plane.color[2] as f64 * light).round().clamp(0.0, 255.0) as u8,
                (plane.color[1] as f64 * light).round().clamp(0.0, 255.0) as u8,
                (plane.color[0] as f64 * light).round().clamp(0.0, 255.0) as u8,
                255,
            ];
            let mut verts = [(0.0, 0.0, 0.0); 3];
            let mut ok = true;
            for (i, v) in tri.iter().enumerate() {
                let world = plane.pos
                    + fwd * (v[0] * 1e-3)
                    + side * (v[1] * 1e-3)
                    + up * (v[2] * 1e-3);
                match view.project(world) {
                    Some(proj) => verts[i] = proj,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                raster_triangle(&mut depth, buf, w, h, verts, color);
                any = true;
            }
        }
        if any {
            drawn += 1;
        }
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
