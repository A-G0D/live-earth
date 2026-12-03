use gpui_hello::buildings::{map_url, parse_osm};

const FIX: &str = include_str!("data/osm_buildings.json");

#[test]
fn parses_only_building_ways() {
    let b = parse_osm(FIX).unwrap();
    assert_eq!(b.len(), 61);
}

#[test]
fn height_from_tag_else_default() {
    let b = parse_osm(FIX).unwrap();
    let h = |id: u64| b.iter().find(|x| x.id == id).unwrap().height_m;
    assert_eq!(h(262431801), 11.0);
    assert_eq!(h(262431816), 24.0);
    assert_eq!(h(262432821), 8.0);
}

#[test]
fn footprint_resolves_node_coords() {
    let b = parse_osm(FIX).unwrap();
    let w = b.iter().find(|x| x.id == 262432821).unwrap();
    assert_eq!(w.footprint.len(), 13);
    for &(lat, lon) in &w.footprint {
        assert!((37.80..37.81).contains(&lat) && (-122.43..-122.41).contains(&lon), "{lat} {lon}");
    }
}

#[test]
fn levels_units_and_min_height() {
    let j = r#"{"elements":[
      {"type":"node","id":1,"lat":1.0,"lon":2.0},{"type":"node","id":2,"lat":1.0,"lon":2.001},{"type":"node","id":3,"lat":1.001,"lon":2.0},
      {"type":"way","id":10,"nodes":[1,2,3,1],"tags":{"building":"yes","building:levels":"3"}},
      {"type":"way","id":11,"nodes":[1,2,3,1],"tags":{"building":"yes","height":"12 m","min_height":"4"}},
      {"type":"way","id":12,"nodes":[1,2,99],"tags":{"building":"yes"}}]}"#;
    let b = parse_osm(j).unwrap();
    let f = |id: u64| b.iter().find(|x| x.id == id).unwrap();
    assert_eq!(f(10).height_m, 9.0);
    assert_eq!(f(11).height_m, 12.0);
    assert_eq!(f(11).min_height_m, 4.0);
    assert_eq!(f(10).min_height_m, 0.0);
    assert!(b.iter().all(|x| x.id != 12), "way with a missing node is dropped");
}

#[test]
fn map_url_bbox_is_lon_lat_order() {
    let u = map_url(37.80, -122.42, 37.81, -122.41);
    assert!(u.starts_with("https://api.openstreetmap.org/api/0.6/map.json?bbox="), "{u}");
    assert!(u.ends_with("bbox=-122.42,37.8,-122.41,37.81"), "{u}");
}

#[test]
fn bad_json_is_err() {
    assert!(parse_osm("<html>504</html>").is_err());
}
