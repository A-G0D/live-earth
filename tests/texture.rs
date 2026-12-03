use gpui_hello::render3d::*;
use std::sync::Arc;

fn tex(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Texture {
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h { for x in 0..w { rgb.extend_from_slice(&f(x, y)); } }
    Texture::new(w, h, rgb)
}
fn close(a: Vec3, b: Vec3) -> bool { (a - b).length() < 0.02 }

#[test] fn uniform_sample_is_linear_color() {
    let t = tex(16, 8, |_, _| [255, 128, 0]);
    let c = t.sample(Vec3::new(0.3, 0.2, 0.9).normalize(), 0.);
    // sRGB 128 -> ~0.216 linear
    assert!(close(c, Vec3::new(1.0, 0.216, 0.0)), "{c:?}");
}
#[test] fn equirect_orientation() {
    // lon 0 at +z (u=0.5), east (+lon) toward +x, north pole at row 0
    let t = tex(8, 4, |x, y| if y == 0 { [0, 255, 0] } else if x >= 4 { [0, 0, 255] } else { [255, 0, 0] });
    assert!(close(t.sample(Vec3::new(1., 0., 0.), 0.), Vec3::new(0., 0., 1.)), "+x is east half");
    assert!(close(t.sample(Vec3::new(-1., 0., 0.), 0.), Vec3::new(1., 0., 0.)), "-x is west half");
    assert!(close(t.sample(Vec3::new(0., 1., 0.), 0.), Vec3::new(0., 1., 0.)), "+y is north pole row");
}
#[test] fn mip_levels_average() {
    let t = tex(64, 32, |x, y| if (x + y) % 2 == 0 { [255, 255, 255] } else { [0, 0, 0] });
    assert_eq!(t.levels(), 6, "64x32 -> 64,32,16,8,4,2 wide");
    let c = t.sample(Vec3::new(0.2, 0.1, 0.97).normalize(), 3.);
    assert!((c.x - 0.5).abs() < 0.05, "coarse level averages in linear space: {c:?}");
}
#[test] fn textured_sphere_takes_texture_color() {
    let mut s = Scene::standard();
    s.texture = Some(Arc::new(tex(16, 8, |_, _| [0, 0, 255])));
    // camera on the lit side
    let LightKind::Point { pos } = s.lights[0].kind else { panic!() };
    let d = pos.normalize();
    let mut c = Camera::default_view();
    c.yaw = d.x.atan2(d.z); c.pitch = d.y.asin(); c.distance = 4.;
    let p = shade_pixel(&s, &c, 0., 0., 1.);
    assert!(p.z > 0.05 && p.x < 0.01 && p.y < 0.01, "{p:?}");
}
#[test] fn load_builds_and_reuses_cache() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("texload");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("m.tif");
    image::RgbImage::from_fn(32, 16, |x, y| image::Rgb([x as u8 * 8, y as u8 * 16, 7])).save(&src).unwrap();
    let a = Texture::load(&src).unwrap();
    assert_eq!((a.width, a.height), (32, 16));
    let cache = dir.join("m.tif.raw");
    assert!(cache.exists(), "first load writes <path>.raw");
    std::fs::remove_file(&src).unwrap();
    let b = Texture::load(&src).unwrap();
    assert_eq!(a.rgb, b.rgb, "second load comes from the cache");
}
