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

mod draw {
    use gpui_hello::buildings::{draw_buildings, parse_osm, Building};
    use gpui_hello::earth::EarthCam;
    use gpui_hello::geo::DVec3;

    const FIX: &str = include_str!("data/osm_buildings.json");
    const SUN: DVec3 = DVec3 { x: 0.3, y: 0.8, z: 0.52 };

    fn cam(lat: f64, lon: f64, alt_km: f64, tilt: f64) -> EarthCam {
        EarthCam { lat, lon, alt_km, heading_deg: 0.0, tilt_deg: tilt, fov_y_deg: 60.0 }
    }
    fn changed(b: &[u8]) -> usize {
        b.chunks(4).filter(|p| p != &[0, 0, 0, 0]).count()
    }
    fn square(id: u64, lat: f64, lon: f64, d: f64, h: f64) -> Building {
        Building { id, footprint: vec![(lat, lon), (lat, lon + d), (lat + d, lon + d), (lat + d, lon), (lat, lon)], height_m: h, min_height_m: 0.0 }
    }

    #[test]
    fn top_down_over_block_draws_opaque_pixels() {
        let b = parse_osm(FIX).unwrap();
        let (w, h) = (320, 240);
        let mut buf = vec![0u8; w * h * 4];
        draw_buildings(&mut buf, w, h, &cam(37.8032, -122.4182, 0.3, 0.0), &b, SUN);
        let n = changed(&buf);
        assert!(n > w * h / 20, "only {n} px drawn");
        assert!(buf.chunks(4).filter(|p| p != &[0, 0, 0, 0]).all(|p| p[3] == 255));
    }

    #[test]
    fn beyond_horizon_or_behind_draws_nothing() {
        let far = vec![square(1, 10.0, 0.0, 0.001, 50.0)];
        let (w, h) = (160, 120);
        let mut buf = vec![0u8; w * h * 4];
        draw_buildings(&mut buf, w, h, &cam(0.0, 0.0, 1.0, 80.0), &far, SUN);
        assert_eq!(changed(&buf), 0);
    }

    #[test]
    fn near_tall_building_hides_far_one() {
        // Looking north from just south of both; the near one is taller and wider.
        let near = square(1, 0.0010, -0.0010, 0.0020, 200.0);
        let far = square(2, 0.0050, -0.0005, 0.0010, 20.0);
        let (w, h) = (200, 150);
        let c = cam(0.0, 0.0, 0.002, 80.0);
        let mut only_near = vec![0u8; w * h * 4];
        draw_buildings(&mut only_near, w, h, &c, &[near.clone()], SUN);
        let mut both = vec![0u8; w * h * 4];
        draw_buildings(&mut both, w, h, &c, &[far, near], SUN);
        assert!(changed(&only_near) > 0);
        assert_eq!(only_near, both, "far building leaked through the near one");
    }

    #[test]
    fn buildings_are_dark_when_sun_is_below_horizon() {
        let b = parse_osm(FIX).unwrap();
        let (w, h) = (160, 120);
        let c = cam(37.8032, -122.4182, 0.3, 30.0);
        let up = gpui_hello::geo::lla_to_xyz(37.8032, -122.4182, 0.0).normalize();
        let sum = |sun: DVec3| {
            let mut buf = vec![0u8; w * h * 4];
            draw_buildings(&mut buf, w, h, &c, &b, sun);
            let px: Vec<u32> = buf.chunks(4).filter(|p| p[3] == 255).map(|p| p[0] as u32 + p[1] as u32 + p[2] as u32).collect();
            px.iter().sum::<u32>() / px.len().max(1) as u32
        };
        let (day, night) = (sum(up), sum(-up));
        assert!(night * 4 < day, "night {night} vs day {day}");
    }

    #[test]
    fn degenerate_footprints_do_not_panic() {
        let b = vec![
            Building { id: 1, footprint: vec![], height_m: 10.0, min_height_m: 0.0 },
            Building { id: 2, footprint: vec![(37.8, -122.4), (37.8001, -122.4)], height_m: 10.0, min_height_m: 0.0 },
        ];
        let mut buf = vec![0u8; 64 * 64 * 4];
        draw_buildings(&mut buf, 64, 64, &cam(37.8, -122.4, 0.1, 0.0), &b, SUN);
    }
}

mod fetch {
    use gpui_hello::buildings::{cell_bbox, cell_of, spawn_building_fetcher};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn cells_are_0_005_deg_floor() {
        assert_eq!(cell_of(37.8032, -122.4182), (7560, -24484));
        let (a, b, c, d) = cell_bbox(7560, -24484);
        for (x, y) in [(a, 37.8), (b, -122.42), (c, 37.805), (d, -122.415)] {
            assert!((x - y).abs() < 1e-9, "{x} vs {y}");
        }
    }

    #[test]
    fn serves_3x3_cells_from_disk_cache_deduped() {
        let dir = std::env::temp_dir().join(format!("bldg_cache_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fix = include_str!("data/osm_buildings.json");
        for di in -1..=1 {
            for dj in -1..=1 {
                let (i, j) = (7560 + di, -24484 + dj);
                // fixture in two cells: the same ids must come back once
                let streets = std::fs::read_to_string("tests/data/osm_streets.json").unwrap();
                let body = if (di, dj) == (0, 0) || (di, dj) == (1, 0) { fix } else if (di, dj) == (0, 1) { streets.as_str() } else { r#"{"elements":[]}"# };
                std::fs::write(dir.join(format!("{i}_{j}.json")), body).unwrap();
            }
        }
        let (req_tx, req_rx) = channel();
        let (tx, rx) = channel();
        spawn_building_fetcher(req_rx, tx, dir.clone());
        req_tx.send((37.8032, -122.4182)).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("no reply from cache");
        let (got, streets) = got;
        assert_eq!(got.len(), 61);
        // street names from the same cells ride along, one label per name
        let lombard = streets.iter().filter(|l| l.name == "Lombard Street").count();
        assert_eq!(lombard, 1, "{:?}", streets.iter().map(|l| &l.name).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test] fn building_updates_merge_instead_of_replacing() {
    use gpui_hello::buildings::{merge_buildings, Building};
    let b = |id: u64, lat: f64| Building { id, footprint: vec![(lat, 0.0), (lat + 1e-4, 0.0), (lat + 1e-4, 1e-4)], height_m: 10.0, min_height_m: 0.0 };
    let mut have = vec![b(1, 0.0), b(2, 0.001)];
    merge_buildings(&mut have, vec![b(2, 0.001), b(3, 0.002)], 0.0, 0.0, 10);
    let mut ids: Vec<u64> = have.iter().map(|x| x.id).collect();
    ids.sort();
    assert_eq!(ids, [1, 2, 3], "old blocks stay, duplicates collapse");
    // over the cap, the buildings farthest from the camera go first
    merge_buildings(&mut have, vec![b(4, 0.5), b(5, 0.0005)], 0.0, 0.0, 3);
    let mut ids: Vec<u64> = have.iter().map(|x| x.id).collect();
    ids.sort();
    assert_eq!(ids, [1, 2, 5]);
}
