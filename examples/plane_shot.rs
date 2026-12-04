//! Headless: Esri imagery over SFO with a few 3D planes, saved to target/tmp/plane_shot.png.
use gpui_hello::{earth::*, geo::lla_to_xyz, markers::{draw_planes_3d, Plane3d}, tiles::{spawn_fetcher, TileCache}};
use std::{sync::Arc, time::Duration};
const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
fn main() {
    let es = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    spawn_fetcher(es.clone(), "gpui-hello-globe/0.1");
    let scene = EarthScene { daylight: true, imagery: Some(es.clone()), ..EarthScene::default() };
    let cam = EarthCam { lat: 37.600, lon: -122.375, alt_km: 1.5, heading_deg: 20., tilt_deg: 50., fov_y_deg: 50. };
    let (w, h) = (1200, 800);
    let mut buf = render_earth(&scene, &cam, w, h);
    for _ in 0..60 { let n = es.len(); std::thread::sleep(Duration::from_millis(300)); buf = render_earth(&scene, &cam, w, h); if n > 0 && es.len() == n { break; } }
    let p = |lat, lon, alt, hdg, color| Plane3d { pos: lla_to_xyz(lat, lon, alt), heading_deg: hdg, color };
    let planes = [p(37.612, -122.372, 0.5, 118., [255, 200, 40]), p(37.635, -122.39, 1.2, 280., [255, 70, 60]), p(37.615, -122.385, 0.0, 30., [160, 160, 160])];
    let t0 = std::time::Instant::now();
    let n = draw_planes_3d(&mut buf, w, h, &cam, &planes);
    eprintln!("drew {n} planes in {:.2} ms", t0.elapsed().as_secs_f64() * 1e3);
    let rgba: Vec<u8> = buf.chunks(4).flat_map(|q| [q[2], q[1], q[0], 255]).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save("target/tmp/plane_shot.png").unwrap();
}
