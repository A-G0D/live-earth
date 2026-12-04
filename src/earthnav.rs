//! Camera navigation over the globe: zoom, pan, rotate, tilt.

use crate::earth::{ray_sphere, EarthCam};
use crate::geo::{lla_to_xyz, xyz_to_ll, DVec3, EARTH_RADIUS_KM};

pub const MIN_ALT_KM: f64 = 0.03;
pub const MAX_ALT_KM: f64 = 60000.0;
pub const MAX_TILT_DEG: f64 = 80.0;

pub struct EarthNav {
    pub cam: EarthCam,
    home: EarthCam,
}

impl EarthNav {
    pub fn new(cam: EarthCam) -> Self {
        Self { cam, home: cam }
    }

    pub fn reset(&mut self) {
        self.cam = self.home;
    }

    pub fn fly_to(&mut self, lat: f64, lon: f64, alt_km: f64) {
        self.cam.lat = lat;
        self.cam.lon = lon;
        self.cam.alt_km = alt_km;
    }

    pub fn zoom(&mut self, f: f64) {
        self.cam.alt_km = (self.cam.alt_km * f).clamp(MIN_ALT_KM, MAX_ALT_KM);
    }

    /// Zoom toward the ground point under pixel `(sx, sy)` instead of the
    /// screen centre. Forces are relative like `zoom`.
    pub fn zoom_at(&mut self, f: f64, sx: f64, sy: f64, w: usize, h: usize) {
        let eye = self.cam.eye();
        let d = self.cam.ray(sx, sy, w, h);
        let Some(g0) = ray_sphere(eye, d, EARTH_RADIUS_KM).map(|t| eye + d * t) else {
            // Cursor is on space: nothing to anchor, zoom about the centre.
            self.zoom(f);
            return;
        };
        let target = g0.normalize();
        self.zoom(f);
        // Rotating the camera centre maps the whole local frame (eye, forward,
        // right, up) by the same rotation, so one pass is nearly exact; repeat
        // for tilted views where the mapping is only approximate.
        for _ in 0..3 {
            let eye = self.cam.eye();
            let d = self.cam.ray(sx, sy, w, h);
            let Some(t) = ray_sphere(eye, d, EARTH_RADIUS_KM) else {
                break;
            };
            let away = (eye + d * t).normalize();
            let centre = lla_to_xyz(self.cam.lat, self.cam.lon, 0.0).normalize();
            let moved = rotate_between(centre, away, target);
            let (lat, lon) = xyz_to_ll(moved);
            self.cam.lat = lat.clamp(-89.9, 89.9);
            self.cam.lon = lon;
        }
    }

    /// Drag grabs the ground: dy>0 toward screen-up, dx>0 toward screen-left.
    pub fn pan(&mut self, dx_px: f64, dy_px: f64, view_h_px: f64) {
        if view_h_px <= 0.0 {
            return;
        }
        let dpp = self.cam.alt_km * 2.0 * (self.cam.fov_y_deg.to_radians() / 2.0).tan() / view_h_px;
        let up = dy_px * dpp;
        let right = -dx_px * dpp;
        let dist = up.hypot(right) / EARTH_RADIUS_KM;
        if dist == 0.0 {
            return;
        }
        let bearing = self.cam.heading_deg.to_radians() + right.atan2(up);
        let lat1 = self.cam.lat.to_radians();
        let lon1 = self.cam.lon.to_radians();
        let sin_lat2 = (lat1.sin() * dist.cos() + lat1.cos() * dist.sin() * bearing.cos()).clamp(-1.0, 1.0);
        let lat2 = sin_lat2.asin();
        let lon2 = lon1
            + (bearing.sin() * dist.sin() * lat1.cos())
                .atan2(dist.cos() - lat1.sin() * sin_lat2);
        self.cam.lat = lat2.to_degrees().clamp(-89.9, 89.9);
        self.cam.lon = ((lon2.to_degrees() + 180.0).rem_euclid(360.0)) - 180.0;
    }

    pub fn rotate(&mut self, deg: f64) {
        self.cam.heading_deg = (self.cam.heading_deg + deg).rem_euclid(360.0);
    }

    pub fn tilt(&mut self, deg: f64) {
        self.cam.tilt_deg = (self.cam.tilt_deg + deg).clamp(0.0, MAX_TILT_DEG);
    }
}

/// Rotate `v` by the rotation that carries unit vector `a` onto unit vector `b` (Rodrigues).
fn rotate_between(v: DVec3, a: DVec3, b: DVec3) -> DVec3 {
    let k = a.cross(b);
    let (s, c) = (k.length(), a.dot(b));
    if s < 1e-12 {
        return v;
    }
    let k = k * (1.0 / s);
    v * c + k.cross(v) * s + k * (k.dot(v) * (1.0 - c))
}
