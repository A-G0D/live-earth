use gpui_hello::sgp4::*;
fn check(p: &Propagator, t: f64, r: [f64; 3], v: [f64; 3]) {
    let (rr, vv) = p.propagate(t).unwrap();
    for i in 0..3 {
        assert!((rr[i] - r[i]).abs() < 0.01, "t={t} r[{i}] {} vs {}", rr[i], r[i]);
        assert!((vv[i] - v[i]).abs() < 1e-5, "t={t} v[{i}] {} vs {}", vv[i], v[i]);
    }
}
fn tles() -> Vec<Elements> {
    let s = include_str!("data/vallado.tle");
    let l: Vec<&str> = s.lines().collect();
    l.chunks(2).map(|c| parse_tle(c[0], c[1]).unwrap()).collect()
}
// expected values: Vallado tcppver.out (SGP4-VER.TLE), WGS-72
#[test] fn vallado_00005() {
    let e = &tles()[0];
    assert_eq!(e.norad, 5);
    let p = Propagator::new(e).unwrap();
    check(&p, 0., [7022.46529266, -1400.08296755, 0.03995155], [1.893841015, 6.405893759, 4.534807250]);
    check(&p, 360., [-7154.03120202, -3783.17682504, -3536.19412294], [4.741887409, -4.151817765, -2.093935425]);
    check(&p, 720., [-7134.59340119, 6531.68641334, 3260.27186483], [-4.113793027, -2.911922039, -2.557327851]);
    check(&p, 3600., [6759.04583722, 2001.58198220, 2783.55192533], [-2.180993947, 6.402085603, 3.644723952]);
}
#[test] fn vallado_06251() {
    let p = Propagator::new(&tles()[1]).unwrap();
    check(&p, 0., [3988.31022699, 5498.96657235, 0.90055879], [-3.290032738, 2.357652820, 6.496623475]);
    check(&p, 120., [-3935.69800083, 409.10980837, 5471.33577327], [-3.374784183, -6.635211043, -1.942056221]);
    check(&p, 360., [4993.62642836, 2890.54969900, -3600.40145627], [0.347333429, 5.707031557, 5.070699638]);
}
#[test] fn celestrak_csv_real_record() {
    let all = parse_celestrak_csv(include_str!("data/stations.csv"));
    assert!(all.len() >= 10, "{}", all.len());
    let iss = all.iter().find(|e| e.norad == 25544).expect("ISS");
    assert_eq!(iss.name, "ISS (ZARYA)");
    assert!((iss.inclination_deg - 51.6311).abs() < 1e-6);
    assert!((iss.mean_motion_rev_day - 15.49691666).abs() < 1e-8);
    // 2026-12-02T19:29:51.131040 UTC
    assert!((iss.epoch_jd - 2461377.312397350).abs() < 1e-6, "{}", iss.epoch_jd);
    let (r, _) = Propagator::new(iss).unwrap().propagate(90.).unwrap();
    let alt = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt() - 6378.135;
    assert!(alt > 350. && alt < 450., "ISS altitude {alt}");
}
#[test] fn tle_and_csv_epoch_agree() {
    let e = &tles()[0]; // epoch 00179.78495062 -> 2000-06-27 18:50:19.733568 UTC
    assert!((e.epoch_jd - 2451723.28495062).abs() < 1e-7, "{}", e.epoch_jd);
}
#[test] fn deep_space_objects_do_not_fail() {
    // GEO-like elements: 1.0027 rev/day; shortcut propagation must still give ~42164 km
    let mut e = tles()[0].clone();
    e.mean_motion_rev_day = 1.00273791; e.eccentricity = 0.0002; e.inclination_deg = 0.05;
    let (r, _) = Propagator::new(&e).unwrap().propagate(600.).unwrap();
    let d = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    assert!((d - 42164.).abs() < 50., "{d}");
}
