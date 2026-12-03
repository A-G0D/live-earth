use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, px, rgb, size, App, Application, Bounds, Context, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, RenderImage, ScrollWheelEvent, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_hello::{gestures, gestures::Gesture, nav::Nav, render3d, render3d::Scene};

struct Viewer {
    nav: Nav,
    scene: Scene,
    image: Option<Arc<RenderImage>>,
    dirty: bool,
    last_size: (usize, usize),
    drag: Option<(Point<Pixels>, bool)>, // (last position, panning)
    focus: FocusHandle,
    texture_rx: mpsc::Receiver<Result<render3d::Texture, String>>,
    texture_status: String,
}

impl Viewer {
    fn new(cx: &mut Context<Self>) -> Self {
        let (tx, texture_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = render3d::Texture::load(std::path::Path::new(
                "assets/lroc_color_poles.tif",
            ));
            let _ = tx.send(result);
        });
        Self {
            nav: Nav::new(render3d::Camera::default_view()),
            scene: Scene::standard(),
            image: None,
            dirty: true,
            last_size: (0, 0),
            drag: None,
            focus: cx.focus_handle(),
            texture_rx,
            texture_status: "moon texture: loading…".to_string(),
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let w = ((f32::from(viewport.width) * scale).round() as usize).max(1);
        let h = ((f32::from(viewport.height) * scale).round() as usize).max(1);

        if self.dirty || self.last_size != (w, h) {
            if let Some(old) = self.image.take() {
                let _ = window.drop_image(old);
            }
            let buf = render3d::render(&self.scene, &self.nav.cam, w, h);
            if let Some(rgba) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                let frame = image::Frame::new(rgba);
                self.image = Some(Arc::new(RenderImage::new(vec![frame])));
            }
            self.last_size = (w, h);
            self.dirty = false;
        }

        let mut overlay = div()
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .px(px(8.))
            .py(px(6.))
            .max_w(px(420.))
            .text_color(rgb(0xffffff))
            .text_sm()
            .flex()
            .flex_col();
        for (i, light) in self.scene.lights.iter().enumerate() {
            overlay = overlay.child(format!(
                "{} {} {}",
                i + 1,
                light.name,
                if light.enabled { "on" } else { "off" }
            ));
        }
        overlay = overlay.child(self.texture_status.clone());
        overlay = overlay.child(
            "scroll orbit · shift+scroll pan · cmd+scroll or pinch zoom · rotate gesture roll · \
             2-finger double-tap smart zoom · drag orbit · right/alt-drag pan · double-click or R reset",
        );

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x101010))
            .track_focus(&self.focus)
            .on_scroll_wheel(cx.listener(
                |this: &mut Self, event: &ScrollWheelEvent, _window: &mut Window, cx| {
                    let d = event.delta.pixel_delta(px(16.));
                    let m = event.modifiers;
                    if m.platform || m.control {
                        this.nav.zoom((f32::from(d.y) * 0.01).exp());
                    } else if m.shift {
                        this.nav.pan(-f32::from(d.x), f32::from(d.y));
                    } else if m.alt {
                        this.nav.roll(f32::from(d.x) * 0.005);
                    } else {
                        this.nav.orbit(-f32::from(d.x), f32::from(d.y));
                    }
                    this.dirty = true;
                    cx.notify();
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    |this: &mut Self, event: &MouseDownEvent, _window: &mut Window, cx| {
                        if event.click_count == 2 {
                            this.nav.reset();
                        } else {
                            this.drag = Some((event.position, event.modifiers.alt));
                        }
                        this.dirty = true;
                        cx.notify();
                    },
                ),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(
                    |this: &mut Self, event: &MouseDownEvent, _window: &mut Window, cx| {
                        this.drag = Some((event.position, true));
                        this.dirty = true;
                        cx.notify();
                    },
                ),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this: &mut Self, _: &MouseUpEvent, _window: &mut Window, cx| {
                    this.drag = None;
                    this.dirty = true;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this: &mut Self, _: &MouseUpEvent, _window: &mut Window, cx| {
                    this.drag = None;
                    this.dirty = true;
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(
                    |this: &mut Self, event: &MouseMoveEvent, _window: &mut Window, cx| {
                        if let Some((last, pan)) = this.drag {
                            if event.pressed_button.is_some() {
                                let dx = f32::from((event.position - last).x);
                                let dy = f32::from((event.position - last).y);
                                if pan {
                                    this.nav.pan(-dx, dy);
                                } else {
                                    this.nav.orbit(-dx, -dy);
                                }
                                this.drag = Some((event.position, pan));
                                this.dirty = true;
                                cx.notify();
                            }
                        }
                    },
                ),
            )
            .on_key_down(
                cx.listener(|this: &mut Self, event: &KeyDownEvent, _window: &mut Window, cx| {
                    let mut handled = true;
                    match event.keystroke.key.as_str() {
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                            let digit = event.keystroke.key.as_bytes()[0];
                            let i = (digit - b'1') as usize;
                            if let Some(light) = this.scene.lights.get_mut(i) {
                                light.enabled = !light.enabled;
                            }
                        }
                        "r" => this.nav.reset(),
                        _ => handled = false,
                    }
                    if handled {
                        this.dirty = true;
                        cx.notify();
                    }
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
                        title: Some("gpui 3D".into()),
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
                                let mut got = false;
                                let alive = this
                                    .update(cx, |view, cx| {
                                        while let Ok(gesture) = rx.try_recv() {
                                            match gesture {
                                                Gesture::Magnify(m) => view.nav.zoom(1.0 + m),
                                                Gesture::Rotate(deg) => {
                                                    view.nav.roll(deg.to_radians())
                                                }
                                                Gesture::SmartMagnify => view.nav.smart_zoom(),
                                            }
                                            got = true;
                                        }
                                        while let Ok(result) = view.texture_rx.try_recv() {
                                            match result {
                                                Ok(texture) => {
                                                    view.texture_status = format!(
                                                        "moon texture: {}x{}",
                                                        texture.width, texture.height
                                                    );
                                                    view.scene.texture =
                                                        Some(Arc::new(texture));
                                                }
                                                Err(e) => {
                                                    view.texture_status =
                                                        format!("moon texture: {e}");
                                                }
                                            }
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
