//! Trackpad/mouse navigation state over the orbit camera.
use crate::render3d::Camera;

pub struct Nav { pub cam: Camera, pub home: Camera }

impl Nav {
    pub fn new(cam: Camera) -> Self { Self { cam, home: cam } }
    /// yaw += dx*0.008, pitch += dy*0.008, pitch clamped to [-1.5, 1.5].
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.cam.yaw += dx * 0.008;
        self.cam.pitch = (self.cam.pitch + dy * 0.008).clamp(-1.5, 1.5);
    }
    /// target += right*dx*k + up*dy*k, k = distance*0.002, (right, up) from cam.basis().
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (_, right, up) = self.cam.basis();
        let k = self.cam.distance * 0.002;
        self.cam.target = self.cam.target + right * (dx * k) + up * (dy * k);
    }
    /// distance /= factor, clamped to [1.5, 50].
    pub fn zoom(&mut self, factor: f32) {
        self.cam.distance = (self.cam.distance / factor).clamp(1.5, 50.0);
    }
    /// roll += radians.
    pub fn roll(&mut self, radians: f32) {
        self.cam.roll += radians;
    }
    /// cam = home.
    pub fn reset(&mut self) {
        self.cam = self.home;
    }
    /// Toggle distance between home.distance and home.distance*0.5; orientation and target unchanged.
    pub fn smart_zoom(&mut self) {
        let full = self.home.distance;
        let half = full * 0.5;
        if (self.cam.distance - full).abs() <= (self.cam.distance - half).abs() {
            self.cam.distance = half;
        } else {
            self.cam.distance = full;
        }
    }
}
