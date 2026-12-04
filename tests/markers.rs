use gpui_hello::earth::EarthCam;
use gpui_hello::geo::*;
use gpui_hello::markers::*;

const W: usize = 200;
const H: usize = 150;
fn cam() -> EarthCam { EarthCam { lat: 40., lon: -100., alt_km: 2000., heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. } }
fn at(buf: &[u8], x: usize, y: usize) -> [u8; 3] { let i = (y * W + x) * 4; [buf[i + 2], buf[i + 1], buf[i]] }

#[test] fn plane_drawn_at_its_screen_position() {
    let mut buf = vec![0u8; W * H * 4];
    let m = [Marker { pos: lla_to_xyz(40., -100., 10.), color: [255, 200, 0], size: 4.0, heading_deg: Some(90.) }];
    let n = draw_markers(&mut buf, W, H, &cam(), &m);
    assert_eq!(n, 1);
    let hit = (W / 2 - 3..=W / 2 + 3).any(|x| (H / 2 - 3..=H / 2 + 3).any(|y| at(&buf, x, y) == [255, 200, 0]));
    assert!(hit, "marker color near center");
    assert_eq!(at(&buf, 5, 5), [0, 0, 0], "rest untouched");
}
#[test] fn heading_glyph_points_east() {
    let mut buf = vec![0u8; W * H * 4];
    let m = [Marker { pos: lla_to_xyz(40., -100., 10.), color: [255, 255, 255], size: 6.0, heading_deg: Some(90.) }];
    draw_markers(&mut buf, W, H, &cam(), &m);
    let lit: Vec<(usize, usize)> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| at(&buf, x, y) != [0, 0, 0]).collect();
    let cx = lit.iter().map(|p| p.0 as f64).sum::<f64>() / lit.len() as f64;
    let max_x = lit.iter().map(|p| p.0).max().unwrap();
    let min_x = lit.iter().map(|p| p.0).min().unwrap();
    // triangle tip to the east: the farthest lit pixel to the right is farther from the centroid than the leftmost
    assert!((max_x as f64 - cx) > (cx - min_x as f64), "tip east: min {min_x} c {cx} max {max_x}");
}
#[test] fn occluded_and_offscreen_are_skipped() {
    let mut buf = vec![0u8; W * H * 4];
    let m = [
        Marker { pos: lla_to_xyz(-40., 80., 500.), color: [255, 0, 0], size: 3.0, heading_deg: None }, // far side
        Marker { pos: lla_to_xyz(40., -100., 400.), color: [0, 255, 0], size: 3.0, heading_deg: None },
    ];
    assert_eq!(draw_markers(&mut buf, W, H, &cam(), &m), 1);
    assert!(buf.chunks(4).all(|p| p[2] != 255 || p[1] == 255 || p[0] == 255), "no red pixel drawn");
}
#[test] fn pick_nearest_within_radius() {
    let m = [
        Marker { pos: lla_to_xyz(40., -100., 10.), color: [1, 1, 1], size: 3.0, heading_deg: None },
        Marker { pos: lla_to_xyz(-40., 80., 500.), color: [1, 1, 1], size: 3.0, heading_deg: None },
    ];
    assert_eq!(pick(&cam(), W, H, &m, W as f64 / 2. + 3., H as f64 / 2.), Some(0));
    assert_eq!(pick(&cam(), W, H, &m, 10., 10.), None);
}

fn bbox(buf: &[u8]) -> (usize, usize, usize) {
    let lit: Vec<(usize, usize)> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| at(buf, x, y) != [0, 0, 0]).collect();
    if lit.is_empty() { return (0, 0, 0); }
    let w = lit.iter().map(|p| p.0).max().unwrap() - lit.iter().map(|p| p.0).min().unwrap();
    let h = lit.iter().map(|p| p.1).max().unwrap() - lit.iter().map(|p| p.1).min().unwrap();
    (lit.len(), w, h)
}
#[test] fn plane_3d_is_a_shaded_shape_oriented_by_heading() {
    // top-down at 3 km over the plane (at 1 km), north up
    let c = EarthCam { lat: 40., lon: -100., alt_km: 3., heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. };
    let shot = |hdg: f64| {
        let mut buf = vec![0u8; W * H * 4];
        let n = draw_planes_3d(&mut buf, W, H, &c, &[Plane3d { pos: lla_to_xyz(40., -100., 1.0), heading_deg: hdg, color: [255, 200, 40] }]);
        assert_eq!(n, 1);
        buf
    };
    let (n_e, w_e, h_e) = bbox(&shot(90.));
    let (n_n, w_n, h_n) = bbox(&shot(0.));
    assert!(n_e > 30 && n_n > 30, "visible: {n_e} {n_n} px");
    assert!(n_e < W * H / 4, "not a screen-filling blob: {n_e}");
    // fuselage longer than wingspan-in-silhouette is not guaranteed, so compare the two headings
    assert!((w_e as i64 - h_e as i64) * (w_n as i64 - h_n as i64) <= 0 && (w_e, h_e) != (w_n, h_n), "rotates with heading: east {w_e}x{h_e} north {w_n}x{h_n}");
    // more than one shade: faces lit differently
    let buf = shot(45.);
    let mut shades: Vec<[u8; 3]> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| at(&buf, x, y)).filter(|p| *p != [0, 0, 0]).collect();
    shades.sort(); shades.dedup();
    assert!(shades.len() >= 2, "shaded, not flat: {shades:?}");
}
#[test] fn plane_3d_behind_globe_not_drawn() {
    let c = EarthCam { lat: 40., lon: -100., alt_km: 3., heading_deg: 0., tilt_deg: 0., fov_y_deg: 60. };
    let mut buf = vec![0u8; W * H * 4];
    let n = draw_planes_3d(&mut buf, W, H, &c, &[Plane3d { pos: lla_to_xyz(-40., 80., 10.0), heading_deg: 0., color: [255, 255, 255] }]);
    assert_eq!(n, 0);
    assert!(buf.iter().all(|&b| b == 0));
}
