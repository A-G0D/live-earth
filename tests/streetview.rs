use gpui_hello::streetview::{nearest_360, parse_search, render_pano, search_url, Pano, PanoImage};

fn fixture() -> Vec<Pano> {
    parse_search(&std::fs::read_to_string("tests/data/panoramax_search.json").unwrap()).unwrap()
}

#[test]
fn parses_panoramax_search() {
    let p = fixture();
    assert_eq!(p.len(), 5);
    let a = &p[0];
    assert!(a.id.starts_with("f8bbe141"));
    assert!((a.lat - 37.808490832).abs() < 1e-9 && (a.lon + 122.415247421).abs() < 1e-9);
    assert_eq!(a.azimuth_deg, 96.0);
    assert_eq!(a.fov_deg, 74.0);
    assert_eq!(a.license, "CC-BY-SA-4.0");
    assert!(a.sd_url.ends_with("/sd.jpg"));
    assert_eq!(a.hd_url, "https://panoramax.mapcomplete.org/permanent/f8/bb/e1/41/3939-43b1-9c01-b927c2b4a2c2.jpg");
    assert!(parse_search("{\"features\": 3}").is_err());
}

#[test]
fn nearest_skips_non_360() {
    let p = fixture();
    // closest photo to its own spot is the 74-degree one, which is not a panorama
    let n = nearest_360(&p, 37.808490832, -122.415247421).unwrap();
    assert_eq!(n.fov_deg, 360.0);
    let n = nearest_360(&p, 37.8030098, -122.4181483).unwrap();
    assert!(n.id.starts_with("5ab49b42"));
    assert!(nearest_360(&p[..1], 37.8, -122.4).is_none());
}

#[test]
fn url_has_bbox_around_point() {
    let u = search_url(37.8, -122.4, 100.0);
    assert!(u.starts_with("https://api.panoramax.xyz/api/search?bbox="));
    let bbox: Vec<f64> = u.split("bbox=").nth(1).unwrap().split('&').next().unwrap()
        .split(',').map(|s| s.parse().unwrap()).collect();
    // minlon,minlat,maxlon,maxlat, ~100 m each way
    assert!(bbox[0] < -122.4 && bbox[2] > -122.4 && bbox[1] < 37.8 && bbox[3] > 37.8);
    assert!((bbox[3] - bbox[1] - 0.0018).abs() < 0.0003, "{bbox:?}");
}

/// Equirect test image: left half red, right half blue, top 10% green.
fn test_image() -> PanoImage {
    let (w, h) = (360usize, 180usize);
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let c = if y < 18 { [0, 255, 0] } else if x < w / 2 { [255, 0, 0] } else { [0, 0, 255] };
            rgb[(y * w + x) * 3..][..3].copy_from_slice(&c);
        }
    }
    PanoImage { w, h, rgb }
}

fn centre(buf: &[u8], w: usize, h: usize) -> [u8; 3] {
    let i = ((h / 2) * w + w / 2) * 4;
    [buf[i + 2], buf[i + 1], buf[i]] // BGRA -> RGB
}

#[test]
fn render_pano_orientation() {
    let img = test_image();
    // image centre column faces the camera azimuth; azimuth 0: east (u=0.75) is blue, west red
    let b = render_pano(&img, 0.0, 90.0, 0.0, 60.0, 64, 48);
    assert_eq!(b.len(), 64 * 48 * 4);
    assert_eq!(centre(&b, 64, 48), [0, 0, 255]);
    assert_eq!(centre(&render_pano(&img, 0.0, 270.0, 0.0, 60.0, 64, 48), 64, 48), [255, 0, 0]);
    // azimuth 180 rotates the image half a turn: east now samples u=0.25 (red)
    assert_eq!(centre(&render_pano(&img, 180.0, 90.0, 0.0, 60.0, 64, 48), 64, 48), [255, 0, 0]);
    // looking up 85 degrees hits the green top band
    assert_eq!(centre(&render_pano(&img, 0.0, 90.0, 85.0, 60.0, 64, 48), 64, 48), [0, 255, 0]);
    assert!(b.chunks(4).all(|p| p[3] == 255));
}

#[test]
fn enter_only_when_low_and_close() {
    use gpui_hello::streetview::pano_to_enter;
    let p = fixture();
    // 82d26db2 sits at 37.8030633,-122.4181715; ~11 m north of it
    let (lat, lon) = (37.8031633, -122.4181715);
    assert!(pano_to_enter(&p, 0.05, lat, lon).is_some());
    assert!(pano_to_enter(&p, 0.5, lat, lon).is_none(), "too high");
    assert!(pano_to_enter(&p, 0.05, lat + 0.001, lon).is_none(), "~110 m away");
}
