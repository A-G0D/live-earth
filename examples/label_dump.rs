//! Prints the labels placed at globe, region, metro and street scale from assets/labels (headless check).
use gpui_hello::{earth::EarthCam, labels::*};
fn main() {
    let mut v = parse_countries(&std::fs::read_to_string("assets/labels/countries.geojson").unwrap());
    v.extend(parse_places(&std::fs::read_to_string("assets/labels/places.geojson").unwrap()));
    v.extend(parse_streets(&std::fs::read_to_string("tests/data/osm_streets.json").unwrap()));
    for (lat, lon, alt) in [(37.78, -122.3, 20000.0), (37.78, -122.3, 1500.0), (37.78, -122.3, 60.0), (37.801, -122.4188, 0.4)] {
        let c = EarthCam { lat, lon, alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. };
        let p = place(&v, &c, 2400, 1600, 14.0, 28.0);
        let n: Vec<&str> = p.iter().take(12).map(|p| v[p.idx].name.as_str()).collect();
        println!("alt {alt} km: {} labels; {}", p.len(), n.join(", "));
    }
}
