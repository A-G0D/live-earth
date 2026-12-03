//! CPU raytracer: one matte grey sphere (the moon) against a black background, single-light Blinn-Phong with hard shadows.
use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self { Self { x, y, z } }
    pub fn dot(self, o: Vec3) -> f32 { self.x * o.x + self.y * o.y + self.z * o.z }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn length(self) -> f32 { self.dot(self).sqrt() }
    pub fn normalize(self) -> Vec3 {
        let len = self.length();
        if len > 0.0 { self * (1.0 / len) } else { self }
    }
}
impl Add for Vec3 { type Output = Vec3; fn add(self, o: Vec3) -> Vec3 { Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z) } }
impl Sub for Vec3 { type Output = Vec3; fn sub(self, o: Vec3) -> Vec3 { Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z) } }
impl Mul<f32> for Vec3 { type Output = Vec3; fn mul(self, s: f32) -> Vec3 { Vec3::new(self.x * s, self.y * s, self.z * s) } }
impl Neg for Vec3 { type Output = Vec3; fn neg(self) -> Vec3 { Vec3::new(-self.x, -self.y, -self.z) } }

/// Component-wise product, for modulating an albedo by a light colour.
fn mul3(a: Vec3, b: Vec3) -> Vec3 { Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z) }

/// sRGB 8-bit -> linear f32 lookup table.
fn srgb_lut() -> [f32; 256] {
    let mut t = [0.0f32; 256];
    for (i, slot) in t.iter_mut().enumerate() {
        let c = i as f32 / 255.0;
        *slot = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    }
    t
}

/// Build the next mip level by 2x2 box averaging in linear space. Rows are
/// split across threads; only the previous level and the new one are alive.
fn build_mip(prev: &(usize, usize, Vec<f32>)) -> (usize, usize, Vec<f32>) {
    let (pw, ph) = (prev.0, prev.1);
    let src = &prev.2;
    let nw = (pw / 2).max(1);
    let nh = (ph / 2).max(1);
    let row_len = nw * 3;
    let mut out = vec![0.0f32; row_len * nh];

    let want = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let threads = want.max(1).min(nh);
    let rows_per = (nh + threads - 1) / threads;

    std::thread::scope(|scope| {
        for (chunk_index, chunk) in out.chunks_mut(rows_per * row_len).enumerate() {
            let y_start = chunk_index * rows_per;
            scope.spawn(move || {
                for (ri, row) in chunk.chunks_mut(row_len).enumerate() {
                    let y = y_start + ri;
                    let sy0 = (2 * y).min(ph - 1);
                    let sy1 = (sy0 + 1).min(ph - 1);
                    for x in 0..nw {
                        let sx0 = (2 * x).min(pw - 1);
                        let sx1 = (sx0 + 1).min(pw - 1);
                        let i00 = (sy0 * pw + sx0) * 3;
                        let i10 = (sy0 * pw + sx1) * 3;
                        let i01 = (sy1 * pw + sx0) * 3;
                        let i11 = (sy1 * pw + sx1) * 3;
                        for c in 0..3 {
                            row[x * 3 + c] =
                                0.25 * (src[i00 + c] + src[i10 + c] + src[i01 + c] + src[i11 + c]);
                        }
                    }
                }
            });
        }
    });
    (nw, nh, out)
}

/// Build the mip pyramid for a linear-RGB level 0: the level itself followed by
/// box-averaged halves (in linear space) down to a width of 2.
fn build_mips(width: usize, height: usize, level0: Vec<f32>) -> Vec<(usize, usize, Vec<f32>)> {
    let mut mips = Vec::with_capacity(8);
    mips.push((width, height, level0));
    loop {
        let pw = mips.last().unwrap().0;
        if pw <= 2 { break; }
        let next = build_mip(mips.last().unwrap());
        mips.push(next);
    }
    mips
}

/// Coarse relief map (16-bit heights). Placeholder: `normal` currently returns
/// the sphere normal unchanged; a later change will sample the height field.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightMap {
    pub width: usize,
    pub height: usize,
    pub h: Vec<u16>,
}

impl HeightMap {
    pub fn new(width: usize, height: usize, h: Vec<u16>) -> HeightMap {
        HeightMap { width, height, h }
    }

    /// Load a 16-bit height map image (not implemented yet).
    pub fn load(_path: &std::path::Path) -> Result<HeightMap, String> {
        Err("HeightMap::load is not implemented yet".to_string())
    }

    /// Perturb the sphere normal `dir` by the height gradient. Placeholder that
    /// leaves the normal untouched.
    pub fn normal(&self, dir: Vec3, _scale: f32, _lod: f32) -> Vec3 {
        dir
    }
}

/// Equirectangular sphere texture. `rgb` keeps the sRGB 8-bit level 0 exactly
/// as supplied; `mips` holds linear-RGB levels, with level 0 first.
pub struct Texture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    mips: Vec<(usize, usize, Vec<f32>)>,
}

impl std::fmt::Debug for Texture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Texture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl PartialEq for Texture {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.rgb == other.rgb
    }
}

impl Texture {
    /// Convert the sRGB level-0 pixels to linear RGB and build the mip pyramid,
    /// halving both dimensions (to a minimum of 1) in linear space.
    pub fn new(width: usize, height: usize, rgb: Vec<u8>) -> Texture {
        let n = width * height * 3;
        let lut = srgb_lut();
        let mut level0 = vec![0.0f32; n];
        if n > 0 {
            let want = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1);
            let threads = want.max(1).min(n);
            let chunk = (n + threads - 1) / threads;
            std::thread::scope(|scope| {
                for (out, src) in level0.chunks_mut(chunk).zip(rgb.chunks(chunk)) {
                    let lut = &lut;
                    scope.spawn(move || {
                        for (o, &b) in out.iter_mut().zip(src.iter()) {
                            *o = lut[b as usize];
                        }
                    });
                }
            });
        }

        let mips = build_mips(width, height, level0);
        Texture { width, height, rgb, mips }
    }

    /// Build a texture from linear-RGB float level-0 pixels (HDR, unclamped).
    /// `rgb` is left empty because there is no 8-bit source representation.
    pub fn from_linear(width: usize, height: usize, linear: Vec<f32>) -> Texture {
        let mips = build_mips(width, height, linear);
        Texture { width, height, rgb: Vec::new(), mips }
    }

    /// Number of mip levels, including the full-resolution level 0.
    pub fn levels(&self) -> usize { self.mips.len() }

    /// Bilinear sample in linear RGB. `dir` is a direction in texture space
    /// (equirectangular: lon = atan2(x, z), lat = asin(y)), `lod` the mip level.
    pub fn sample(&self, dir: Vec3, lod: f32) -> Vec3 {
        const PI: f32 = std::f32::consts::PI;
        let dir = dir.normalize();
        let lon = dir.x.atan2(dir.z);
        let lat = dir.y.clamp(-1.0, 1.0).asin();
        let u = 0.5 + lon / (2.0 * PI);
        let v = 0.5 - lat / PI;

        let level = if lod.is_finite() { lod.round().max(0.0) as usize } else { 0 };
        let level = level.min(self.mips.len().saturating_sub(1));
        let (w, h, px) = &self.mips[level];
        let (w, h) = (*w, *h);

        // Texel centers at (i + 0.5) / dim, wrap horizontally, clamp vertically.
        let fx = u * w as f32 - 0.5;
        let fx0 = fx.floor();
        let tx = fx - fx0;
        let x0 = (fx0 as i64).rem_euclid(w as i64) as usize;
        let x1 = (x0 + 1) % w;

        let fy = (v * h as f32 - 0.5).clamp(0.0, (h as f32 - 1.0));
        let fy0 = fy.floor();
        let ty = fy - fy0;
        let y0 = fy0 as usize;
        let y1 = (y0 + 1).min(h - 1);

        let at = |x: usize, y: usize| {
            let i = (y * w + x) * 3;
            Vec3::new(px[i], px[i + 1], px[i + 2])
        };
        let lerp = |a: Vec3, b: Vec3, t: f32| a + (b - a) * t;
        let top = lerp(at(x0, y0), at(x1, y0), tx);
        let bottom = lerp(at(x0, y1), at(x1, y1), tx);
        lerp(top, bottom, ty)
    }

    /// Load an image as an equirectangular texture, caching the decoded pixels
    /// next to it as `<path>.raw`. OpenEXR files are kept as linear float RGB
    /// (use `from_linear`); everything else is converted to sRGB bytes.
    pub fn load(path: &std::path::Path) -> Result<Texture, String> {
        let mut raw_os = path.as_os_str().to_os_string();
        raw_os.push(".raw");
        let raw_path = std::path::PathBuf::from(raw_os);
        let is_exr = path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("exr"))
            .unwrap_or(false);

        if raw_path.exists() {
            if let Some(texture) = read_raw(&raw_path) {
                return Ok(texture);
            }
        }

        let mut reader = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        // The real moon map is 27360x13680, past the default 512 MB cap.
        reader.no_limits();
        let decoded = reader.decode().map_err(|e| e.to_string())?;

        if is_exr {
            let image = decoded.to_rgb32f();
            let (width, height) = (image.width() as usize, image.height() as usize);
            let linear = image.into_raw();
            write_raw_linear(&raw_path, width, height, &linear)?;
            return Ok(Texture::from_linear(width, height, linear));
        }

        let image = decoded.to_rgb8();
        let (width, height) = (image.width() as usize, image.height() as usize);
        let rgb = image.into_raw();
        write_raw(&raw_path, width, height, &rgb)?;
        Ok(Texture::new(width, height, rgb))
    }
}

/// Read a `<image>.raw` cache: magic, u32 LE width, u32 LE height, then pixels.
/// `MOONRGB1` holds sRGB bytes; `MOONRGF1` holds linear f32 RGB.
fn read_raw(path: &std::path::Path) -> Option<Texture> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 16 {
        return None;
    }
    let width = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
    let height = u32::from_le_bytes(data[12..16].try_into().ok()?) as usize;
    let pixels = width.checked_mul(height)?.checked_mul(3)?;
    match &data[0..8] {
        b"MOONRGB1" => {
            let need = 16usize.checked_add(pixels)?;
            if data.len() < need {
                return None;
            }
            Some(Texture::new(width, height, data[16..need].to_vec()))
        }
        b"MOONRGF1" => {
            let need = 16usize.checked_add(pixels.checked_mul(4)?)?;
            if data.len() < need {
                return None;
            }
            let bytes = &data[16..need];
            let mut linear = Vec::with_capacity(pixels);
            for chunk in bytes.chunks_exact(4) {
                linear.push(f32::from_le_bytes(chunk.try_into().ok()?));
            }
            Some(Texture::from_linear(width, height, linear))
        }
        _ => None,
    }
}

fn write_raw(
    path: &std::path::Path,
    width: usize,
    height: usize,
    rgb: &[u8],
) -> Result<(), String> {
    use std::io::Write;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut out = std::io::BufWriter::new(file);
    out.write_all(b"MOONRGB1").map_err(|e| e.to_string())?;
    out.write_all(&(width as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&(height as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(rgb).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

/// Write a `<image>.raw` linear-float cache: magic, u32 LE width, u32 LE height,
/// then f32 LE linear-RGB data.
fn write_raw_linear(
    path: &std::path::Path,
    width: usize,
    height: usize,
    linear: &[f32],
) -> Result<(), String> {
    use std::io::Write;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut out = std::io::BufWriter::new(file);
    out.write_all(b"MOONRGF1").map_err(|e| e.to_string())?;
    out.write_all(&(width as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&(height as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    for value in linear {
        out.write_all(&value.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())
}

/// Orbit camera. eye = target + distance * (cos(pitch)*sin(yaw), sin(pitch), cos(pitch)*cos(yaw)).
/// roll rotates right/up around forward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera { pub target: Vec3, pub yaw: f32, pub pitch: f32, pub distance: f32, pub roll: f32, pub fov_y: f32 }

impl Camera {
    /// target origin, yaw 0.6, pitch 0.35, distance 4.5, roll 0, fov_y 45 degrees (radians).
    pub fn default_view() -> Self {
        Self {
            target: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.5,
            roll: 0.0,
            fov_y: std::f32::consts::FRAC_PI_4,
        }
    }
    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch.cos();
        let offset = Vec3::new(
            cp * self.yaw.sin(),
            self.pitch.sin(),
            cp * self.yaw.cos(),
        ) * self.distance;
        self.target + offset
    }
    /// (forward, right, up), unit vectors. forward = eye->target; with roll 0: right = forward x world_up(0,1,0), up = right x forward.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.eye()).normalize();
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();
        if self.roll == 0.0 {
            (forward, right, up)
        } else {
            // Rodrigues rotation of right/up about forward.
            let (s, c) = self.roll.sin_cos();
            let right_r = right * c - up * s;
            let up_r = up * c + right * s;
            (forward, right_r, up_r)
        }
    }
    /// Ray (origin, unit dir) through screen point u,v in [-1,1] (v=+1 top), aspect = width/height.
    pub fn ray(&self, u: f32, v: f32, aspect: f32) -> (Vec3, Vec3) {
        let (forward, right, up) = self.basis();
        let half = (self.fov_y * 0.5).tan();
        let dir = (forward + right * (u * aspect * half) + up * (v * half)).normalize();
        (self.eye(), dir)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind { /// dir = direction the light travels
    Directional { dir: Vec3 }, Point { pos: Vec3 } }

#[derive(Clone, Debug, PartialEq)]
pub struct Light { pub name: &'static str, pub kind: LightKind, pub color: Vec3, pub intensity: f32, pub enabled: bool, pub casts_shadow: bool }

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub sphere_center: Vec3, pub sphere_radius: f32, pub sphere_color: Vec3,
    /// Weight of the Blinn-Phong specular term; 0 gives a perfectly matte surface.
    pub sphere_specular: f32,
    /// Equirectangular albedo map for the sphere; overrides `sphere_color` when set.
    pub texture: Option<std::sync::Arc<Texture>>,
    /// Rotation of the texture about the sphere's +y axis, in radians.
    pub spin: f32,
    /// Equirectangular star map sampled when a ray misses the sphere.
    pub stars: Option<std::sync::Arc<Texture>>,
    /// Multiplier applied to the sampled star map.
    pub star_gain: f32,
    /// Optional relief (bump) map for the sphere surface.
    pub relief: Option<std::sync::Arc<HeightMap>>,
    /// Strength of the relief displacement.
    pub relief_scale: f32,
    pub ambient: Vec3,
    pub lights: Vec<Light>,
}

impl Scene {
    /// The moon: neutral grey matte unit sphere at origin, no floor, black background, zero ambient,
    /// exactly one light: "Far", a white point light at (-60,40,80) with intensity 3.0
    /// (casts shadow, no distance falloff).
    pub fn standard() -> Self {
        Self {
            sphere_center: Vec3::new(0.0, 0.0, 0.0),
            sphere_radius: 1.0,
            sphere_color: Vec3::new(0.6, 0.6, 0.6),
            sphere_specular: 0.0,
            texture: None,
            spin: 0.0,
            stars: None,
            star_gain: 1.0,
            relief: None,
            relief_scale: 1.0,
            ambient: Vec3::new(0.0, 0.0, 0.0),
            lights: vec![
                Light {
                    name: "Far",
                    kind: LightKind::Point { pos: Vec3::new(-60.0, 40.0, 80.0) },
                    color: Vec3::new(1.0, 1.0, 1.0),
                    intensity: 3.0,
                    enabled: true,
                    casts_shadow: true,
                },
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit { Sky, Sphere }

const EPS: f32 = 1e-4;

/// Nearest positive ray/sphere intersection distance, if any.
fn hit_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let oc = origin - center;
    let b = oc.dot(dir);
    let c = oc.dot(oc) - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 { return None; }
    let t = -b - disc.sqrt();
    if t > EPS { Some(t) } else { None }
}

/// What the ray through (u,v) hits: the sphere, if any; otherwise the (black) background.
pub fn hit(scene: &Scene, cam: &Camera, u: f32, v: f32, aspect: f32) -> Hit {
    let (origin, dir) = cam.ray(u, v, aspect);
    match hit_sphere(origin, dir, scene.sphere_center, scene.sphere_radius) {
        Some(_) => Hit::Sphere,
        None => Hit::Sky,
    }
}

/// True if an enabled-or-not light is blocked by the sphere from point p (shadow ray toward the light).
pub fn in_shadow(scene: &Scene, p: Vec3, light: &Light) -> bool {
    let (toward, max_dist) = match light.kind {
        LightKind::Directional { dir } => ((-dir).normalize(), f32::INFINITY),
        LightKind::Point { pos } => {
            let v = pos - p;
            let d = v.length();
            if d <= EPS { return false; }
            (v * (1.0 / d), d)
        }
    };
    let oc = p - scene.sphere_center;
    let b = oc.dot(toward);
    let c = oc.dot(oc) - scene.sphere_radius * scene.sphere_radius;
    // A point on (or inside) the surface is not shadowed by this convex sphere:
    // its own lit side is never occluded by itself. Without this, float noise puts
    // t_exit just above EPS near the terminator and speckles the lit surface.
    // Only points facing the light are treated as self-hits (Blinn-Phong already
    // zeroes N.L <= 0, and a back-facing surface point is still occluded).
    if c <= 1e-4 * scene.sphere_radius * scene.sphere_radius && oc.dot(toward) > 0.0 {
        return false;
    }
    let disc = b * b - c;
    if disc <= 0.0 { return false; }
    let root = disc.sqrt();
    let t_enter = -b - root;
    let t_exit = -b + root;
    // Any part of the sphere must lie along the shadow segment (EPS, limit).
    t_exit > EPS && t_enter < max_dist
}

/// Blinn-Phong lighting at a surface point.
fn shade_surface(
    scene: &Scene,
    dir: Vec3,
    p: Vec3,
    normal: Vec3,
    albedo: Vec3,
    specular: bool,
) -> Vec3 {
    let mut color = mul3(scene.ambient, albedo);
    let view = -dir;
    for light in &scene.lights {
        if !light.enabled { continue; }
        let toward = match light.kind {
            LightKind::Directional { dir } => (-dir).normalize(),
            LightKind::Point { pos } => (pos - p).normalize(),
        };
        let ndotl = normal.dot(toward);
        if ndotl <= 0.0 { continue; }
        if light.casts_shadow && in_shadow(scene, p, light) { continue; }
        let radiance = light.color * light.intensity;
        color = color + mul3(albedo, radiance) * ndotl;
        if specular {
            let half = (toward + view).normalize();
            let ndoth = normal.dot(half).max(0.0);
            color = color + radiance * scene.sphere_specular * ndoth.powf(64.0);
        }
    }
    color
}

/// Linear RGB radiance for the ray through (u,v): black background, otherwise ambient + sum over enabled lights of Blinn-Phong (shadowed when casts_shadow).
/// Uses mip level 0 for a textured sphere; `render` calls `shade_pixel_lod` with the pixel footprint.
pub fn shade_pixel(scene: &Scene, cam: &Camera, u: f32, v: f32, aspect: f32) -> Vec3 {
    shade_pixel_at(scene, cam, u, v, aspect, None)
}

/// Like `shade_pixel`, but selects the texture mip level from the pixel footprint.
/// `pixel_height` is the render target height in pixels; when it is 0 no LOD is
/// applied. Larger mip levels are chosen as the sphere surface recedes or turns away.
pub fn shade_pixel_lod(
    scene: &Scene,
    cam: &Camera,
    u: f32,
    v: f32,
    aspect: f32,
    pixel_height: usize,
) -> Vec3 {
    shade_pixel_at(scene, cam, u, v, aspect, Some(pixel_height))
}

fn shade_pixel_at(
    scene: &Scene,
    cam: &Camera,
    u: f32,
    v: f32,
    aspect: f32,
    pixel_height: Option<usize>,
) -> Vec3 {
    let (origin, dir) = cam.ray(u, v, aspect);
    let Some(t) = hit_sphere(origin, dir, scene.sphere_center, scene.sphere_radius) else {
        let Some(stars) = &scene.stars else {
            return Vec3::new(0.0, 0.0, 0.0);
        };
        let lod = match pixel_height {
            Some(height) if height > 0 && stars.width > 0 => {
                let pixel_angle =
                    2.0 * (cam.fov_y * 0.5).tan() / height as f32;
                let texel_angle = 2.0 * std::f32::consts::PI / stars.width as f32;
                (pixel_angle / texel_angle).log2()
            }
            _ => 0.0,
        };
        return stars.sample(dir, lod) * scene.star_gain;
    };
    let p = origin + dir * t;
    let normal = (p - scene.sphere_center).normalize();
    let albedo = match &scene.texture {
        Some(texture) => {
            let lod = match pixel_height {
                Some(height) if height > 0 && texture.width > 0 => {
                    // World-space size of one pixel at this hit, stretched by the
                    // viewing angle, over the world-space size of one texel.
                    let pixel_world =
                        t * 2.0 * (cam.fov_y * 0.5).tan() / height as f32 / normal.dot(-dir).max(0.2);
                    let texel_world =
                        2.0 * std::f32::consts::PI * scene.sphere_radius / texture.width as f32;
                    (pixel_world / texel_world).log2()
                }
                _ => 0.0,
            };
            // Rotate the sphere-local normal by -spin about +y so the texture
            // appears to turn with the surface.
            let c = scene.spin.cos();
            let s = scene.spin.sin();
            let tex_dir = Vec3::new(
                normal.x * c - normal.z * s,
                normal.y,
                normal.x * s + normal.z * c,
            );
            texture.sample(tex_dir, lod)
        }
        None => scene.sphere_color,
    };
    shade_surface(scene, dir, p, normal, albedo, true)
}

fn tonemap_gamma(c: f32) -> u8 {
    let x = c.max(0.0);
    let mapped = x / (1.0 + x); // Reinhard
    (mapped.powf(1.0 / 2.2).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// BGRA8 pixels, rows top to bottom, len = width*height*4, alpha 255, simple tonemap + gamma 2.2.
/// Split rows across std::thread::available_parallelism() with std::thread::scope.
pub fn render(scene: &Scene, cam: &Camera, width: usize, height: usize) -> Vec<u8> {
    let mut buf = vec![0u8; width * height * 4];
    if width == 0 || height == 0 { return buf; }

    let aspect = width as f32 / height as f32;
    let want = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let threads = want.max(1).min(height);
    let rows_per = (height + threads - 1) / threads;

    std::thread::scope(|scope| {
        for (chunk_index, chunk) in buf.chunks_mut(rows_per * width * 4).enumerate() {
            let row_start = chunk_index * rows_per;
            scope.spawn(move || {
                for (i, px) in chunk.chunks_mut(4).enumerate() {
                    let y = row_start + i / width;
                    let x = i % width;
                    let u = 2.0 * (x as f32 + 0.5) / width as f32 - 1.0;
                    let v = 1.0 - 2.0 * (y as f32 + 0.5) / height as f32;
                    let c = shade_pixel_lod(scene, cam, u, v, aspect, height);
                    px[0] = tonemap_gamma(c.z); // B
                    px[1] = tonemap_gamma(c.y); // G
                    px[2] = tonemap_gamma(c.x); // R
                    px[3] = 255;
                }
            });
        }
    });
    buf
}
