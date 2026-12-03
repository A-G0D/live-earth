use gpui_hello::labels::{declutter, parse_countries, parse_places, pick, Label, LabelKind};

fn all() -> Vec<Label> {
    let mut v = parse_countries(&std::fs::read_to_string("tests/data/ne_countries_sample.geojson").unwrap());
    v.extend(parse_places(&std::fs::read_to_string("tests/data/ne_places_sample.geojson").unwrap()));
    v
}

#[test]
fn parses_real_natural_earth_records() {
    let v = all();
    assert_eq!(v.iter().filter(|l| l.kind == LabelKind::Country).count(), 3);
    assert_eq!(v.iter().filter(|l| l.kind == LabelKind::City).count(), 8);
    let sf = v.iter().find(|l| l.name == "San Francisco" && l.lat > 0.0).unwrap();
    assert!((sf.lat - 37.769196).abs() < 1e-6 && (sf.lon + 122.417169).abs() < 1e-6);
    assert!((sf.min_zoom - 2.7).abs() < 1e-6);
    let us = v.iter().find(|l| l.name == "United States of America").unwrap();
    assert!((us.lat - 39.538479).abs() < 1e-6 && (us.min_zoom - 1.7).abs() < 1e-6 && (us.max_zoom - 5.7).abs() < 1e-6);
}

#[test]
fn pick_follows_scale() {
    let v = all();
    let names = |z: f64| -> Vec<String> { pick(&v, z).into_iter().map(|i| v[i].name.clone()).collect() };
    let far = names(2.0); // whole-globe view: countries and world cities only
    assert!(far.contains(&"Japan".to_string()) && far.contains(&"Tokyo".to_string()));
    assert!(!far.contains(&"Oakland".to_string()) && !far.contains(&"Fiji".to_string()));
    let near = names(9.0); // metro view: countries gone (past MAX_LABEL), local cities in
    assert!(near.contains(&"Oakland".to_string()) && near.contains(&"Berkeley".to_string()));
    assert!(!near.iter().any(|n| n == "Japan" || n == "United States of America"));
    // most important first: lower min_zoom sorts earlier
    let order = pick(&v, 9.0);
    assert!(order.windows(2).all(|w| v[w[0]].min_zoom <= v[w[1]].min_zoom));
}

#[test]
fn declutter_drops_overlaps_keeping_earlier() {
    // (x, y, w, h) boxes in priority order
    let boxes = [(0.0, 0.0, 50.0, 10.0), (40.0, 5.0, 50.0, 10.0), (100.0, 0.0, 20.0, 10.0), (0.0, 20.0, 10.0, 10.0)];
    assert_eq!(declutter(&boxes), vec![0, 2, 3]);
}

fn cam(lat: f64, lon: f64, alt_km: f64) -> gpui_hello::earth::EarthCam {
    gpui_hello::earth::EarthCam { lat, lon, alt_km, heading_deg: 0., tilt_deg: 0., fov_y_deg: 40. }
}

#[test]
fn place_shows_countries_far_and_cities_near() {
    use gpui_hello::labels::place;
    let v = all();
    let names = |c: &gpui_hello::earth::EarthCam| -> Vec<String> {
        place(&v, c, 1600, 1000, 7.0, 14.0).iter().map(|p| v[p.idx].name.clone()).collect()
    };
    let far = names(&cam(39.0, -98.0, 20000.0));
    assert!(far.contains(&"United States of America".to_string()), "{far:?}");
    assert!(!far.iter().any(|n| n == "Oakland" || n == "Tokyo"), "{far:?}"); // Tokyo is behind the globe
    let near = names(&cam(37.78, -122.3, 60.0));
    assert!(near.contains(&"Oakland".to_string()) && near.contains(&"Berkeley".to_string()), "{near:?}");
    assert!(!near.iter().any(|n| n == "United States of America" || n == "London"), "{near:?}");
    // every placed label sits on screen
    for p in place(&v, &cam(37.78, -122.3, 60.0), 1600, 1000, 7.0, 14.0) {
        assert!(p.x >= 0.0 && p.x < 1600.0 && p.y >= 0.0 && p.y < 1000.0);
    }
}

#[test]
fn parses_named_streets_from_osm_map_json() {
    let s = gpui_hello::labels::parse_streets(&std::fs::read_to_string("tests/data/osm_streets.json").unwrap());
    let names: Vec<&str> = s.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"Lombard Street") && names.contains(&"Hyde Street"), "{names:?}");
    assert!(s.iter().all(|l| l.kind == LabelKind::Street && l.min_zoom >= 15.0));
    // anchored on the way itself, inside the fixture's bbox near 37.80 N, -122.42 W
    assert!(s.iter().all(|l| (l.lat - 37.801).abs() < 0.01 && (l.lon + 122.42).abs() < 0.01), "{s:?}");
    // far out, streets never show; at street scale they do
    let mut all = s.clone();
    all.extend(parse_places(&std::fs::read_to_string("tests/data/ne_places_sample.geojson").unwrap()));
    assert!(pick(&all, 10.0).iter().all(|&i| all[i].kind != LabelKind::Street));
    assert!(pick(&all, 17.0).iter().any(|&i| all[i].kind == LabelKind::Street));
}
