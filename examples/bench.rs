fn main() {
    use gpui_hello::render3d::*;
    let (s, c) = (Scene::standard(), Camera::default_view());
    for (w, h) in [(960, 640), (1920, 1280)] {
        let _ = render(&s, &c, w, h);
        let t = std::time::Instant::now();
        for _ in 0..10 { std::hint::black_box(render(&s, &c, w, h)); }
        println!("{w}x{h}: {:.1} ms/frame", t.elapsed().as_secs_f64() * 100.0);
    }
}
