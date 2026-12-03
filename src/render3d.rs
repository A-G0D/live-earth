//! CPU raytracer: one sphere against a black background, multi-light Blinn-Phong with hard shadows.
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
    pub ambient: Vec3,
    pub lights: Vec<Light>,
}

impl Scene {
    /// Unit sphere at origin, no floor, black background, zero ambient, exactly 6 lights in this order:
    /// "Key" warm directional (casts shadow), "Fill" cool directional, "Rim" from behind, "Point" point light at (2,3,2) (casts shadow),
    /// "Far" white point light at (-60,40,80) with intensity 3.0 (casts shadow, no distance falloff),
    /// "Under" soft cool directional traveling upward (0,1,0) at intensity 0.45 (no shadow).
    pub fn standard() -> Self {
        Self {
            sphere_center: Vec3::new(0.0, 0.0, 0.0),
            sphere_radius: 1.0,
            sphere_color: Vec3::new(0.9, 0.35, 0.3),
            ambient: Vec3::new(0.0, 0.0, 0.0),
            lights: vec![
                Light {
                    name: "Key",
                    kind: LightKind::Directional { dir: Vec3::new(-0.5, -1.0, -0.4).normalize() },
                    color: Vec3::new(1.0, 0.9, 0.75),
                    intensity: 1.2,
                    enabled: true,
                    casts_shadow: true,
                },
                Light {
                    name: "Fill",
                    kind: LightKind::Directional { dir: Vec3::new(0.8, -0.3, -0.5).normalize() },
                    color: Vec3::new(0.55, 0.7, 1.0),
                    intensity: 0.55,
                    enabled: true,
                    casts_shadow: false,
                },
                Light {
                    name: "Rim",
                    kind: LightKind::Directional { dir: Vec3::new(0.0, -0.2, 1.0).normalize() },
                    color: Vec3::new(0.85, 0.9, 1.0),
                    intensity: 0.8,
                    enabled: true,
                    casts_shadow: false,
                },
                Light {
                    name: "Point",
                    kind: LightKind::Point { pos: Vec3::new(2.0, 3.0, 2.0) },
                    color: Vec3::new(1.0, 0.95, 0.85),
                    intensity: 1.0,
                    enabled: true,
                    casts_shadow: true,
                },
                Light {
                    name: "Far",
                    kind: LightKind::Point { pos: Vec3::new(-60.0, 40.0, 80.0) },
                    color: Vec3::new(1.0, 1.0, 1.0),
                    intensity: 3.0,
                    enabled: true,
                    casts_shadow: true,
                },
                Light {
                    name: "Under",
                    kind: LightKind::Directional { dir: Vec3::new(0.0, 1.0, 0.0).normalize() },
                    color: Vec3::new(0.6, 0.7, 1.0),
                    intensity: 0.45,
                    enabled: true,
                    casts_shadow: false,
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
            color = color + radiance * ndoth.powf(64.0);
        }
    }
    color
}

/// Linear RGB radiance for the ray through (u,v): black background, otherwise ambient + sum over enabled lights of Blinn-Phong (shadowed when casts_shadow).
pub fn shade_pixel(scene: &Scene, cam: &Camera, u: f32, v: f32, aspect: f32) -> Vec3 {
    let (origin, dir) = cam.ray(u, v, aspect);
    match hit(scene, cam, u, v, aspect) {
        Hit::Sky => Vec3::new(0.0, 0.0, 0.0),
        Hit::Sphere => {
            let t = hit_sphere(origin, dir, scene.sphere_center, scene.sphere_radius)
                .unwrap_or(f32::INFINITY);
            let p = origin + dir * t;
            let normal = (p - scene.sphere_center).normalize();
            shade_surface(scene, dir, p, normal, scene.sphere_color, true)
        }
    }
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
                    let c = shade_pixel(scene, cam, u, v, aspect);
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
