//! Cold-fetch wall time for an 8x8 block of z17 imagery tiles (network A/B for the fetcher).
use gpui_hello::{earth::Imagery, geo::tile_bounds, tiles::{spawn_fetcher, TileCache}};
use std::{sync::Arc, time::{Duration, Instant}};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";

fn main() {
    let x0: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20960);
    let dir = std::env::temp_dir().join(format!("tile_bench_{}", std::process::id()));
    let cache = Arc::new(TileCache::new(dir.clone(), ESRI, 17, 4096));
    let (z, y0) = (17u32, 50650u32);
    for y in y0..y0 + 8 {
        for x in x0..x0 + 8 {
            let (n, s, w, e) = tile_bounds(z, x, y);
            let _ = cache.sample((n + s) / 2.0, (w + e) / 2.0, 0.9); // ~z17 footprint
        }
    }
    let t = Instant::now();
    spawn_fetcher(cache.clone(), "gpui-hello-globe/0.1");
    while cache.len() < 64 && t.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("tiles {} in {:.2} s", cache.len(), t.elapsed().as_secs_f64());
    let _ = std::fs::remove_dir_all(&dir);
}
