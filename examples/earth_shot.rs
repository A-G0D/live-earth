//! Headless Earth renders: cargo run --release --example earth_shot [unix_time]
use gpui_hello::{
    earth::*,
    geo, live,
    markers::{self, Marker},
    render3d::Texture,
    tiles::*,
};
use std::{path::Path, sync::Arc, time::Instant};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";

fn save(name: &str, buf: &[u8], w: usize, h: usize) {
    let rgba: Vec<u8> = buf.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(format!("target/tmp/earth_{name}.png")).unwrap();
}

#[allow(clippy::too_many_arguments)]
fn live_view(
    t: f64,
    base: Option<Arc<Texture>>,
    night: Option<Arc<Texture>>,
    stars: Option<Arc<Texture>>,
    daylight: bool,
    tiles: Arc<TileCache>,
    w: usize,
    h: usize,
) {
    // OpenSky: reuse assets/opensky/states.json when it is under 15 minutes old;
    // otherwise fetch once. The anonymous quota is tiny, so never retry or loop.
    let path = Path::new("assets/opensky/states.json");
    let fresh = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .map(|age| age.as_secs() < 900)
        .unwrap_or(false);
    let body = if fresh {
        std::fs::read_to_string(path).ok()
    } else {
        std::process::Command::new("curl")
            .args([
                "-s",
                "-m",
                "30",
                "-A",
                "gpui-hello-globe/0.1",
                "https://opensky-network.org/api/states/all",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, &s);
                s
            })
    };
    let planes = body
        .as_deref()
        .and_then(|s| live::parse_opensky(s).ok())
        .unwrap_or_default();

    let csv = live::fetch_celestrak(Path::new("assets/celestrak/active.csv")).unwrap_or_default();
    let sats = live::SatSet::from_csv(&csv);
    let sat_pos = sats.positions(t);

    let mut markers = Vec::with_capacity(planes.len() + sat_pos.len());
    for p in &planes {
        let (lat, lon, alt_m) = p.at(t);
        markers.push(Marker {
            pos: geo::lla_to_xyz(lat, lon, alt_m / 1000.0),
            color: if p.on_ground { [160, 160, 160] } else { [255, 200, 40] },
            size: 2.5,
            heading_deg: Some(p.heading_deg),
        });
    }
    for (i, pos) in sat_pos.iter().enumerate() {
        let (color, size) = if sats.names()[i] == "ISS (ZARYA)" {
            ([255, 255, 255], 4.0)
        } else {
            ([120, 220, 255], 1.5)
        };
        markers.push(Marker { pos: *pos, color, size, heading_deg: None });
    }

    let cam = EarthCam { lat: 30., lon: -40., alt_km: 22000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. };
    let scene = EarthScene { unix_time: t, base, night, night_tiles: None, daylight, stars, imagery: Some(tiles), star_gain: 1.0, lod_h: 0 };
    let mut buf = render_earth(&scene, &cam, w, h);
    let drawn = markers::draw_markers(&mut buf, w, h, &cam, &markers);
    save("live", &buf, w, h);
    eprintln!("live: planes {} sats {} drawn {drawn}", planes.len(), sats.len());
}

fn main() {
    std::fs::create_dir_all("target/tmp").unwrap();
    let t = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1796280629.0);
    let base = Texture::load(Path::new("assets/earth/bmng_200412_21600.jpg")).map(Arc::new).ok();
    let night = Texture::load(Path::new("assets/earth/blackmarble_2016_13500.jpg")).map(Arc::new).ok();
    let stars = Texture::load(Path::new("assets/stars/starmap_2020_16k.exr")).map(Arc::new).ok();
    let daylight = std::env::var("EARTH_DAYLIGHT").map(|v| v == "1").unwrap_or(false);
    let tiles = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 4096));
    let (w, h) = (1200, 900);
    if std::env::var("EARTH_LIVE").map(|v| v == "1").unwrap_or(false) {
        live_view(t, base, night, stars, daylight, tiles, w, h);
        return;
    }
    let views = [
        ("orbit", EarthCam { lat: 20., lon: -40., alt_km: 20000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. }),
        ("city", EarthCam { lat: 37.7749, lon: -122.4194, alt_km: 12., heading_deg: 0., tilt_deg: 0., fov_y_deg: 50. }),
        ("street", EarthCam { lat: 37.80845, lon: -122.41575, alt_km: 0.25, heading_deg: 0., tilt_deg: 0., fov_y_deg: 50. }),
        ("bldg", EarthCam { lat: 37.8015, lon: -122.4182, alt_km: 0.25, heading_deg: 0., tilt_deg: 60., fov_y_deg: 50. }),
        ("tilt", EarthCam { lat: 37.76, lon: -122.42, alt_km: 3., heading_deg: 20., tilt_deg: 65., fov_y_deg: 50. }),
    ];
    for (name, cam) in views {
        let scene = EarthScene { unix_time: t, base: base.clone(), night: night.clone(), night_tiles: None, daylight, stars: stars.clone(), imagery: Some(tiles.clone()), star_gain: 1.0, lod_h: 0 };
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
        let mut buf = render_earth(&scene, &cam, w, h);
        if name == "bldg" {
            let b = gpui_hello::buildings::parse_osm(include_str!("../tests/data/osm_buildings.json")).unwrap();
            gpui_hello::buildings::draw_buildings(&mut buf, w, h, &cam, &b, gpui_hello::geo::lla_to_xyz(cam.lat, cam.lon, 0.0).normalize());
        }
        eprintln!("{name}: {:.1} ms/frame", t0.elapsed().as_secs_f64() * 1e3);
        save(name, &buf, w, h);
    }
}
