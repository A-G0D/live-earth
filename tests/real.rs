use gpui_hello::render3d::*;
use std::sync::Arc;

fn tex(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Texture {
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h { for x in 0..w { rgb.extend_from_slice(&f(x, y)); } }
    Texture::new(w, h, rgb)
}
fn cam_at_light(s: &Scene) -> Camera {
    let LightKind::Point { pos } = s.lights[0].kind else { panic!() };
    let d = pos.normalize();
    let mut c = Camera::default_view();
    c.yaw = d.x.atan2(d.z); c.pitch = d.y.asin(); c.distance = 4.;
    c
}
fn lum(c: Vec3) -> f32 { c.x + c.y + c.z }

#[test] fn spin_rotates_surface() {
    // east half (+x) blue, west half red; camera on +z looks at lon 0 boundary, so use +x view
    let mut s = Scene::standard();
    s.texture = Some(Arc::new(tex(16, 8, |x, _| if x >= 8 { [0, 0, 255] } else { [255, 0, 0] })));
    s.lights[0].kind = LightKind::Point { pos: Vec3::new(80., 0., 0.) };
    let c = cam_at_light(&s);
    let a = shade_pixel(&s, &c, 0., 0., 1.);
    assert!(a.z > a.x, "unspun: +x shows east (blue) {a:?}");
    s.spin = std::f32::consts::PI;
    let b = shade_pixel(&s, &c, 0., 0., 1.);
    assert!(b.x > b.z, "spun by pi: +x shows west (red) {b:?}");
}

#[test] fn full_moon_has_no_strong_limb_darkening() {
    let s = Scene::standard();
    let c = cam_at_light(&s);
    let center = lum(shade_pixel(&s, &c, 0., 0., 1.));
    let mut edge = 0.;
    for i in 0..1000 {
        let u = i as f32 / 1000.;
        if matches!(hit(&s, &c, u, 0., 1.), Hit::Sky) { edge = u; break; }
    }
    assert!(edge > 0.05, "found the limb");
    let near_limb = lum(shade_pixel(&s, &c, 0.85 * edge, 0., 1.));
    assert!(near_limb / center > 0.8, "Lommel-Seeliger-like: limb/center = {}", near_limb / center);
}

#[test] fn heightmap_slope_tilts_normal() {
    let w = 64; let h = 32;
    let ramp: Vec<u16> = (0..w * h).map(|i| ((i % w) * 1024) as u16).collect(); // rises to the east
    let m = HeightMap::new(w, h, ramp);
    let d = Vec3::new(0., 0., 1.);
    let n = m.normal(d, 1.0, 0.);
    assert!(n.x < -0.001, "uphill east -> normal leans west: {n:?}");
    let flat = HeightMap::new(w, h, vec![30000; w * h]);
    let f = flat.normal(d, 1.0, 0.);
    assert!((f - d).length() < 1e-5, "flat map keeps the sphere normal: {f:?}");
}

#[test] fn flat_relief_changes_nothing_and_bumps_change_shading() {
    let mut s = Scene::standard();
    let c = Camera::default_view();
    let base = shade_pixel(&s, &c, 0.1, 0.05, 1.);
    s.relief = Some(Arc::new(HeightMap::new(64, 32, vec![30000; 64 * 32])));
    let same = shade_pixel(&s, &c, 0.1, 0.05, 1.);
    assert!((base - same).length() < 1e-4);
    s.relief = Some(Arc::new(HeightMap::new(64, 32, (0..64 * 32).map(|i| ((i * 7919) % 65536) as u16).collect())));
    s.relief_scale = 50.;
    let bumpy = shade_pixel(&s, &c, 0.1, 0.05, 1.);
    assert!((base - bumpy).length() > 1e-3, "{base:?} vs {bumpy:?}");
}

#[test] fn stars_light_the_sky() {
    let mut s = Scene::standard();
    let c = Camera::default_view();
    let (u, v) = (0.95, 0.95); // a corner, off the sphere
    assert!(matches!(hit(&s, &c, u, v, 1.), Hit::Sky));
    assert!(lum(shade_pixel(&s, &c, u, v, 1.)) == 0., "no star map -> black");
    s.stars = Some(Arc::new(Texture::from_linear(8, 4, vec![2.0; 8 * 4 * 3])));
    s.star_gain = 0.5;
    let p = shade_pixel(&s, &c, u, v, 1.);
    assert!((p.x - 1.0).abs() < 0.01, "sky = star texel * gain: {p:?}");
}

#[test] fn heightmap_loads_16bit_tiff() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("hload");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("h.tif");
    image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::from_fn(16, 8, |x, y| image::Luma([(x * 1000 + y) as u16])).save(&src).unwrap();
    let m = HeightMap::load(&src).unwrap();
    assert_eq!((m.width, m.height), (16, 8));
    assert_eq!(m.h[3 * 16 + 5], 5003);
}

#[test] fn exr_loads_as_linear_float() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exrload");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("s.exr");
    image::Rgb32FImage::from_fn(8, 4, |_, _| image::Rgb([3.0, 0.5, 0.25])).save(&src).unwrap();
    let t = Texture::load(&src).unwrap();
    let c = t.sample(Vec3::new(0., 0., 1.), 0.);
    assert!((c.x - 3.0).abs() < 1e-3 && (c.z - 0.25).abs() < 1e-3, "HDR kept linear, unclamped: {c:?}");
}
