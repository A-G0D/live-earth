use gpui_hello::{nav::Nav, render3d::*};
fn flat() -> Camera { Camera { target: Vec3::default(), yaw: 0., pitch: 0., distance: 4., roll: 0., fov_y: 0.8 } }

#[test] fn orbit_and_clamp() {
    let mut n = Nav::new(flat());
    n.orbit(100., 50.);
    assert!((n.cam.yaw - 0.8).abs() < 1e-5 && (n.cam.pitch - 0.4).abs() < 1e-5);
    n.orbit(0., 10_000.); assert!((n.cam.pitch - 1.5).abs() < 1e-5);
    n.orbit(0., -100_000.); assert!((n.cam.pitch + 1.5).abs() < 1e-5);
}
#[test] fn zoom_clamps() {
    let mut n = Nav::new(flat());
    n.zoom(2.); assert!((n.cam.distance - 2.).abs() < 1e-5);
    n.zoom(100.); assert!((n.cam.distance - 1.5).abs() < 1e-5);
    n.zoom(0.0001); assert!((n.cam.distance - 50.).abs() < 1e-5);
}
#[test] fn pan_is_screen_plane() {
    let mut n = Nav::new(Camera { yaw: 0.7, pitch: 0.3, ..flat() });
    let (f, r, u) = n.cam.basis();
    n.pan(100., 40.);
    let d = n.cam.target;
    assert!(d.dot(f).abs() < 1e-4, "pan must not move along view");
    assert!(d.dot(r) > 0. && d.dot(u) > 0.);
    assert!((d.dot(r) - 100. * 4. * 0.002).abs() < 1e-3);
}
#[test] fn roll_reset_smart_zoom() {
    let mut n = Nav::new(flat());
    n.roll(0.5); assert!((n.cam.roll - 0.5).abs() < 1e-6);
    n.orbit(30., 30.); n.zoom(1.7); n.pan(5., 5.);
    n.reset(); assert_eq!(n.cam, flat());
    n.orbit(20., 0.);
    let yaw = n.cam.yaw;
    n.smart_zoom(); assert!((n.cam.distance - 2.).abs() < 1e-5 && n.cam.yaw == yaw);
    n.smart_zoom(); assert!((n.cam.distance - 4.).abs() < 1e-5);
}
