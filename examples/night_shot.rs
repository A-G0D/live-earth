//! Headless night view near Houston: whole-globe lights map vs GIBS Black Marble tiles.
use gpui_hello::{earth::*, render3d::Texture, tiles::{spawn_fetcher, TileCache}};
use std::{path::Path, sync::Arc, time::Duration};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
const GIBS_NIGHT: &str = "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png";

fn main() {
    let t: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let night = Texture::load(Path::new("assets/earth/blackmarble_2016_13500.jpg")).map(Arc::new).ok();
    let nt = Arc::new(TileCache::new("assets/tiles/blackmarble".into(), GIBS_NIGHT, 8, 1500));
    spawn_fetcher(nt.clone(), "gpui-hello-globe/0.1");
    let es = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    spawn_fetcher(es.clone(), "gpui-hello-globe/0.1");
    let alt: f64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(300.0);
    let cam = EarthCam { lat: 30.2672, lon: -97.7431, alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. };
    let (w, h) = (900, 700);
    for (name, tiles) in [("old", None), ("new", Some(nt.clone() as Arc<dyn Imagery>))] {
        let scene = EarthScene { unix_time: t, night: night.clone(), night_tiles: tiles, imagery: Some(es.clone()), ..EarthScene::default() };
        let mut buf = render_earth(&scene, &cam, w, h);
        {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(500));
                let n = nt.len() + es.len();
                buf = render_earth(&scene, &cam, w, h);
                if n > 0 && nt.len() + es.len() == n { break; }
            }
        }
        let rgba: Vec<u8> = buf.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(format!("target/tmp/night_{name}.png")).unwrap();
        eprintln!("{name}: tiles {}", nt.len());
    }
}
