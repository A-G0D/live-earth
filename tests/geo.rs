use gpui_hello::geo::*;
const R: f64 = EARTH_RADIUS_KM;
fn near(a: DVec3, b: DVec3, tol: f64) -> bool { (a - b).length() < tol }

#[test] fn lla_axes() {
    // render frame: lon 0 at +z, east (+lon) toward +x, north pole +y
    assert!(near(lla_to_xyz(0., 0., 0.), DVec3::new(0., 0., R), 1e-6));
    assert!(near(lla_to_xyz(0., 90., 0.), DVec3::new(R, 0., 0.), 1e-6));
    assert!(near(lla_to_xyz(90., 12., 0.), DVec3::new(0., R, 0.), 1e-6));
    assert!(near(lla_to_xyz(0., 0., 100.), DVec3::new(0., 0., R + 100.), 1e-6));
    let (lat, lon) = xyz_to_ll(lla_to_xyz(37.7749, -122.4194, 5.));
    assert!((lat - 37.7749).abs() < 1e-9 && (lon + 122.4194).abs() < 1e-9);
}
#[test] fn web_mercator_tiles() {
    let (x, y) = tile_xy(0., 0., 0);
    assert!((x - 0.5).abs() < 1e-12 && (y - 0.5).abs() < 1e-12);
    let (_, y) = tile_xy(85.0511287798, 0., 3);
    assert!(y.abs() < 1e-6, "{y}");
    let (n, s, w, e) = tile_bounds(1, 0, 0);
    assert!((n - 85.0511287798).abs() < 1e-6 && s.abs() < 1e-9 && (w + 180.).abs() < 1e-9 && e.abs() < 1e-9);
    // street-level tile for a known point stays consistent with its bounds
    let (x, y) = tile_xy(48.8584, 2.2945, 19);
    let (n, s, w, e) = tile_bounds(19, x.floor() as u32, y.floor() as u32);
    assert!(48.8584 <= n && 48.8584 >= s && 2.2945 >= w && 2.2945 <= e);
}
#[test] fn time_and_gmst() {
    assert_eq!(julian_date(0.), 2440587.5);
    let g = gmst_rad(2451545.0).to_degrees();
    assert!((g - 280.46061837).abs() < 1e-6, "{g}");
}
#[test] fn sun_position() {
    let d = sun_dir(1782043200.); // 2026-06-21 12:00 UTC, solstice
    assert!((d.length() - 1.).abs() < 1e-9);
    let (lat, lon) = xyz_to_ll(d);
    assert!((lat - 23.44).abs() < 0.1, "subsolar lat {lat}");
    assert!(lon.abs() < 2.0, "subsolar lon near 0 at noon UTC: {lon}");
    let (lat, lon) = xyz_to_ll(sun_dir(1774018800.)); // 2026-03-20 15:00 UTC, ~equinox
    assert!(lat.abs() < 0.2, "{lat}");
    assert!((lon + 45.).abs() < 2.5, "{lon}");
}
#[test] fn teme_to_render_frame() {
    assert!(near(eci_to_ecef([7000., 0., 0.], 0.), DVec3::new(0., 0., 7000.), 1e-6));
    assert!(near(eci_to_ecef([0., 0., 7000.], 0.), DVec3::new(0., 7000., 0.), 1e-6));
    assert!(near(eci_to_ecef([0., 7000., 0.], std::f64::consts::FRAC_PI_2), DVec3::new(0., 0., 7000.), 1e-6));
}
