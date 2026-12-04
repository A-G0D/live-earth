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

#[test]
fn geonames_adds_small_towns_that_appear_only_close_in() {
    let g = gpui_hello::labels::parse_geonames(&std::fs::read_to_string("tests/data/geonames_sample.txt").unwrap());
    assert_eq!(g.len(), 47);
    let alb = g.iter().find(|l| l.name == "Albany" && (l.lat - 37.887).abs() < 0.01).expect("Albany CA");
    assert!(alb.kind == LabelKind::City && (alb.lon + 122.297).abs() < 0.01);
    // bigger places show from farther out
    let berk = g.iter().find(|l| l.name == "Berkeley" && (l.lat - 37.87159).abs() < 1e-4).unwrap();
    let emery = g.iter().find(|l| l.name == "Emeryville").unwrap();
    assert!(berk.min_zoom < emery.min_zoom && emery.min_zoom <= 12.0 && berk.min_zoom >= 6.0, "{} {}", berk.min_zoom, emery.min_zoom);
    // close over the East Bay, the small towns are placed
    let c = cam(37.85, -122.27, 15.0);
    let placed: Vec<&str> = gpui_hello::labels::place(&g, &c, 1600, 1000, 7.0, 14.0).iter().map(|p| g[p.idx].name.as_str()).collect();
    assert!(placed.contains(&"Emeryville") && placed.contains(&"Piedmont"), "{placed:?}");
}

#[test]
fn place_stays_fast_with_a_quarter_million_labels_up_close() {
    // GeoNames gives ~245k cities; place() runs every frame, so it must cull before sorting.
    let mut g = Vec::new();
    for i in 0..250_000u32 {
        let (a, b) = ((i % 500) as f64, (i / 500) as f64);
        g.push(gpui_hello::labels::Label { name: format!("t{i}"), lat: -60.0 + a * 0.26, lon: -180.0 + b * 0.72, min_zoom: 6.0 + (i % 7) as f64, max_zoom: 99.0, kind: LabelKind::City });
    }
    g.push(gpui_hello::labels::Label { name: "Here".into(), lat: 30.4, lon: -95.6, min_zoom: 8.0, max_zoom: 99.0, kind: LabelKind::City });
    let c = cam(30.4, -95.6, 60.0);
    let _ = gpui_hello::labels::place(&g, &c, 1600, 1000, 7.0, 14.0);
    let t0 = std::time::Instant::now();
    let p = gpui_hello::labels::place(&g, &c, 1600, 1000, 7.0, 14.0);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(p.iter().any(|p| g[p.idx].name == "Here"), "nearby label still placed");
    assert!(ms < 5.0, "place() took {ms:.1} ms");
}

#[test]
fn same_city_from_two_sources_is_labelled_once() {
    // Natural Earth and GeoNames both list Houston, a few km apart.
    let l = |lat: f64, lon: f64| gpui_hello::labels::Label { name: "Houston".into(), lat, lon, min_zoom: 4.0, max_zoom: 99.0, kind: LabelKind::City };
    let g = vec![l(29.76, -95.37), l(29.80, -95.40)];
    let p = gpui_hello::labels::place(&g, &cam(30.4, -95.6, 300.0), 1600, 1000, 7.0, 14.0);
    assert_eq!(p.len(), 1);
}
