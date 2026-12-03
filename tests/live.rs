use gpui_hello::geo::*;
use gpui_hello::live::*;

fn gc_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (p1, p2) = (a.0.to_radians(), b.0.to_radians());
    let dl = (b.1 - a.1).to_radians();
    let h = ((p2 - p1) / 2.).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.).sin().powi(2);
    2. * EARTH_RADIUS_KM * h.sqrt().asin()
}

#[test] fn opensky_real_record() {
    let v = parse_opensky(include_str!("data/opensky_states.json")).unwrap();
    assert_eq!(v.len(), 5);
    let p = v.iter().find(|p| p.icao == "39de4e").unwrap();
    assert_eq!(p.callsign, "TVF8222");
    assert!((p.lat - 43.9849).abs() < 1e-9 && (p.lon - 6.255).abs() < 1e-9);
    assert!((p.alt_m - 12199.62).abs() < 1e-6, "geo altitude preferred: {}", p.alt_m);
    assert!((p.speed_mps - 235.02).abs() < 1e-9 && (p.heading_deg - 131.72).abs() < 1e-9);
    assert_eq!(p.t_pos, 1796280629.);
    let g = v.iter().find(|p| p.icao == "39de4f").unwrap();
    assert!(g.on_ground && g.alt_m == 0.);
}
#[test] fn adsblol_real_record() {
    let v = parse_adsblol(include_str!("data/adsblol_point.json")).unwrap();
    assert_eq!(v.len(), 5);
    let p = v.iter().find(|p| p.icao == "a2b8b8").unwrap();
    assert_eq!(p.callsign, "UAL42");
    assert!((p.alt_m - 35575. * 0.3048).abs() < 1e-6, "alt_geom ft -> m: {}", p.alt_m);
    assert!((p.speed_mps - 494.8 * 0.514444).abs() < 1e-3);
    assert!((p.heading_deg - 104.04).abs() < 1e-9);
    assert!((p.t_pos - (1796280637.508 - 0.242)).abs() < 1e-3, "{}", p.t_pos);
}
#[test] fn dead_reckoning() {
    let v = parse_opensky(include_str!("data/opensky_states.json")).unwrap();
    let p = v.iter().find(|p| p.icao == "39de4e").unwrap();
    let (lat, lon, alt) = p.at(p.t_pos + 60.);
    let d = gc_km((p.lat, p.lon), (lat, lon));
    assert!((d - 14.1012).abs() < 0.15, "moved {d} km");
    assert!(lat < p.lat && lon > p.lon, "heading 131.72 is south-east");
    assert_eq!(alt, p.alt_m);
    let (lat2, lon2, _) = p.at(p.t_pos + 3600.);
    assert!(gc_km((p.lat, p.lon), (lat2, lon2)) < 30., "extrapolation is capped at 120 s");
    let g = v.iter().find(|p| p.on_ground).unwrap();
    let (la, lo, _) = g.at(g.t_pos + 60.);
    assert!(gc_km((g.lat, g.lon), (la, lo)) < 0.1);
}
#[test] fn merge_keeps_newest() {
    let mut a = parse_opensky(include_str!("data/opensky_states.json")).unwrap();
    let mut b = a.clone();
    for p in &mut b { p.t_pos += 10.; p.lat += 0.5; }
    b.truncate(2);
    let n = merge(&mut a, b, 1796280700.);
    assert_eq!(a.len(), 5);
    assert_eq!(n, 2);
    assert!(a.iter().filter(|p| p.t_pos > 1796280630.).count() == 2);
    merge(&mut a, vec![], 1796280629. + 1000.); // planes silent > 300 s are dropped
    assert!(a.is_empty());
}
#[test] fn satellites_from_real_csv() {
    let s = SatSet::from_csv(include_str!("data/stations.csv"));
    assert!(s.len() >= 10);
    let t = 1796280629.; // 2026-12-03
    let pos = s.positions(t);
    assert_eq!(pos.len(), s.len());
    let iss = s.names().iter().position(|n| n == "ISS (ZARYA)").unwrap();
    let alt = pos[iss].length() - EARTH_RADIUS_KM;
    assert!(alt > 350. && alt < 450., "ISS alt {alt}");
    let (lat, _) = xyz_to_ll(pos[iss]);
    assert!(lat.abs() <= 51.7, "ISS lat within inclination: {lat}");
}
