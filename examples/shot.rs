// headless check: real moon albedo + LOLA relief + star map -> target/tmp/*.png (no window)
// usage: cargo run --example shot -- [star_gain] [relief_scale]
use gpui_hello::render3d::*;
use std::{path::Path, sync::Arc, time::Instant};
fn main() {
    let a: Vec<f32> = std::env::args().skip(1).filter_map(|s| s.parse().ok()).collect();
    let mut s = Scene::standard();
    let t = Instant::now();
    s.texture = Some(Arc::new(Texture::load(Path::new("assets/lroc_color_poles.tif")).unwrap()));
    s.relief = Some(Arc::new(HeightMap::load(Path::new("assets/ldem/ldem_64_uint.tif")).unwrap()));
    s.stars = Some(Arc::new(Texture::load(Path::new("assets/stars/starmap_2020_16k.exr")).unwrap()));
    s.star_gain = *a.first().unwrap_or(&1.0);
    s.relief_scale = *a.get(1).unwrap_or(&1.0);
    println!("load {:.1}s", t.elapsed().as_secs_f32());
    for (name, yaw, pitch, dist) in [("full", -0.64, 0.37, 4.5), ("half", 0.93, 0.2, 4.5), ("close", 0.75, 0.25, 1.35)] {
        let mut c = Camera::default_view();
        c.yaw = yaw; c.pitch = pitch; c.distance = dist;
        let (w, h) = (1200, 900);
        let t = Instant::now();
        let mut px = render(&s, &c, w, h);
        println!("{name}: {:.0} ms", t.elapsed().as_secs_f32() * 1000.);
        for p in px.chunks_mut(4) { p.swap(0, 2); }
        image::RgbaImage::from_raw(w as u32, h as u32, px).unwrap().save(format!("target/tmp/{name}.png")).unwrap();
    }
}
