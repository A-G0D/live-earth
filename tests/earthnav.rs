use gpui_hello::earth::EarthCam;
use gpui_hello::earthnav::*;

fn nav(alt: f64) -> EarthNav { EarthNav::new(EarthCam { lat: 10., lon: 20., alt_km: alt, heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. }) }

#[test] fn zoom_is_multiplicative_and_clamped() {
    let mut n = nav(1000.);
    n.zoom(0.5);
    assert!((n.cam.alt_km - 500.).abs() < 1e-9);
    for _ in 0..100 { n.zoom(0.5); }
    assert!((n.cam.alt_km - MIN_ALT_KM).abs() < 1e-12 && MIN_ALT_KM <= 0.05);
    for _ in 0..100 { n.zoom(4.); }
    assert!((n.cam.alt_km - MAX_ALT_KM).abs() < 1e-9 && MAX_ALT_KM >= 40000.);
}
#[test] fn drag_grabs_the_ground() {
    let mut n = nav(100.);
    n.pan(0., 900., 900.); // drag down by one full view height
    let expect = (100. * 2. * (30f64).to_radians().tan() / 6371.).to_degrees();
    assert!((n.cam.lat - 10. - expect).abs() < 0.1 * expect, "lat {} expected +{expect}", n.cam.lat);
    assert!((n.cam.lon - 20.).abs() < 1e-9);
    let mut n = nav(100.);
    n.pan(900., 0., 900.); // drag right -> view moves west
    assert!(n.cam.lon < 20.);
    let mut s = nav(0.2);
    s.pan(0., 900., 900.); // street level moves only a few hundred metres
    assert!((s.cam.lat - 10.).abs() < 0.01 && (s.cam.lat - 10.).abs() > 1e-4);
}
#[test] fn pan_follows_heading() {
    let mut n = nav(100.);
    n.cam.heading_deg = 90.; // screen-up is east
    n.pan(0., 900., 900.);
    assert!(n.cam.lon > 20.5 && (n.cam.lat - 10.).abs() < 0.05, "{} {}", n.cam.lat, n.cam.lon);
}
#[test] fn poles_and_wrapping() {
    let mut n = nav(5000.);
    for _ in 0..50 { n.pan(0., 900., 900.); }
    assert!(n.cam.lat <= 89.9 && n.cam.lat.is_finite());
    n.rotate(-30.);
    assert!((n.cam.heading_deg - 330.).abs() < 1e-9);
    for _ in 0..30 { n.pan(900., 0., 900.); }
    assert!(n.cam.lon >= -180. && n.cam.lon <= 180.);
    n.tilt(200.);
    assert!(n.cam.tilt_deg <= MAX_TILT_DEG && MAX_TILT_DEG <= 85.);
    n.tilt(-500.);
    assert_eq!(n.cam.tilt_deg, 0.);
}
#[test] fn fly_to_and_reset() {
    let mut n = nav(100.);
    n.fly_to(37.77, -122.42, 2.);
    assert_eq!((n.cam.lat, n.cam.lon, n.cam.alt_km), (37.77, -122.42, 2.));
    n.reset();
    assert_eq!((n.cam.lat, n.cam.lon, n.cam.alt_km), (10., 20., 100.));
}

fn ground_at(c: &EarthCam, x: f64, y: f64, w: usize, h: usize) -> Option<gpui_hello::geo::DVec3> {
    let d = c.ray(x, y, w, h);
    gpui_hello::earth::ray_sphere(c.eye(), d, gpui_hello::geo::EARTH_RADIUS_KM).map(|t| c.eye() + d * t)
}
#[test] fn zoom_at_keeps_the_point_under_the_cursor() {
    let (w, h) = (200usize, 150usize);
    for (alt, tilt, hdg, sx, sy) in [(2000.0, 0.0, 0.0, 160.0, 40.0), (20.0, 0.0, 30.0, 20.0, 130.0), (5.0, 50.0, 300.0, 150.0, 110.0)] {
        let mut n = EarthNav::new(EarthCam { lat: 40., lon: -100., alt_km: alt, heading_deg: hdg, tilt_deg: tilt, fov_y_deg: 60. });
        let g0 = ground_at(&n.cam, sx, sy, w, h).unwrap();
        n.zoom_at(0.5, sx, sy, w, h);
        assert!((n.cam.alt_km - alt * 0.5).abs() < 1e-9 * alt);
        let g1 = ground_at(&n.cam, sx, sy, w, h).unwrap();
        let err = (g1 - g0).length();
        assert!(err < alt * 0.01, "alt {alt}: cursor point drifted {err} km");
    }
    // cursor off the globe (space): plain zoom, camera centre unchanged
    let mut n = EarthNav::new(EarthCam { lat: 40., lon: -100., alt_km: 30000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. });
    n.zoom_at(0.5, 1.0, 1.0, w, h);
    assert!((n.cam.lat - 40.).abs() < 1e-9 && (n.cam.lon + 100.).abs() < 1e-9);
}
