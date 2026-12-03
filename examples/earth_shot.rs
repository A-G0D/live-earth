//! Headless Earth renders: cargo run --release --example earth_shot [unix_time]
use gpui_hello::{earth::*, render3d::Texture, tiles::*};
use std::{path::Path, sync::Arc, time::Instant};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";

fn save(name: &str, buf: &[u8], w: usize, h: usize) {
    let rgba: Vec<u8> = buf.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(format!("target/tmp/earth_{name}.png")).unwrap();
}

fn main() {
    std::fs::create_dir_all("target/tmp").unwrap();
    let t = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1796280629.0);
    let base = Texture::load(Path::new("assets/earth/bmng_dec_21600.jpg")).map(Arc::new).ok();
    let night = Texture::load(Path::new("assets/earth/blackmarble_2016_13500.jpg")).map(Arc::new).ok();
    let stars = Texture::load(Path::new("assets/stars/starmap_2020_16k.exr")).map(Arc::new).ok();
    let daylight = std::env::var("EARTH_DAYLIGHT").map(|v| v == "1").unwrap_or(false);
    let tiles = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    let (w, h) = (1200, 900);
    let views = [
        ("orbit", EarthCam { lat: 20., lon: -40., alt_km: 20000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. }),
        ("city", EarthCam { lat: 37.7749, lon: -122.4194, alt_km: 12., heading_deg: 0., tilt_deg: 0., fov_y_deg: 50. }),
        ("street", EarthCam { lat: 37.80845, lon: -122.41575, alt_km: 0.25, heading_deg: 0., tilt_deg: 0., fov_y_deg: 50. }),
        ("tilt", EarthCam { lat: 37.76, lon: -122.42, alt_km: 3., heading_deg: 20., tilt_deg: 65., fov_y_deg: 50. }),
    ];
    for (name, cam) in views {
        let scene = EarthScene { unix_time: t, base: base.clone(), night: night.clone(), daylight, stars: stars.clone(), imagery: Some(tiles.clone()), star_gain: 1.0 };
        // fetch the tiles this view asks for (a few rounds, newest zoom first)
        for _ in 0..8 {
            let _ = render_earth(&scene, &cam, w, h);
            let want = tiles.take_wanted();
            if want.is_empty() { break; }
            let mut fetched = 0;
            for (z, x, y) in want.into_iter().take(64) {
                if tiles.load_disk(z, x, y) { continue; }
                let out = std::process::Command::new("curl")
                    .args(["-sSfL", "--max-time", "15", "-A", "gpui-hello-globe/0.1", &tile_url(ESRI, z, x, y)])
                    .output();
                if let Ok(o) = out { if o.status.success() && tiles.store_bytes(z, x, y, &o.stdout).is_ok() { fetched += 1; } }
            }
            eprintln!("{name}: fetched {fetched}");
        }
        let t0 = Instant::now();
        let buf = render_earth(&scene, &cam, w, h);
        eprintln!("{name}: {:.1} ms/frame", t0.elapsed().as_secs_f64() * 1e3);
        save(name, &buf, w, h);
    }
}
