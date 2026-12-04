//! CPU Earth raytracer: pinhole camera on a sphere, textured globe with
//! day/night lighting, limb glow, and a star background. All geometry is f64.

use crate::geo::{lla_to_xyz, sun_dir, xyz_to_ll, DVec3, EARTH_RADIUS_KM};
use crate::render3d::{Texture, Vec3};
use std::sync::Arc;

/// Nearest positive ray/sphere intersection distance, computed with the
/// numerically stable form (q = -(b + sign(b) sqrt(disc))) so that a ray from a
/// 200 m altitude still resolves its hit to centimetres.
pub fn ray_sphere(o: DVec3, d: DVec3, r: f64) -> Option<f64> {
    let a = d.dot(d);
    let b = d.dot(o);
    let c = o.dot(o) - r * r;
    let disc = b * b - a * c;
    if disc < 0.0 || a == 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let q = -(b + if b >= 0.0 { s } else { -s });
    if q == 0.0 {
        return None;
    }
    let (t0, t1) = (c / q, q / a);
    let (lo, hi) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
    if lo > 0.0 {
        Some(lo)
    } else if hi > 0.0 {
        Some(hi)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EarthCam {
    pub lat: f64,
    pub lon: f64,
    pub alt_km: f64,
    pub heading_deg: f64,
    pub tilt_deg: f64,
    pub fov_y_deg: f64,
}

/// Per-render camera basis. `sup` is world-space screen-up; screen right is
/// forward x screen-up, so heading 0 puts east on the right.
struct View {
    eye: DVec3,
    fwd: DVec3,
    right: DVec3,
    sup: DVec3,
    focal: f64,
    tan_half: f64,
}

impl View {
    fn new(cam: &EarthCam, h: usize) -> View {
        let (lat, lon) = (cam.lat.to_radians(), cam.lon.to_radians());
        let (sl, cl) = lat.sin_cos();
        let (so, co) = lon.sin_cos();
        let up = DVec3::new(cl * so, sl, cl * co);
        let north = DVec3::new(-sl * so, cl, -sl * co);
        let east = DVec3::new(co, 0.0, -so);
        let hd = cam.heading_deg.to_radians();
        let sup = north * hd.cos() + east * hd.sin();
        let tilt = cam.tilt_deg.to_radians();
        let fwd = (-up) * tilt.cos() + sup * tilt.sin();
        // screen-up tilts with the view so it stays perpendicular to fwd
        let sup = sup * tilt.cos() + up * tilt.sin();
        let right = fwd.cross(sup).normalize();
        let tan_half = (cam.fov_y_deg.to_radians() * 0.5).tan();
        View {
            eye: lla_to_xyz(cam.lat, cam.lon, cam.alt_km),
            fwd,
            right,
            sup,
            focal: h as f64 * 0.5 / tan_half,
            tan_half,
        }
    }

    fn ray(&self, px: f64, py: f64, w: usize, h: usize) -> DVec3 {
        let (cx, cy) = (w as f64 * 0.5, h as f64 * 0.5);
        let d = self.fwd * self.focal + self.right * (px - cx) + (-self.sup) * (py - cy);
        d.normalize()
    }
}

impl EarthCam {
    pub fn eye(&self) -> DVec3 {
        lla_to_xyz(self.lat, self.lon, self.alt_km)
    }

    /// Unit view direction through pixel `(px, py)`; +py is downward.
    pub fn ray(&self, px: f64, py: f64, w: usize, h: usize) -> DVec3 {
        View::new(self, h).ray(px, py, w, h)
    }

    /// Pixel coordinates of `p`, or None if it is behind the camera or the
    /// globe blocks the segment from the eye.
    pub fn project(&self, p: DVec3, w: usize, h: usize) -> Option<(f64, f64)> {
        let view = View::new(self, h);
        let v = p - view.eye;
        let z = v.dot(view.fwd);
        if z <= 0.0 {
            return None;
        }
        let dist = v.length();
        if dist == 0.0 {
            return None;
        }
        if let Some(t) = ray_sphere(view.eye, v * (1.0 / dist), EARTH_RADIUS_KM) {
            if t < dist * (1.0 - 1e-9) {
                return None;
            }
        }
        let (cx, cy) = (w as f64 * 0.5, h as f64 * 0.5);
        let x = cx + view.focal * v.dot(view.right) / z;
        let y = cy - view.focal * v.dot(view.sup) / z;
        Some((x, y))
    }
}

/// Linear-RGB 0..1 imagery source, queried in geographic coordinates.
pub trait Imagery: Send + Sync {
    fn sample(&self, lat: f64, lon: f64, m_per_px: f64) -> Option<[f32; 3]>;
}

#[derive(Clone, Default)]
pub struct EarthScene {
    pub unix_time: f64,
    pub base: Option<Arc<Texture>>,
    pub stars: Option<Arc<Texture>>,
    pub imagery: Option<Arc<dyn Imagery>>,
    /// City-lights map (equirectangular linear RGB), shown on the night side.
    pub night: Option<Arc<Texture>>,
    /// Fine night-lights tiles (~600 m/px), used up close instead of the coarse lights map.
    pub night_tiles: Option<Arc<dyn Imagery>>,
    /// Light the whole globe as if the sun were overhead, ignoring the real sun.
    pub daylight: bool,
    pub star_gain: f32,
    /// Frame height that picks imagery detail (0 = the buffer's own); keeps half-res drag frames at full-res LOD.
    pub lod_h: usize,
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn to_vec3(d: DVec3) -> Vec3 {
    Vec3::new(d.x as f32, d.y as f32, d.z as f32)
}

/// Linear -> sRGB u8 through a 16384-entry table; the powf was a top profile entry.
fn srgb(c: f64) -> u8 {
    static T: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let t = T.get_or_init(|| (0..16384).map(|i| srgb_exact(i as f64 / 16383.0)).collect());
    t[(c.clamp(0.0, 1.0) * 16383.0 + 0.5) as usize]
}

fn srgb_exact(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

const SKY: [f64; 3] = [0.3, 0.5, 1.0];

fn shade(scene: &EarthScene, view: &View, sun: DVec3, x: usize, y: usize, w: usize, h: usize) -> [f64; 3] {
    let d = view.ray(x as f64, y as f64, w, h);
    let mut col = [0.0f64; 3];
    match ray_sphere(view.eye, d, EARTH_RADIUS_KM) {
        Some(t) => {
            let p = view.eye + d * t;
            let n = p.normalize();
            let (lat, lon) = xyz_to_ll(p);
            let cosd = d.dot(n).abs().max(0.05);
            let lod_h = if scene.lod_h > 0 { scene.lod_h } else { h };
            let m_per_px = t * (2.0 * view.tan_half / lod_h as f64) * 1000.0 / cosd;

            let tex_lod = |tex: &Texture| {
                let m_per_texel = std::f64::consts::TAU * 6_371_000.0 / tex.width as f64;
                (m_per_px / m_per_texel).log2().max(0.0) as f32
            };
            let k = smoothstep(1000.0, 3000.0, m_per_px);
            let base_at = || {
                let b = scene.base.as_ref()?;
                let c = b.sample(to_vec3(n), tex_lod(b));
                Some([c.x as f64, c.y as f64, c.z as f64])
            };
            // Blend by pixel footprint: imagery where zoomed in, the base texture once a pixel
            // spans kilometres. Each source is sampled only when it carries weight, or as the
            // fallback while a tile is still loading.
            let imagery = if k >= 1.0 && scene.base.is_some() {
                None
            } else {
                scene
                    .imagery
                    .as_ref()
                    .and_then(|img| img.sample(lat, lon, m_per_px))
                    .map(|c| [c[0] as f64, c[1] as f64, c[2] as f64])
            };
            let albedo = match (imagery, if imagery.is_none() || k > 0.0 { base_at() } else { None }) {
                (Some(i), Some(b)) => [
                    i[0] * (1.0 - k) + b[0] * k,
                    i[1] * (1.0 - k) + b[1] * k,
                    i[2] * (1.0 - k) + b[2] * k,
                ],
                (Some(i), None) => i,
                (None, Some(b)) => b,
                (None, None) => [0.05, 0.12, 0.3],
            };
            // Dark pixels are ocean in the Blue Marble texture.
            let water = 1.0 - smoothstep(0.02, 0.06, albedo[0].max(albedo[1]).max(albedo[2]));

            let ns = n.dot(sun);
            // Close up the ground is all daylight, fading into real day/night with the same
            // range the night lights use, so the two hand over without a seam.
            let dl = if scene.daylight { 1.0 } else { 1.0 - smoothstep(150.0, 500.0, m_per_px) };
            let day = dl + (1.0 - dl) * smoothstep(-0.05, 0.1, ns);
            let lit = dl * 1.0
                + (1.0 - dl) * (0.02 + 0.98 * day * ns.max(0.0).powf(0.8) + 0.15 * day);
            // atmosphere: thin at the disc centre, thick toward the limb (long slant path); a flat
            // distance term washed the whole globe out
            let haze = 0.45 * (1.0 - cosd).powi(3) * day;
            for i in 0..3 {
                let c = albedo[i] as f64 * lit;
                col[i] = c * (1.0 - haze) + SKY[i] * haze;
            }
            // Rayleigh in-scatter: a thin blue airlight even over the lit disc, stronger
            // toward the limb where the slant path through the atmosphere is longer.
            let scatter = (0.05 + 0.10 * (1.0 - cosd)) * day * ns.max(0.0).sqrt();
            // Sun glint: a tight specular hot spot on water near the reflection angle.
            let h = (sun - d).normalize();
            let spec = 0.8 * water * day * n.dot(h).max(0.0).powf(300.0) * ns.max(0.0);
            for i in 0..3 {
                col[i] += SKY[i] * scatter + [1.0, 0.95, 0.85][i] * spec;
            }
            if dl < 1.0 {
                let tex = scene.night.as_ref().map(|night| {
                    let c = night.sample(to_vec3(n), tex_lod(night));
                    [c.x as f64, c.y as f64, c.z as f64]
                });
                // The whole-globe map is ~3 km/px; fine tiles (NASA GIBS Black Marble,
                // ~600 m/px) take over below 3 km/px so close-ups are not blocky.
                let tile = if m_per_px < 3000.0 {
                    scene.night_tiles.as_ref().and_then(|t| t.sample(lat, lon, m_per_px)).map(|c| {
                        [c[0] as f64, c[1] as f64, c[2] as f64]
                    })
                } else {
                    None
                };
                let c = match (tex, tile) {
                    (Some(t), Some(ft)) => {
                        let m = 1.0 - smoothstep(1500.0, 3000.0, m_per_px);
                        [t[0] * (1.0 - m) + ft[0] * m, t[1] * (1.0 - m) + ft[1] * m, t[2] * (1.0 - m) + ft[2] * m]
                    }
                    (Some(t), None) => t,
                    (None, Some(ft)) => ft,
                    (None, None) => [0.0; 3],
                };
                if tex.is_some() || tile.is_some() {
                    // The finest lights data is ~600 m/px; magnified further it smears an orange
                    // haze over the ground colour, so fade the lights out (gone at 150 m/px, ~4x magnified).
                    let mut gain = 1.5 * (1.0 - day) * (1.0 - day);
                    gain *= smoothstep(150.0, 500.0, m_per_px);
                    for i in 0..3 {
                        col[i] += c[i] * gain;
                    }
                }
            }
        }
        None => {
            let tc = -view.eye.dot(d);
            if tc > 0.0 {
                let q = view.eye + d * tc;
                let alt = q.length() - EARTH_RADIUS_KM;
                if alt < 80.0 {
                    let k = 1.0 - alt.max(0.0) / 80.0;
                    let day = if scene.daylight {
                        1.0
                    } else {
                        smoothstep(-0.05, 0.1, q.normalize().dot(sun))
                    };
                    let g = 0.8 * k * k * day;
                    for i in 0..3 {
                        col[i] = SKY[i] * g;
                    }
                }
            }
            if let Some(stars) = &scene.stars {
                let s = stars.sample(to_vec3(d), 0.0);
                let g = scene.star_gain as f64;
                for i in 0..3 {
                    col[i] += [s.x, s.y, s.z][i] as f64 * g;
                }
            }
        }
    }
    col
}

/// Render the scene into BGRA rows, splitting work across available cores.
pub fn render_earth(scene: &EarthScene, cam: &EarthCam, w: usize, h: usize) -> Vec<u8> {
    let mut buf = vec![0u8; w * h * 4];
    if w == 0 || h == 0 {
        return buf;
    }
    let view = View::new(cam, h);
    let sun = sun_dir(scene.unix_time);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .max(1)
        .min(h);
    // 8-row chunks pulled on demand: P- and E-cores finish together instead of waiting on the slowest band.
    const CHUNK: usize = 8;
    let work = std::sync::Mutex::new(buf.chunks_mut(CHUNK * w * 4).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let (view, work) = (&view, &work);
            scope.spawn(move || loop {
                let Some((band, out)) = work.lock().unwrap().next() else { break };
                for (i, px) in out.chunks_mut(4).enumerate() {
                    let x = i % w;
                    let y = band * CHUNK + i / w;
                    let c = shade(scene, view, sun, x, y, w, h);
                    px[0] = srgb(c[2]);
                    px[1] = srgb(c[1]);
                    px[2] = srgb(c[0]);
                    px[3] = 255;
                }
            });
        }
    });
    buf
}
