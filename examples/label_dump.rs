//! Prints the labels placed at globe, region and metro scale from assets/labels (headless check).
use gpui_hello::{earth::EarthCam, labels::*};
fn main() {
    let mut v = parse_countries(&std::fs::read_to_string("assets/labels/countries.geojson").unwrap());
    v.extend(parse_places(&std::fs::read_to_string("assets/labels/places.geojson").unwrap()));
    for alt in [20000.0, 1500.0, 60.0] {
        let c = EarthCam { lat: 37.78, lon: -122.3, alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. };
        let p = place(&v, &c, 2400, 1600, 14.0, 28.0);
        let n: Vec<&str> = p.iter().take(12).map(|p| v[p.idx].name.as_str()).collect();
        println!("alt {alt} km: {} labels; {}", p.len(), n.join(", "));
    }
}
