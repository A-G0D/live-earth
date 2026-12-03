//! f64 Earth geometry: render frame, Web Mercator tiles, time, sun.
//!
//! Render frame: +y is the north pole, lat 0 / lon 0 is +z, lon +90 (east) is +x.
//! ECEF (x,y,z) maps to render (y_ecef, z_ecef, x_ecef).

use std::f64::consts::{PI, TAU};

/// Spherical Earth radius, kilometres.
pub const EARTH_RADIUS_KM: f64 = 6371.0;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DVec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl DVec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn normalize(self) -> Self {
        let l = self.length();
        Self::new(self.x / l, self.y / l, self.z / l)
    }
}

impl std::ops::Add for DVec3 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl std::ops::Sub for DVec3 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl std::ops::Mul<f64> for DVec3 {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        Self::new(self.x * k, self.y * k, self.z * k)
    }
}
impl std::ops::Neg for DVec3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

/// Geodetic (spherical) lat/lon in degrees plus altitude in km -> render-frame position.
pub fn lla_to_xyz(lat_deg: f64, lon_deg: f64, alt_km: f64) -> DVec3 {
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    let r = EARTH_RADIUS_KM + alt_km;
    DVec3::new(
        r * lat.cos() * lon.sin(),
        r * lat.sin(),
        r * lat.cos() * lon.cos(),
    )
}

/// Render-frame position -> (lat_deg, lon_deg) with lon in -180..180.
pub fn xyz_to_ll(p: DVec3) -> (f64, f64) {
    let r = p.length();
    (
        (p.y / r).asin().to_degrees(),
        p.x.atan2(p.z).to_degrees(),
    )
}

/// Fractional Web Mercator tile coordinates at zoom `z` (x west->east, y north->south).
pub fn tile_xy(lat_deg: f64, lon_deg: f64, z: u32) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let x = (lon_deg + 180.0) / 360.0 * n;
    let y = (1.0 - lat_deg.to_radians().tan().asinh() / PI) / 2.0 * n;
    (x, y)
}

/// Tile `(z, x, y)` -> (north, south, west, east) in degrees.
pub fn tile_bounds(z: u32, x: u32, y: u32) -> (f64, f64, f64, f64) {
    let n = (1u64 << z) as f64;
    let (xf, yf) = (x as f64, y as f64);
    let lat = |yy: f64| (PI * (1.0 - 2.0 * yy / n)).sinh().atan().to_degrees();
    (
        lat(yf),
        lat(yf + 1.0),
        xf / n * 360.0 - 180.0,
        (xf + 1.0) / n * 360.0 - 180.0,
    )
}

/// Unix seconds -> Julian date (UTC).
pub fn julian_date(unix_secs: f64) -> f64 {
    unix_secs / 86400.0 + 2440587.5
}

/// IAU-82 Greenwich mean sidereal time in radians, in 0..2pi.
pub fn gmst_rad(jd_ut1: f64) -> f64 {
    let d = jd_ut1 - 2451545.0;
    let t = d / 36525.0;
    let deg = 280.46061837 + 360.98564736629 * d + 0.000387933 * t * t
        - t * t * t / 38710000.0;
    deg.to_radians().rem_euclid(TAU)
}

/// Unit vector Earth -> Sun in the Earth-fixed render frame.
///
/// Low-precision Astronomical Almanac solar position: mean longitude and
/// anomaly, ecliptic longitude, obliquity, then RA/Dec minus GMST.
pub fn sun_dir(unix_secs: f64) -> DVec3 {
    let jd = julian_date(unix_secs);
    let n = jd - 2451545.0;
    let l = (280.460 + 0.9856474 * n).rem_euclid(360.0).to_radians();
    let g = (357.528 + 0.9856003 * n).rem_euclid(360.0).to_radians();
    let lambda = l + 1.915f64.to_radians() * g.sin() + 0.020f64.to_radians() * (2.0 * g).sin();
    let eps = (23.439 - 0.0000004 * n).to_radians();
    let ra = (eps.cos() * lambda.sin()).atan2(lambda.cos());
    let dec = (eps.sin() * lambda.sin()).asin();
    let lon = ra - gmst_rad(jd);
    DVec3::new(dec.cos() * lon.sin(), dec.sin(), dec.cos() * lon.cos())
}

/// TEME/ECI position (km) -> Earth-fixed render-frame position, rotating by -gmst.
pub fn eci_to_ecef(r_teme: [f64; 3], gmst: f64) -> DVec3 {
    let (s, c) = gmst.sin_cos();
    let (x, y, z) = (r_teme[0], r_teme[1], r_teme[2]);
    let ex = x * c + y * s;
    let ey = -x * s + y * c;
    DVec3::new(ey, z, ex)
}
