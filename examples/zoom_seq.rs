//! Headless zoom from 20 km to 50 m over Austin TX at night; prints the mean per-pixel
//! change between consecutive frames (spikes = popping/glitches) and saves spike frames.
use gpui_hello::{earth::*, render3d::Texture, tiles::{spawn_fetcher, TileCache}};
use std::{path::Path, sync::Arc, time::Duration};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
const GIBS_NIGHT: &str = "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png";

fn save(name: &str, buf: &[u8], w: usize, h: usize) {
    let rgba: Vec<u8> = buf.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(format!("target/tmp/zoom_{name}.png")).unwrap();
}

fn main() {
    let t: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let night = Texture::load(Path::new("assets/earth/blackmarble_2016_13500.jpg")).map(Arc::new).ok();
    let base = Texture::load(Path::new("assets/earth/bmng_200412_21600.jpg")).map(Arc::new).ok();
    let es = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    let nt = Arc::new(TileCache::new("assets/tiles/blackmarble".into(), GIBS_NIGHT, 8, 1500));
    spawn_fetcher(es.clone(), "gpui-hello-globe/0.1");
    spawn_fetcher(nt.clone(), "gpui-hello-globe/0.1");
    let scene = EarthScene { unix_time: t, base, night, night_tiles: Some(nt.clone()), imagery: Some(es.clone()), star_gain: 1.0, ..EarthScene::default() };
    let (w, h) = (800, 500);
    let mut prev: Option<Vec<u8>> = None;
    for i in 0..48 {
        let alt = 20.0 * (0.05f64 / 20.0).powf(i as f64 / 47.0);
        let cam = EarthCam { lat: 30.27, lon: -97.74, alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. };
        let mut buf = render_earth(&scene, &cam, w, h);
        for _ in 0..20 {
            let n = es.len() + nt.len();
            std::thread::sleep(Duration::from_millis(150));
            if es.len() + nt.len() == n { break; }
            buf = render_earth(&scene, &cam, w, h);
        }
        let lum: f64 = buf.chunks(4).map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0).sum::<f64>() / (w * h) as f64;
        let d = prev.as_ref().map_or(0.0, |p| p.iter().zip(&buf).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / buf.len() as f64);
        println!("{i:2} alt {alt:8.3} km  mean lum {lum:5.1}  delta {d:5.1}");
        if i % 8 == 0 || d > 12.0 { save(&format!("{i:02}"), &buf, w, h); }
        prev = Some(buf);
    }
}
