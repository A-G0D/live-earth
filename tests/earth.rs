use gpui_hello::earth::*;
use gpui_hello::geo::*;
use std::sync::{Arc, Mutex};

const W: usize = 160;
const H: usize = 120;
fn cam(lat: f64, lon: f64, alt: f64) -> EarthCam {
    EarthCam { lat, lon, alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. }
}
fn px(buf: &[u8], x: usize, y: usize) -> [u8; 3] { let i = (y * W + x) * 4; [buf[i + 2], buf[i + 1], buf[i]] } // BGRA

#[test] fn street_level_center_ray_is_cm_exact() {
    let c = cam(37.7749, -122.4194, 0.2);
    let d = c.ray(W as f64 / 2., H as f64 / 2., W, H);
    let t = ray_sphere(c.eye(), d, EARTH_RADIUS_KM).expect("hits ground");
    assert!((t - 0.2).abs() < 1e-6, "{t}");
    let (lat, lon) = xyz_to_ll(c.eye() + d * t);
    assert!((lat - 37.7749).abs() < 1e-7 && (lon + 122.4194).abs() < 1e-7, "{lat} {lon}");
}
#[test] fn heading_zero_is_north_up() {
    let c = cam(10., 20., 1.0);
    let (x, y) = c.project(lla_to_xyz(10., 20., 0.), W, H).expect("target visible");
    assert!((x - W as f64 / 2.).abs() < 0.5 && (y - H as f64 / 2.).abs() < 0.5, "{x} {y}");
    let (_, yn) = c.project(lla_to_xyz(10.001, 20., 0.), W, H).unwrap();
    assert!(yn < H as f64 / 2. - 1., "north must be up: {yn}");
    let (xe, _) = c.project(lla_to_xyz(10., 20.001, 0.), W, H).unwrap();
    assert!(xe > W as f64 / 2. + 1., "east must be right: {xe}");
    let c2 = EarthCam { heading_deg: 90., ..c };
    let (_, ye) = c2.project(lla_to_xyz(10., 20.001, 0.), W, H).unwrap();
    assert!(ye < H as f64 / 2. - 1., "heading 90 puts east up: {ye}");
}
#[test] fn far_side_is_occluded() {
    let c = cam(0., 0., 20000.);
    assert!(c.project(lla_to_xyz(0., 180., 0.), W, H).is_none());
    assert!(c.project(lla_to_xyz(0., 0., 400.), W, H).is_some()); // a satellite overhead
}
#[test] fn day_brighter_than_night_and_space_dark() {
    let t = 1782043200.; // 2026-06-21 12:00 UTC
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let scene = EarthScene { unix_time: t, ..EarthScene::default() };
    let day = render_earth(&scene, &cam(slat, slon, 20000.), W, H);
    let night = render_earth(&scene, &cam(-slat, slon + 180., 20000.), W, H);
    let lum = |p: [u8; 3]| p.iter().map(|&v| v as u32).sum::<u32>();
    assert_eq!(day.len(), W * H * 4);
    let (d, n) = (lum(px(&day, W / 2, H / 2)), lum(px(&night, W / 2, H / 2)));
    assert!(d > 5 * n.max(1), "day {d} night {n}");
    assert!(lum(px(&day, 0, 0)) < 30, "corner should be space: {:?}", px(&day, 0, 0));
}
struct Red(Mutex<Vec<f64>>);
impl Imagery for Red {
    fn sample(&self, _lat: f64, _lon: f64, m_per_px: f64) -> Option<[f32; 3]> {
        self.0.lock().unwrap().push(m_per_px);
        Some([1., 0., 0.])
    }
}
#[test] fn imagery_is_used_with_pixel_footprint() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let red = Arc::new(Red(Mutex::new(vec![])));
    let scene = EarthScene { unix_time: t, imagery: Some(red.clone()), ..EarthScene::default() };
    let img = render_earth(&scene, &cam(slat, slon, 0.2), W, H);
    let p = px(&img, W / 2, H / 2);
    assert!(p[0] as u32 > 2 * p[1] as u32 + 20, "{p:?}");
    // 0.2 km * 2 tan(30deg) / 120 px = ~1.92 m per pixel at the center
    let v = red.0.lock().unwrap();
    let mid = { let mut s = v.clone(); s.sort_by(|a, b| a.partial_cmp(b).unwrap()); s[0] };
    assert!(mid > 0.9 && mid < 3.9, "min footprint {mid}");
}

fn solid_tex(r: u8, g: u8, b: u8) -> Arc<gpui_hello::render3d::Texture> {
    Arc::new(gpui_hello::render3d::Texture::new(64, 32, [r, g, b].repeat(64 * 32)))
}
#[test] fn night_lights_show_on_dark_side_only() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let scene = EarthScene { unix_time: t, night: Some(solid_tex(230, 180, 90)), ..EarthScene::default() };
    let n = render_earth(&scene, &cam(-slat, slon + 180., 20000.), W, H);
    let p = px(&n, W / 2, H / 2);
    assert!(p[0] > 60 && p[0] > p[1] && p[1] > p[2], "night lights warm and visible: {p:?}");
    let plain = EarthScene { unix_time: t, ..EarthScene::default() };
    let d1 = render_earth(&scene, &cam(slat, slon, 20000.), W, H);
    let d0 = render_earth(&plain, &cam(slat, slon, 20000.), W, H);
    let (a, b) = (px(&d1, W / 2, H / 2), px(&d0, W / 2, H / 2));
    for i in 0..3 { assert!((a[i] as i32 - b[i] as i32).abs() <= 3, "no lights at noon: {a:?} vs {b:?}"); }
}
#[test] fn daylight_mode_lights_everything() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let c = cam(-slat, slon + 180., 20000.);
    let red = Arc::new(Red(Mutex::new(vec![])));
    let real = EarthScene { unix_time: t, imagery: Some(red.clone()), ..EarthScene::default() };
    let day = EarthScene { daylight: true, ..real.clone() };
    let (a, b) = (px(&render_earth(&real, &c, W, H), W / 2, H / 2), px(&render_earth(&day, &c, W, H), W / 2, H / 2));
    assert!(b[0] > 150 && b[0] as u32 > 4 * a[0] as u32 + 10, "daylight {b:?} vs real {a:?}");
}

// Disc radius at 20000 km altitude with fov 60 over 120 px is ~26 px; probe at half that.
const HALF_R: usize = 13;
fn lum3(p: [u8; 3]) -> u32 { p.iter().map(|&v| v as u32).sum() }

#[test] fn base_texture_wins_when_far_imagery_when_near() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let red = Arc::new(Red(Mutex::new(vec![])));
    let scene = EarthScene { unix_time: t, imagery: Some(red), base: Some(solid_tex(40, 160, 60)), ..EarthScene::default() };
    let far = px(&render_earth(&scene, &cam(slat, slon, 20000.), W, H), W / 2 + HALF_R, H / 2);
    assert!(far[1] as u32 > far[0] as u32 + 30, "far view should show the base texture (green): {far:?}");
    let near = px(&render_earth(&scene, &cam(slat, slon, 0.2), W, H), W / 2, H / 2);
    assert!(near[0] as u32 > near[1] as u32 + 30, "near view should show imagery (red): {near:?}");
}

#[test] fn sun_glint_on_dark_ocean() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let scene = EarthScene { unix_time: t, base: Some(solid_tex(2, 5, 20)), ..EarthScene::default() };
    let img = render_earth(&scene, &cam(slat, slon, 20000.), W, H);
    let (c, off) = (lum3(px(&img, W / 2, H / 2)), lum3(px(&img, W / 2 + HALF_R, H / 2)));
    assert!(c > 2 * off.max(1), "glint at the sub-solar point: centre {c} vs off-centre {off}");
    // land (bright albedo) gets no specular hot spot
    let land = EarthScene { base: Some(solid_tex(150, 120, 80)), ..scene.clone() };
    let img = render_earth(&land, &cam(slat, slon, 20000.), W, H);
    let (c, off) = (lum3(px(&img, W / 2, H / 2)), lum3(px(&img, W / 2 + HALF_R, H / 2)));
    assert!(c < off * 3 / 2, "no glint on land: centre {c} vs off-centre {off}");
}

#[test] fn atmosphere_turns_dark_ground_blue() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let scene = EarthScene { unix_time: t, base: Some(solid_tex(8, 8, 8)), ..EarthScene::default() };
    let p = px(&render_earth(&scene, &cam(slat, slon, 20000.), W, H), W / 2 + HALF_R, H / 2);
    assert!(p[2] as u32 > p[0] as u32 + 15 && p[2] > p[1], "lit dark ground should read blue: {p:?}");
    // night side stays dark: no scattering without sun
    let n = px(&render_earth(&scene, &cam(-slat, slon + 180., 20000.), W, H), W / 2, H / 2);
    assert!(lum3(n) < 20, "night side should stay dark: {n:?}");
}

#[test]
fn tilted_view_spans_exactly_fov() {
    // Screen up must stay perpendicular to the view direction when tilted.
    for tilt in [0.0, 45.0, 80.0] {
        let c = EarthCam { lat: 10.0, lon: 20.0, alt_km: 1.0, heading_deg: 30.0, tilt_deg: tilt, fov_y_deg: 60.0 };
        let (w, h) = (400usize, 300usize);
        let top = c.ray(200.0, 0.0, w, h);
        let bot = c.ray(200.0, 300.0, w, h);
        let ang = top.dot(bot).clamp(-1.0, 1.0).acos().to_degrees();
        assert!((ang - 60.0).abs() < 0.01, "tilt {tilt}: {ang}");
    }
}

struct Grey(f32);
impl Imagery for Grey {
    fn sample(&self, _lat: f64, _lon: f64, _m: f64) -> Option<[f32; 3]> { Some([self.0; 3]) }
}
#[test] fn night_lights_leave_no_tint_up_close() {
    // The finest lights data is ~600 m/px; magnified past ~4x it smears an orange
    // haze over the imagery, so below ~150 m/px the lights fade out entirely.
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    for alt in [0.2, 1.5, 15.0] { // ~2, ~14 and ~144 m/px on this 120 px frame
        let shot = |night| {
            let scene = EarthScene { unix_time: t, night, imagery: Some(Arc::new(Grey(0.3))), ..EarthScene::default() };
            px(&render_earth(&scene, &cam(-slat, slon + 180., alt), W, H), W / 2, H / 2)
        };
        let (lit, plain) = (shot(Some(solid_tex(230, 180, 90))), shot(None));
        for i in 0..3 { assert!((lit[i] as i32 - plain[i] as i32).abs() <= 3, "alt {alt}: tint {lit:?} vs {plain:?}"); }
    }
    // regional view (~110 m/px on a 2000 px tall frame at 300 km) still shows the lights
    let scene = EarthScene { unix_time: t, night: Some(solid_tex(230, 180, 90)), ..EarthScene::default() };
    let p = px(&render_earth(&scene, &cam(-slat, slon + 180., 300.), W, H), W / 2, H / 2);
    assert!(p[0] > 60 && p[0] > p[2], "regional lights visible: {p:?}");
}

#[test] fn half_res_frame_keeps_full_res_imagery_detail() {
    // Imagery that records the finest m_per_px it was asked for.
    struct Probe(std::sync::Mutex<f64>);
    impl gpui_hello::earth::Imagery for Probe {
        fn sample(&self, _: f64, _: f64, m: f64) -> Option<[f32; 3]> { let mut g = self.0.lock().unwrap(); *g = g.min(m); Some([0.5; 3]) }
    }
    let run = |rh: usize, lod_h: usize| {
        let p = Arc::new(Probe(std::sync::Mutex::new(f64::INFINITY)));
        let scene = EarthScene { imagery: Some(p.clone()), lod_h, ..EarthScene::default() };
        render_earth(&scene, &cam(37.77, -122.42, 2.0), rh * 3 / 2, rh);
        let m = *p.0.lock().unwrap(); m
    };
    let full = run(200, 0);
    let half = run(100, 200);
    assert!((half / full - 1.0).abs() < 0.05, "full {full} half {half}");
}

#[test] fn fine_night_tiles_replace_coarse_lights_map_up_close() {
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let blue = solid_tex(20, 40, 230);
    let red: Arc<dyn Imagery> = Arc::new(Red(Mutex::new(vec![])));
    let scene = EarthScene { unix_time: t, night: Some(blue.clone()), night_tiles: Some(red), ..EarthScene::default() };
    let close = px(&render_earth(&scene, &cam(-slat, slon + 180., 50.), W, H), W / 2, H / 2);
    assert!(close[0] > 40 && close[0] > 2 * close[2], "close: tiles win {close:?}");
    let far = px(&render_earth(&scene, &cam(-slat, slon + 180., 20000.), W, H), W / 2, H / 2);
    assert!(far[2] > 40 && far[2] > 2 * far[0], "far: whole-globe map {far:?}");
}

#[test] fn close_up_is_uniform_daylight() {
    // Once night lights fade out (< 150 m/px) day/night shading goes too: close-up ground
    // renders exactly as daylight mode, so the night side is not a dark smear.
    let t = 1782043200.;
    let (slat, slon) = xyz_to_ll(sun_dir(t));
    let shot = |daylight, alt| {
        let scene = EarthScene { unix_time: t, daylight, imagery: Some(Arc::new(Grey(0.3))), ..EarthScene::default() };
        px(&render_earth(&scene, &cam(-slat, slon + 180., alt), W, H), W / 2, H / 2)
    };
    let (real, day) = (shot(false, 15.0), shot(true, 15.0)); // ~144 m/px
    for i in 0..3 { assert!((real[i] as i32 - day[i] as i32).abs() <= 6, "close-up {real:?} vs daylight {day:?}"); }
    let (real, day) = (shot(false, 300.0), shot(true, 300.0)); // ~2.9 km/px: real night
    assert!(lum3(real) * 3 < lum3(day), "far night side stays dark: {real:?} vs {day:?}");
}
