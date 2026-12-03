//! CPU raytracer: one sphere on an infinite ground plane, multi-light Blinn-Phong with hard shadows.
use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self { Self { x, y, z } }
    pub fn dot(self, o: Vec3) -> f32 { todo!() }
    pub fn cross(self, o: Vec3) -> Vec3 { todo!() }
    pub fn length(self) -> f32 { todo!() }
    pub fn normalize(self) -> Vec3 { todo!() }
}
impl Add for Vec3 { type Output = Vec3; fn add(self, o: Vec3) -> Vec3 { todo!() } }
impl Sub for Vec3 { type Output = Vec3; fn sub(self, o: Vec3) -> Vec3 { todo!() } }
impl Mul<f32> for Vec3 { type Output = Vec3; fn mul(self, s: f32) -> Vec3 { todo!() } }
impl Neg for Vec3 { type Output = Vec3; fn neg(self) -> Vec3 { todo!() } }

/// Orbit camera. eye = target + distance * (cos(pitch)*sin(yaw), sin(pitch), cos(pitch)*cos(yaw)).
/// roll rotates right/up around forward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera { pub target: Vec3, pub yaw: f32, pub pitch: f32, pub distance: f32, pub roll: f32, pub fov_y: f32 }

impl Camera {
    /// target origin, yaw 0.6, pitch 0.35, distance 4.5, roll 0, fov_y 45 degrees (radians).
    pub fn default_view() -> Self { todo!() }
    pub fn eye(&self) -> Vec3 { todo!() }
    /// (forward, right, up), unit vectors. forward = eye->target; with roll 0: right = forward x world_up(0,1,0), up = right x forward.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) { todo!() }
    /// Ray (origin, unit dir) through screen point u,v in [-1,1] (v=+1 top), aspect = width/height.
    pub fn ray(&self, u: f32, v: f32, aspect: f32) -> (Vec3, Vec3) { todo!() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind { /// dir = direction the light travels
    Directional { dir: Vec3 }, Point { pos: Vec3 } }

#[derive(Clone, Debug, PartialEq)]
pub struct Light { pub name: &'static str, pub kind: LightKind, pub color: Vec3, pub intensity: f32, pub enabled: bool, pub casts_shadow: bool }

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub sphere_center: Vec3, pub sphere_radius: f32, pub sphere_color: Vec3,
    pub ground_y: f32, pub ground_color: Vec3, pub sky_color: Vec3, pub ambient: Vec3,
    pub lights: Vec<Light>,
}

impl Scene {
    /// Unit sphere at origin, ground at y=-1, exactly 4 lights in this order:
    /// "Key" warm directional (casts shadow), "Fill" cool directional, "Rim" from behind, "Point" point light at (2,3,2) (casts shadow).
    pub fn standard() -> Self { todo!() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit { Sky, Sphere, Ground }

/// What the ray through (u,v) hits first.
pub fn hit(scene: &Scene, cam: &Camera, u: f32, v: f32, aspect: f32) -> Hit { todo!() }
/// True if an enabled-or-not light is blocked by the sphere from point p (shadow ray toward the light).
pub fn in_shadow(scene: &Scene, p: Vec3, light: &Light) -> bool { todo!() }
/// Linear RGB radiance for the ray through (u,v): ambient + sum over enabled lights of Blinn-Phong (shadowed when casts_shadow).
pub fn shade_pixel(scene: &Scene, cam: &Camera, u: f32, v: f32, aspect: f32) -> Vec3 { todo!() }
/// BGRA8 pixels, rows top to bottom, len = width*height*4, alpha 255, simple tonemap + gamma 2.2.
/// Split rows across std::thread::available_parallelism() with std::thread::scope.
pub fn render(scene: &Scene, cam: &Camera, width: usize, height: usize) -> Vec<u8> { todo!() }
