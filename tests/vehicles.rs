use gpui_hello::vehicles::*;

#[test] fn parses_ais_boats() {
    let v = parse_ais(&std::fs::read_to_string("tests/data/ais_digitraffic.json").unwrap()).unwrap();
    assert!(v.len() > 500, "{}", v.len());
    let b = v.iter().find(|b| b.id == "246521000").expect("first feature by mmsi");
    assert_eq!(b.kind, Kind::Boat);
    assert!((b.lat - 60.484045).abs() < 1e-6 && (b.lon - 26.9483).abs() < 1e-6);
    assert!((b.heading_deg - 335.0).abs() < 1e-9, "true heading when given");
    assert!(v.iter().all(|b| (-90.0..=90.0).contains(&b.lat) && (-180.0..=180.0).contains(&b.lon) && (0.0..360.0).contains(&b.heading_deg)));
}

#[test] fn parses_amtrak_trains() {
    let v = parse_amtraker(&std::fs::read_to_string("tests/data/amtraker.json").unwrap()).unwrap();
    assert!(v.len() > 100, "{}", v.len());
    let t = v.iter().find(|t| t.name.contains("Sunset Limited")).unwrap();
    assert_eq!(t.kind, Kind::Train);
    assert!((t.heading_deg - 225.0).abs() < 1e-9, "SW = 225");
    assert!((t.speed_mps - 79.6908340454102 * 0.44704).abs() < 1e-6, "mph -> m/s");
}

#[test] fn parses_ll2_launches() {
    let v = parse_ll2(&std::fs::read_to_string("tests/data/ll2_upcoming.json").unwrap()).unwrap();
    assert_eq!(v.len(), 10);
    let l = &v[0];
    assert!(l.name.starts_with("Soyuz 2.1b"));
    assert!((l.lat - 62.9273).abs() < 1e-6 && (l.lon - 40.45).abs() < 1e-6);
    assert_eq!(l.net_unix, 1796270400.0, "2026-12-03T04:00:00Z");
}

#[test] fn countdown_text() {
    assert_eq!(countdown(1000.0, 1000.0 + 90061.0), "T-1d 01:01:01");
    assert_eq!(countdown(1000.0, 1000.0 + 59.0), "T-00:00:59");
    assert_eq!(countdown(1000.0 + 3600.0, 1000.0), "T+01:00:00");
}
