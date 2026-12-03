//! Live check: fetch buildings around a point into assets/osm and print the count.
use gpui_hello::buildings::spawn_building_fetcher;
use std::sync::mpsc::channel;

fn main() {
    let (req_tx, req_rx) = channel();
    let (tx, rx) = channel();
    spawn_building_fetcher(req_rx, tx, "assets/osm".into());
    req_tx.send((37.8032, -122.4182)).unwrap();
    let t = std::time::Instant::now();
    let (b, streets) = rx.recv().unwrap();
    println!(
        "buildings {} streets {} in {:.1} s",
        b.len(),
        streets.len(),
        t.elapsed().as_secs_f64()
    );
}
