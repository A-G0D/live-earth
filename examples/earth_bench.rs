//! Frame time of render_earth at app-sized frames, from cached tiles only (no network).
//! `cargo run --release --example earth_bench [view] [secs]` loops one view for profiling.
use gpui_hello::{earth::*, render3d::Texture, tiles::TileCache};
use std::{path::Path, sync::Arc, time::Instant};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
const GIBS_NIGHT: &str = "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png";

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let base = Texture::load(Path::new("assets/earth/bmng_200412_21600.jpg")).map(Arc::new).ok();
    let night = Texture::load(Path::new("assets/earth/blackmarble_2016_13500.jpg")).map(Arc::new).ok();
    let stars = Texture::load(Path::new("assets/stars/starmap_2020_16k.exr")).map(Arc::new).ok();
    let tiles = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    let nt = Arc::new(TileCache::new("assets/tiles/blackmarble".into(), GIBS_NIGHT, 8, 1500));
    let scene = EarthScene { unix_time: 1796280629.0, base, night, stars, imagery: Some(tiles), night_tiles: std::env::var("NO_NT").is_err().then_some(nt as std::sync::Arc<dyn Imagery>), star_gain: 1.0, ..EarthScene::default() };
    let views = [
        ("orbit", EarthCam { lat: 30., lon: -40., alt_km: 20000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. }),
        ("region", EarthCam { lat: 30.4, lon: -95.6, alt_km: 300., heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. }),
        ("city", EarthCam { lat: 37.7749, lon: -122.4194, alt_km: 12., heading_deg: 0., tilt_deg: 0., fov_y_deg: 50. }),
        ("tilt", EarthCam { lat: 37.76, lon: -122.42, alt_km: 3., heading_deg: 20., tilt_deg: 65., fov_y_deg: 50. }),
    ];
    let (w, h) = (2400, 1500);
    if let Some(name) = a.get(1) {
        let secs: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
        let cam = &views.iter().find(|v| v.0 == name).expect("view").1;
        let _ = render_earth(&scene, cam, w, h);
        // EARTH_PROFILE=1: run macOS `sample` on this process once warm, alongside the loop.
        let prof = std::env::var("EARTH_PROFILE").is_ok().then(|| {
            std::process::Command::new("sample").args([&std::process::id().to_string(), "5", "-file", "target/tmp/render.sample"]).spawn().expect("sample")
        });
        let t0 = Instant::now();
        let mut n = 0;
        while t0.elapsed().as_secs_f64() < secs { std::hint::black_box(render_earth(&scene, cam, w, h)); n += 1; }
        println!("{name}: {:.1} ms/frame over {n}", t0.elapsed().as_secs_f64() * 1e3 / n as f64);
        if let Some(mut p) = prof { let _ = p.wait(); }
        return;
    }
    for (name, cam) in &views {
        let _ = render_earth(&scene, cam, w, h);
        let t = Instant::now();
        for _ in 0..5 { std::hint::black_box(render_earth(&scene, cam, w, h)); }
        println!("{name}: {:.1} ms/frame", t.elapsed().as_secs_f64() * 200.0);
    }
}
