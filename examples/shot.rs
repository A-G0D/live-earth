// renders a close back view to target/tmp/close.png (no window)
fn main() {
    use gpui_hello::render3d::*;
    let s = Scene::standard();
    let mut c = Camera::default_view();
    c.yaw = 1.05; c.pitch = -1.2; c.distance = 2.6;
    let (w, h) = (640, 600);
    let mut px = render(&s, &c, w, h);
    for p in px.chunks_mut(4) { p.swap(0, 2); }
    image::RgbaImage::from_raw(w as u32, h as u32, px).unwrap().save("target/tmp/close.png").unwrap();
}
