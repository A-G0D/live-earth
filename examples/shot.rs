// headless check: loads the moon texture, renders views to target/tmp/*.png (no window)
fn main() {
    use gpui_hello::render3d::*;
    let mut s = Scene::standard();
    let t0 = std::time::Instant::now();
    let tex = Texture::load(std::path::Path::new("assets/lroc_color_poles.tif")).expect("texture");
    println!("load {}x{} in {:.1}s", tex.width, tex.height, t0.elapsed().as_secs_f32());
    s.texture = Some(std::sync::Arc::new(tex));
    for (name, yaw, pitch, dist) in [("full", -0.64, 0.37, 4.5), ("half", 0.93, 0.2, 4.5), ("close", -0.64, 0.37, 1.5)] {
        let mut c = Camera::default_view();
        c.yaw = yaw; c.pitch = pitch; c.distance = dist;
        let (w, h) = (1200, 900);
        let t = std::time::Instant::now();
        let mut px = render(&s, &c, w, h);
        println!("{name}: {:.0} ms", t.elapsed().as_secs_f32() * 1000.);
        for p in px.chunks_mut(4) { p.swap(0, 2); }
        image::RgbaImage::from_raw(w as u32, h as u32, px).unwrap().save(format!("target/tmp/{name}.png")).unwrap();
    }
}
