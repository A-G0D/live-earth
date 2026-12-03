use gpui_hello::render3d::*;
const A: f32 = 1.5;
fn lum(c: Vec3) -> f32 { c.x + c.y + c.z }

#[test] fn vec_math() {
    let a = Vec3::new(1., 0., 0.); let b = Vec3::new(0., 1., 0.);
    assert_eq!(a.cross(b), Vec3::new(0., 0., 1.));
    assert_eq!(a.dot(b), 0.);
    assert!((Vec3::new(3., 4., 0.).normalize().length() - 1.).abs() < 1e-5);
}
#[test] fn camera_eye_and_basis() {
    let mut c = Camera::default_view();
    assert!(((c.eye() - c.target).length() - c.distance).abs() < 1e-4);
    c.yaw = 0.; c.pitch = 0.; c.roll = 0.; c.target = Vec3::default();
    let e = c.eye(); assert!((e - Vec3::new(0., 0., c.distance)).length() < 1e-4);
    let (f, r, u) = c.basis();
    assert!((f - Vec3::new(0., 0., -1.)).length() < 1e-4);
    assert!((r - Vec3::new(1., 0., 0.)).length() < 1e-4);
    assert!((u - Vec3::new(0., 1., 0.)).length() < 1e-4);
    c.roll = std::f32::consts::FRAC_PI_2;
    let (_, r2, _) = c.basis();
    assert!(r2.dot(Vec3::new(1., 0., 0.)).abs() < 1e-3, "roll 90deg must rotate right off the x axis");
}
#[test] fn ray_center_is_forward() {
    let c = Camera::default_view();
    let (o, d) = c.ray(0., 0., A);
    assert!((o - c.eye()).length() < 1e-4);
    assert!((d - c.basis().0).length() < 1e-4);
}
#[test] fn standard_view_hits() {
    let s = Scene::standard(); let c = Camera::default_view();
    assert_eq!(s.lights.len(), 6);
    assert_eq!(hit(&s, &c, 0., 0., A), Hit::Sphere);
    assert_eq!(hit(&s, &c, 0., 0.99, A), Hit::Sky);
    assert_eq!(hit(&s, &c, 0., -0.99, A), Hit::Sky, "no floor");
    assert_eq!(shade_pixel(&s, &c, 0., -0.99, A), Vec3::default(), "background is black");
}
#[test] fn lights_matter() {
    let mut s = Scene::standard(); let c = Camera::default_view();
    let on = lum(shade_pixel(&s, &c, 0., 0., A));
    for l in &mut s.lights { l.enabled = false; }
    let off = lum(shade_pixel(&s, &c, 0., 0., A));
    assert!(on > 0.05 && off == 0., "zero environmental light: on {on} off {off}");
}
#[test] fn shadows() {
    let s = Scene::standard();
    let down = Light { name: "t", kind: LightKind::Directional { dir: Vec3::new(0., -1., 0.) }, color: Vec3::new(1., 1., 1.), intensity: 1., enabled: true, casts_shadow: true };
    assert!(in_shadow(&s, Vec3::new(0., -1., 0.), &down));
    assert!(!in_shadow(&s, Vec3::new(5., -1., 0.), &down));
    let pt = Light { kind: LightKind::Point { pos: Vec3::new(0., 3., 0.) }, ..down.clone() };
    assert!(in_shadow(&s, Vec3::new(0., -1., 0.), &pt));
    // light between point and sphere: not shadowed
    let near = Light { kind: LightKind::Point { pos: Vec3::new(4., -0.5, 0.) }, ..down };
    assert!(!in_shadow(&s, Vec3::new(5., -1., 0.), &near));
}
#[test] fn render_buffer_and_snapshot() {
    let (w, h) = (480, 320);
    let px = render(&Scene::standard(), &Camera::default_view(), w, h);
    assert_eq!(px.len(), w * h * 4);
    assert!(px.chunks(4).all(|p| p[3] == 255));
    let center = &px[((h / 2) * w + w / 2) * 4..][..4];
    let top = &px[(w / 2) * 4..][..4];
    assert_ne!(center[..3], top[..3]);
    let mut rgba = px.clone(); for p in rgba.chunks_mut(4) { p.swap(0, 2); }
    image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(concat!(env!("CARGO_TARGET_TMPDIR"), "/sphere.png")).unwrap();
}
#[test] fn far_bright_point_light() {
    let s = Scene::standard();
    let f = &s.lights[4];
    assert_eq!(f.name, "Far");
    match f.kind { LightKind::Point { pos } => assert!(pos.length() > 50.), _ => panic!("Far must be a point light") }
    assert!(f.intensity >= 2. && f.enabled);
    assert_eq!(s.ambient, Vec3::default());
}
#[test] fn no_self_shadow_acne() {
    // a convex sphere never shadows a surface point that faces the light (terminator speckle bug)
    let s = Scene::standard();
    let mut seed = 1u32;
    let mut rnd = || { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); (seed >> 8) as f32 / (1u32 << 24) as f32 * 2. - 1. };
    for light in &s.lights {
        for _ in 0..20_000 {
            let n = Vec3::new(rnd(), rnd(), rnd()).normalize();
            let p = s.sphere_center + n * s.sphere_radius;
            let toward = match light.kind { LightKind::Directional { dir } => -dir.normalize(), LightKind::Point { pos } => (pos - p).normalize() };
            if n.dot(toward) > 0. { assert!(!in_shadow(&s, p, light), "acne at n={n:?} light={}", light.name); }
        }
    }
}
#[test] fn no_black_patch_from_any_angle() {
    // zero ambient, but with every light on no visible sphere pixel may be pure black (underside cap bug)
    let s = Scene::standard();
    assert_eq!(s.lights[5].name, "Under");
    for yi in 0..24 { for pi in -5..=5 {
        let mut c = Camera::default_view();
        c.yaw = yi as f32 * 0.2618; c.pitch = pi as f32 * 0.29; c.distance = 2.6;
        for j in 1..40 { for i in 1..40 {
            let (u, v) = (i as f32 / 20. - 1., 1. - j as f32 / 20.);
            if hit(&s, &c, u, v, 1.) != Hit::Sphere { continue; }
            let p = shade_pixel(&s, &c, u, v, 1.);
            assert!(p.x + p.y + p.z > 0.01, "black at yaw {} pitch {} u {u} v {v}", c.yaw, c.pitch);
        }}
    }}
}
