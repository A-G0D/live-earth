use std::path::Path;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    div, img, prelude::*, px, rgb, size, App, Application, Bounds, Context, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point,
    Pixels, Render, RenderImage, ScrollWheelEvent, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_hello::{
    earth::{render_earth, EarthCam, EarthScene},
    earthnav::EarthNav,
    gestures,
    gestures::Gesture,
    render3d::Texture,
    tiles::{spawn_fetcher, TileCache},
};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
const HINTS: &str = "drag pan · scroll pan · cmd/ctrl+scroll or pinch zoom · rotate gesture · \
shift+scroll tilt · alt+scroll rotate · right-drag rotate/tilt · double-click or smart zoom · \
r reset · d daylight";
/// Asset ids sent over the loader channel.
const BASE: u8 = 0;
const NIGHT: u8 = 1;
const STARS: u8 = 2;

fn home_cam() -> EarthCam {
    EarthCam {
        lat: 20.0,
        lon: -40.0,
        alt_km: 20000.0,
        heading_deg: 0.0,
        tilt_deg: 0.0,
        fov_y_deg: 40.0,
    }
}

/// Swap BGRA rows from `render_earth` into RGBA and wrap them for gpui.
fn to_render_image(buf: &[u8], w: usize, h: usize) -> Option<Arc<RenderImage>> {
    if w == 0 || h == 0 || buf.len() < w * h * 4 {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for p in buf.chunks_exact(4) {
        rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    let frame = image::Frame::new(image::RgbaImage::from_raw(w as u32, h as u32, rgba)?);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

struct Viewer {
    nav: EarthNav,
    scene: EarthScene,
    tiles: Arc<TileCache>,
    image: Option<Arc<RenderImage>>,
    dirty: bool,
    last_size: (usize, usize),
    rendered_half: bool,
    drag: Option<(Point<Pixels>, bool)>, // (last position, right button)
    focus: FocusHandle,
    asset_rx: mpsc::Receiver<(u8, Result<Texture, String>)>,
    base_status: String,
    night_status: String,
    stars_status: String,
    last_input: Instant,
    last_render: Instant,
    last_tiles_len: usize,
    frame_ms: f32,
}

impl Viewer {
    fn new(cx: &mut Context<Self>) -> Self {
        let tiles = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 19, 6000));
        spawn_fetcher(tiles.clone(), "gpui-hello-globe/0.1");

        let (tx, asset_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let assets = [
                (BASE, "assets/earth/bmng_dec_21600.jpg"),
                (NIGHT, "assets/earth/blackmarble_2016_13500.jpg"),
                (STARS, "assets/stars/starmap_2020_16k.exr"),
            ];
            for (which, path) in assets {
                let _ = tx.send((which, Texture::load(Path::new(path))));
            }
        });

        let mut scene = EarthScene {
            unix_time: unix_now(),
            star_gain: 1.0,
            ..Default::default()
        };
        scene.imagery = Some(tiles.clone());
        let now = Instant::now();
        Self {
            nav: EarthNav::new(home_cam()),
            scene,
            tiles,
            image: None,
            dirty: true,
            last_size: (0, 0),
            rendered_half: false,
            drag: None,
            focus: cx.focus_handle(),
            asset_rx,
            base_status: "base: loading…".to_string(),
            night_status: "night: loading…".to_string(),
            stars_status: "stars: loading…".to_string(),
            last_input: now,
            last_render: now,
            last_tiles_len: 0,
            frame_ms: 0.0,
        }
    }

    fn input(&mut self) {
        self.last_input = Instant::now();
        self.dirty = true;
    }

    fn install_asset(&mut self, which: u8, result: Result<Texture, String>) {
        let (slot, status, name) = match which {
            BASE => (&mut self.scene.base, &mut self.base_status, "base"),
            NIGHT => (&mut self.scene.night, &mut self.night_status, "night"),
            _ => (&mut self.scene.stars, &mut self.stars_status, "stars"),
        };
        match result {
            Ok(t) => {
                *status = format!("{name}: {}x{}", t.width, t.height);
                *slot = Some(Arc::new(t));
            }
            Err(e) => *status = format!("{name}: {e}"),
        }
    }
}

fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let w = ((f32::from(viewport.width) * scale).round() as usize).max(1);
        let h = ((f32::from(viewport.height) * scale).round() as usize).max(1);

        if self.dirty || self.last_size != (w, h) {
            // While the user is actively dragging, render at half resolution
            // and let the <img> element scale it up.
            let half = self.last_input.elapsed() < Duration::from_millis(200);
            let (rw, rh) = if half { (w / 2, h / 2) } else { (w, h) };
            let (rw, rh) = (rw.max(1), rh.max(1));

            if let Some(old) = self.image.take() {
                let _ = window.drop_image(old);
            }
            self.scene.unix_time = unix_now();
            let t0 = Instant::now();
            let buf = render_earth(&self.scene, &self.nav.cam, rw, rh);
            self.frame_ms = t0.elapsed().as_secs_f32() * 1e3;
            self.image = to_render_image(&buf, rw, rh);
            self.rendered_half = half;
            self.last_size = (w, h);
            self.last_render = Instant::now();
            self.dirty = false;
        }

        let cam = &self.nav.cam;
        let overlay = div()
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .px(px(8.))
            .py(px(6.))
            .max_w(px(560.))
            .text_color(rgb(0xffffff))
            .text_sm()
            .flex()
            .flex_col()
            .child(self.base_status.clone())
            .child(self.night_status.clone())
            .child(self.stars_status.clone())
            .child(format!(
                "alt {:.2} km  lat {:.4} lon {:.4}  hdg {:.0} tilt {:.0}",
                cam.alt_km, cam.lat, cam.lon, cam.heading_deg, cam.tilt_deg
            ))
            .child(format!("tiles {} cached", self.tiles.len()))
            .child(format!(
                "d: daylight {}",
                if self.scene.daylight { "on" } else { "off" }
            ))
            .child(format!("{:.1} ms/frame", self.frame_ms))
            .child(HINTS)
            .child("Imagery © Esri, Vantor, Earthstar Geographics, GIS User Community · NASA Blue/Black Marble");

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x101010))
            .track_focus(&self.focus)
            .on_scroll_wheel(cx.listener(
                |this: &mut Self, event: &ScrollWheelEvent, window: &mut Window, cx| {
                    let d = event.delta.pixel_delta(px(16.));
                    let s = f64::from(window.scale_factor());
                    let m = event.modifiers;
                    if m.platform || m.control {
                        this.nav.zoom((-f64::from(d.y) * 0.01).exp());
                    } else if m.shift {
                        this.nav.tilt(f64::from(d.y) * 0.2);
                    } else if m.alt {
                        this.nav.rotate(f64::from(d.x) * 0.2);
                    } else {
                        let h = f64::from(window.viewport_size().height) * s;
                        this.nav.pan(f64::from(d.x) * s, f64::from(d.y) * s, h);
                    }
                    this.input();
                    cx.notify();
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    |this: &mut Self, event: &MouseDownEvent, _window: &mut Window, cx| {
                        if event.click_count == 2 {
                            this.nav.zoom(0.5);
                        } else {
                            this.drag = Some((event.position, false));
                        }
                        this.input();
                        cx.notify();
                    },
                ),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(
                    |this: &mut Self, event: &MouseDownEvent, _window: &mut Window, cx| {
                        this.drag = Some((event.position, true));
                        this.input();
                        cx.notify();
                    },
                ),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this: &mut Self, _: &MouseUpEvent, _window: &mut Window, cx| {
                    this.drag = None;
                    this.input();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this: &mut Self, _: &MouseUpEvent, _window: &mut Window, cx| {
                    this.drag = None;
                    this.input();
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(
                    |this: &mut Self, event: &MouseMoveEvent, window: &mut Window, cx| {
                        if let Some((last, right)) = this.drag {
                            if event.pressed_button.is_some() {
                                let s = f64::from(window.scale_factor());
                                let dx = f64::from((event.position - last).x) * s;
                                let dy = f64::from((event.position - last).y) * s;
                                if right {
                                    this.nav.rotate(dx * 0.3);
                                    this.nav.tilt(dy * 0.3);
                                } else {
                                    let h = f64::from(window.viewport_size().height) * s;
                                    this.nav.pan(dx, dy, h);
                                }
                                this.drag = Some((event.position, right));
                                this.input();
                                cx.notify();
                            }
                        }
                    },
                ),
            )
            .on_key_down(
                cx.listener(|this: &mut Self, event: &KeyDownEvent, _window: &mut Window, cx| {
                    match event.keystroke.key.as_str() {
                        "r" => this.nav.reset(),
                        "d" => this.scene.daylight = !this.scene.daylight,
                        _ => return,
                    }
                    this.input();
                    cx.notify();
                }),
            );

        if let Some(image) = self.image.clone() {
            root = root.child(img(image).size_full());
        }
        root.child(overlay)
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let rx = gestures::install();

        let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
        let view = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("gpui Earth".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(Viewer::new);
                    let focus = view.read(cx).focus.clone();
                    window.focus(&focus);

                    view.update(cx, |_, cx| {
                        cx.spawn(async move |this, cx| {
                            loop {
                                cx.background_executor()
                                    .timer(Duration::from_millis(8))
                                    .await;
                                let alive = this
                                    .update(cx, |view, cx| {
                                        let mut got = false;
                                        let now = Instant::now();

                                        // Sun motion: redraw at least once a second.
                                        if now.duration_since(view.last_render)
                                            >= Duration::from_millis(1000)
                                        {
                                            got = true;
                                        }
                                        // Upgrade a half-resolution frame once input settles.
                                        if view.rendered_half
                                            && now.duration_since(view.last_input)
                                                >= Duration::from_millis(200)
                                        {
                                            got = true;
                                        }
                                        // Tiles land in the cache from the fetcher thread.
                                        let n = view.tiles.len();
                                        if n != view.last_tiles_len {
                                            view.last_tiles_len = n;
                                            got = true;
                                        }

                                        while let Ok(gesture) = rx.try_recv() {
                                            match gesture {
                                                Gesture::Magnify(m) => {
                                                    view.nav.zoom(1.0 / (1.0 + f64::from(m)))
                                                }
                                                Gesture::Rotate(deg) => {
                                                    view.nav.rotate(-f64::from(deg))
                                                }
                                                Gesture::SmartMagnify => view.nav.zoom(0.25),
                                            }
                                            view.last_input = now;
                                            got = true;
                                        }
                                        while let Ok((which, result)) = view.asset_rx.try_recv() {
                                            view.install_asset(which, result);
                                            got = true;
                                        }
                                        if got {
                                            view.dirty = true;
                                            cx.notify();
                                        }
                                    })
                                    .is_ok();
                                if !alive {
                                    break;
                                }
                            }
                        })
                        .detach();
                    });
                    view
                },
            )
            .expect("failed to open window");
        let _ = view;
        cx.activate(true);
    });
}
