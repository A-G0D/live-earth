//! Trackpad/mouse navigation state over the orbit camera.
use crate::render3d::Camera;

pub struct Nav { pub cam: Camera, pub home: Camera }

impl Nav {
    pub fn new(cam: Camera) -> Self { todo!() }
    /// yaw += dx*0.008, pitch += dy*0.008, pitch clamped to [-1.5, 1.5].
    pub fn orbit(&mut self, dx: f32, dy: f32) { todo!() }
    /// target += right*dx*k + up*dy*k, k = distance*0.002, (right, up) from cam.basis().
    pub fn pan(&mut self, dx: f32, dy: f32) { todo!() }
    /// distance /= factor, clamped to [1.5, 50].
    pub fn zoom(&mut self, factor: f32) { todo!() }
    /// roll += radians.
    pub fn roll(&mut self, radians: f32) { todo!() }
    /// cam = home.
    pub fn reset(&mut self) { todo!() }
    /// Toggle distance between home.distance and home.distance*0.5; orientation and target unchanged.
    pub fn smart_zoom(&mut self) { todo!() }
}
