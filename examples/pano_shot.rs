//! Headless street-view check: fetch the nearest Panoramax 360 near a point and save one view.
use gpui_hello::streetview::{render_pano, spawn_pano_fetcher};
use std::sync::mpsc::channel;

fn main() {
    let (lat, lon) = (37.8030633, -122.4181715); // SF, Russian Hill
    let (req_tx, req_rx) = channel();
    let (tx, rx) = channel();
    spawn_pano_fetcher(req_rx, tx);
    req_tx.send((lat, lon)).unwrap();
    let (panos, got) = rx.recv().unwrap();
    println!("panos {}", panos.len());
    let (pano, img) = got.expect("no 360 pano loaded");
    println!("pano {} {}x{} az {} {}", pano.id, img.w, img.h, pano.azimuth_deg, pano.datetime);
    let (w, h) = (1200usize, 800usize);
    for (name, heading) in [("n", 0.0), ("e", 90.0)] {
        let bgra = render_pano(&img, pano.azimuth_deg, heading, 0.0, 75.0, w, h);
        let rgba: Vec<u8> = bgra.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap().save(format!("target/tmp/pano_{name}.png")).unwrap();
    }
}
