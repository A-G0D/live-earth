use gpui_hello::earth::Imagery;
use gpui_hello::tiles::*;

fn solid(r: u8, g: u8, b: u8) -> Vec<u8> { [r, g, b].repeat(256 * 256) }
fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("gpui-hello-tiles-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test] fn url_and_zoom() {
    assert_eq!(tile_url("https://h/t/{z}/{y}/{x}", 5, 7, 9), "https://h/t/5/9/7");
    assert_eq!(zoom_for(1.0, 0.0, 19), 18); // 156543.03/2^18 = 0.597 m/px <= 1.0
    assert_eq!(zoom_for(0.01, 0.0, 19), 19); // clamped
    assert_eq!(zoom_for(1e9, 0.0, 19), 0);
    assert!(zoom_for(1.0, 60.0, 19) <= 17, "{}", zoom_for(1.0, 60.0, 19)); // tiles shrink by cos(lat)
}
#[test] fn parent_fallback_and_wanted_queue() {
    let c = TileCache::new(tmp("fb"), "x/{z}/{y}/{x}", 19, 64);
    c.insert(1, 0, 0, solid(255, 0, 0)); // NW quadrant
    let p = c.sample(45.0, -90.0, 1.0).expect("parent tile covers it");
    assert!(p[0] > 0.9 && p[1] < 0.1 && p[2] < 0.1, "{p:?}");
    assert!(c.sample(-45.0, 90.0, 1.0).is_none(), "no ancestor loaded for SE");
    let w = c.take_wanted();
    let (x, y) = gpui_hello::geo::tile_xy(45.0, -90.0, 17);
    assert!(w.contains(&(17, x as u32, y as u32)), "wanted should hold the z17 tile; got {} entries", w.len());
    assert!(w.iter().all(|&(z, _, _)| z <= 19));
}
#[test] fn finer_tile_wins() {
    let c = TileCache::new(tmp("fine"), "x", 19, 64);
    c.insert(0, 0, 0, solid(0, 0, 255));
    let (x, y) = gpui_hello::geo::tile_xy(10.0, 10.0, 3);
    c.insert(3, x as u32, y as u32, solid(0, 255, 0));
    let p = c.sample(10.0, 10.0, 50.0).unwrap();
    assert!(p[1] > 0.9 && p[2] < 0.1, "{p:?}");
}
#[test] fn lru_bound() {
    let c = TileCache::new(tmp("lru"), "x", 19, 4);
    for i in 0..10 { c.insert(4, i, 0, solid(1, 2, 3)); }
    assert!(c.len() <= 4, "{}", c.len());
}
#[test] fn disk_roundtrip() {
    let dir = tmp("disk");
    let mut jpg = Vec::new();
    let im = image::RgbImage::from_pixel(256, 256, image::Rgb([200, 30, 30]));
    image::DynamicImage::ImageRgb8(im).write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
    let c = TileCache::new(dir.clone(), "x", 19, 8);
    c.store_bytes(2, 1, 1, &jpg).unwrap();
    assert!(dir.join("2/1/1.jpg").exists());
    let c2 = TileCache::new(dir, "x", 19, 8);
    assert!(c2.load_disk(2, 1, 1), "decoded from disk");
    assert_eq!(c2.len(), 1);
}

#[test]
fn prefetch_queues_ring_center_last_and_dedupes() {
    let dir = std::env::temp_dir().join(format!("prefetch_test_{}", std::process::id()));
    let c = gpui_hello::tiles::TileCache::new(dir.clone(), "http://x/{z}/{x}/{y}", 17, 64);
    let (fx, fy) = gpui_hello::geo::tile_xy(37.8, -122.42, 17);
    let center = (17, fx.floor() as u32, fy.floor() as u32);
    c.prefetch(37.8, -122.42, 17, 1);
    c.prefetch(37.8, -122.42, 17, 1);
    let w = c.take_wanted();
    assert_eq!(w.len(), 9, "{w:?}");
    assert!(w.iter().all(|t| t.0 == 17 && t.1.abs_diff(center.1) <= 1 && t.2.abs_diff(center.2) <= 1));
    // the fetcher serves the newest request first: the centre tile must be pushed last
    assert_eq!(*w.last().unwrap(), center);
    c.prefetch(37.8, -122.42, 18, 1);
    assert!(c.take_wanted().is_empty(), "beyond max zoom");
    let _ = std::fs::remove_dir_all(&dir);
}

// Render threads sample the imagery and the night-lights caches in turn for every pixel.
// Interleaving two caches must not defeat the per-thread hit/miss shortcuts and send
// every sample through the shared locks.
fn hammer(caches: &[&TileCache]) -> f64 {
    let t0 = std::time::Instant::now();
    std::thread::scope(|s| {
        for t in 0..8 {
            s.spawn(move || {
                for i in 0..60_000 {
                    let (lat, lon) = (30.0 + (t * 60_000 + i) as f64 * 1e-7, -95.0);
                    for c in caches { std::hint::black_box(c.sample(lat, lon, 5.0)); }
                }
            });
        }
    });
    t0.elapsed().as_secs_f64()
}
#[test] fn two_caches_interleaved_stay_as_fast_as_one() {
    let (a, b) = (TileCache::new(tmp("ia"), "x", 19, 64), TileCache::new(tmp("ib"), "x", 19, 64));
    a.insert(0, 0, 0, solid(255, 0, 0));
    b.insert(0, 0, 0, solid(0, 0, 255));
    hammer(&[&a, &a]);
    let one = hammer(&[&a, &a]);
    let two = hammer(&[&a, &b]);
    assert!(two < 2.0 * one, "two caches {two:.3}s vs one {one:.3}s");
}

fn jpeg(f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_fn(256, 256, |x, y| image::Rgb(f(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[test] fn esri_placeholder_tile_falls_back_and_is_not_refetched() {
    // flat grey with a band of "text", like the server's "Map data not yet available" image
    let ph = jpeg(|x, y| if (120..136).contains(&y) && (x / 4) % 2 == 0 { [90; 3] } else { [204; 3] });
    let real = jpeg(|x, y| [x as u8, y as u8, 96]);
    let dir = tmp("ph");
    let c = TileCache::new(dir.clone(), "x/{z}/{y}/{x}", 20, 64);
    let (lat, lon) = (37.8080, -122.4177);
    let (x, y) = gpui_hello::geo::tile_xy(lat, lon, 20);
    let key = (20u32, x as u32, y as u32);
    let (px, py) = gpui_hello::geo::tile_xy(lat, lon, 19);
    c.insert(19, px as u32, py as u32, solid(255, 0, 0));
    assert!(c.store_bytes(key.0, key.1, key.2, &ph).is_err(), "placeholder rejected");
    let p = c.sample(lat, lon, 0.05).expect("falls back to z19");
    assert!(p[0] > 0.9 && p[1] < 0.1, "{p:?}");
    let _ = c.take_wanted();
    let _ = c.sample(-45.0, 90.0, 0.05); // a different miss, so the per-thread last-miss memo moves on
    let _ = c.sample(lat, lon, 0.05);
    assert!(!c.take_wanted().contains(&key), "known-absent tile is not requested again");
    let c2 = TileCache::new(dir, "x/{z}/{y}/{x}", 20, 64);
    let _ = c2.sample(lat, lon, 0.05);
    assert!(!c2.take_wanted().contains(&key), "absence survives a restart");
    // real z20 imagery still loads
    let c3 = TileCache::new(tmp("z20"), "x/{z}/{y}/{x}", 20, 64);
    c3.store_bytes(key.0, key.1, key.2, &real).expect("real tile accepted");
    let q = c3.sample(lat, lon, 0.05).unwrap();
    assert!(q != [0.0; 3]);
}
