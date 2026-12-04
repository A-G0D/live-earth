use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    div, img, prelude::*, px, rgb, rgba, size, App, Application, Bounds, Context, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point,
    Pixels, Render, RenderImage, ScrollWheelEvent, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_hello::{
    buildings::{draw_buildings, merge_buildings, spawn_building_fetcher, Building},
    earth::{render_earth, EarthCam, EarthScene},
    earthnav::EarthNav,
    geo::lla_to_xyz,
    gestures,
    gestures::Gesture,
    labels::{place, Label, LabelKind},
    live::{fetch_celestrak, merge, spawn_adsb_mil, spawn_adsblol, spawn_opensky, Plane, SatSet},
    markers::{draw_markers, draw_planes_3d, pick, Marker, Plane3d},
    render3d::Texture,
    streetview::{pano_to_enter, render_pano, spawn_pano_fetcher, Pano, PanoImage},
    tiles::{spawn_fetcher, TileCache},
    vehicles::{countdown, spawn_launches, spawn_vehicles, Kind, Launch, Vehicle},
};

const ESRI: &str = "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
const GIBS_NIGHT: &str = "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png";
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

/// Great-circle distance in metres, used to throttle pano lookups.
fn distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

/// Swap BGRA rows from `render_earth` into RGBA and wrap them for gpui.
fn to_render_image(buf: &[u8], w: usize, h: usize) -> Option<Arc<RenderImage>> {
    if w == 0 || h == 0 || buf.len() < w * h * 4 {
        return None;
    }
    // gpui's RenderImage holds BGRA (its own loader swaps RGBA->BGRA), and render_earth
    // already writes BGRA: pass it through. Swapping here turned the ocean orange.
    let bgra = buf[..w * h * 4].to_vec();
    let frame = image::Frame::new(image::RgbaImage::from_raw(w as u32, h as u32, bgra)?);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

struct Viewer {
    nav: EarthNav,
    scene: EarthScene,
    tiles: Arc<TileCache>,
    /// Fine NASA GIBS night-lights tiles, used up close on the night side.
    night_tiles: Arc<TileCache>,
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
    planes: Vec<Plane>,
    plane_rx: mpsc::Receiver<Vec<Plane>>,
    /// Boats and trains from the surface-vehicle poller.
    vehicles: Vec<Vehicle>,
    vehicle_rx: mpsc::Receiver<Vec<Vehicle>>,
    /// Upcoming rocket launches (pads and countdown).
    launches: Vec<Launch>,
    launch_rx: mpsc::Receiver<Vec<Launch>>,
    sats: Option<SatSet>,
    sat_rx: mpsc::Receiver<SatSet>,
    adsb_center: Arc<Mutex<(f64, f64, bool)>>,
    show_planes: bool,
    show_sats: bool,
    selected: Option<(bool, usize)>, // (is_sat, index)
    last_markers: Vec<Marker>,
    /// Parallel to `last_markers`: `(is_sat, index)` of the source object.
    marker_src: Vec<(bool, usize)>,
    /// Pixel size of the frame the markers were drawn into.
    marker_px: (usize, usize),
    /// Physical pixel size of the window at that render.
    frame_px: (f64, f64),
    /// Last pointer position in device pixels; zoom anchors here.
    cursor: (f64, f64),
    down: Option<Point<Pixels>>,
    dragged: bool,
    /// Requests to the background Panoramax fetcher: `(lat, lon)` to look up.
    pano_req: mpsc::Sender<(f64, f64)>,
    pano_rx: mpsc::Receiver<(Vec<Pano>, Option<(Pano, PanoImage)>)>,
    /// Panoramas near the last requested point.
    panos: Vec<Pano>,
    /// The nearest 360° pano and its decoded image, waiting to be entered.
    pending: Option<(Pano, PanoImage)>,
    /// Where and when the last lookup was sent, for throttling requests.
    last_pano_req: Option<(f64, f64, Instant)>,
    /// The street view currently being rendered, if any.
    street: Option<(Pano, PanoImage)>,
    sv_heading: f64,
    sv_pitch: f64,
    sv_fov: f64,
    /// Requests to the background OSM building fetcher: `(lat, lon)` to look up.
    bldg_req: mpsc::Sender<(f64, f64)>,
    bldg_rx: mpsc::Receiver<(Vec<Building>, Vec<Label>)>,
    /// Buildings around the last requested point.
    buildings: Vec<Building>,
    /// Where and when the last building lookup was sent, for throttling requests.
    last_bldg_req: Option<(f64, f64, Instant)>,
    /// Country and city labels, loaded once from assets/labels.
    labels: Vec<Label>,
    /// Number of startup labels (countries + places) in `labels`.
    base_labels: usize,
}

impl Viewer {
    /// Zoom toward the ground under the pointer.
    fn zoom_cursor(&mut self, f: f64, window: &Window) {
        let s = f64::from(window.scale_factor());
        let vp = window.viewport_size();
        let (w, h) = (f64::from(vp.width) * s, f64::from(vp.height) * s);
        self.nav.zoom_at(f, self.cursor.0, self.cursor.1, w as usize, h as usize);
    }

    fn new(cx: &mut Context<Self>) -> Self {
        let tiles = Arc::new(TileCache::new("assets/tiles/esri".into(), ESRI, 20, 6000));
        spawn_fetcher(tiles.clone(), "gpui-hello-globe/0.1");
        let night_tiles = Arc::new(TileCache::new(
            "assets/tiles/blackmarble".into(),
            GIBS_NIGHT,
            8,
            1500,
        ));
        spawn_fetcher(night_tiles.clone(), "gpui-hello-globe/0.1");

        let (tx, asset_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let assets = [
                (BASE, "assets/earth/bmng_200412_21600.jpg"),
                (NIGHT, "assets/earth/blackmarble_2016_13500.jpg"),
                (STARS, "assets/stars/starmap_2020_16k.exr"),
            ];
            for (which, path) in assets {
                let _ = tx.send((which, Texture::load(Path::new(path))));
            }
        });

        let (plane_tx, plane_rx) = mpsc::channel();
        let adsb_center = Arc::new(Mutex::new((0.0, 0.0, false)));
        spawn_opensky(plane_tx.clone());
        spawn_adsblol(adsb_center.clone(), plane_tx.clone());
        spawn_adsb_mil(plane_tx);

        let (vehicle_tx, vehicle_rx) = mpsc::channel();
        spawn_vehicles(vehicle_tx);
        let (launch_tx, launch_rx) = mpsc::channel();
        spawn_launches(launch_tx);

        // Street view: one worker turns requested points into nearby panoramas.
        let (pano_req, pano_req_rx) = mpsc::channel();
        let (pano_tx, pano_rx) = mpsc::channel();
        spawn_pano_fetcher(pano_req_rx, pano_tx);

        // Buildings: one worker fetches OSM footprints around each requested point.
        let (bldg_req, bldg_req_rx) = mpsc::channel();
        let (bldg_tx, bldg_rx) = mpsc::channel();
        spawn_building_fetcher(bldg_req_rx, bldg_tx, "assets/osm".into());

        let (sat_tx, sat_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all("assets/celestrak");
            if let Ok(csv) = fetch_celestrak(Path::new("assets/celestrak/active.csv")) {
                let _ = sat_tx.send(SatSet::from_csv(&csv));
            }
        });

        let mut scene = EarthScene {
            unix_time: unix_now(),
            star_gain: 1.0,
            ..Default::default()
        };
        scene.imagery = Some(tiles.clone());
        scene.night_tiles = Some(night_tiles.clone());
        // Labels: a missing file just means no labels of that kind.
        let mut labels = std::fs::read_to_string("assets/labels/countries.geojson")
            .map(|s| gpui_hello::labels::parse_countries(&s))
            .unwrap_or_default();
        if let Ok(s) = std::fs::read_to_string("assets/labels/places.geojson") {
            labels.extend(gpui_hello::labels::parse_places(&s));
        }
        if let Ok(s) = std::fs::read_to_string("assets/labels/cities500.txt") {
            labels.extend(gpui_hello::labels::parse_geonames(&s));
        }
        let base_labels = labels.len();
        let now = Instant::now();
        Self {
            nav: EarthNav::new(home_cam()),
            scene,
            tiles,
            night_tiles,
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
            planes: Vec::new(),
            plane_rx,
            vehicles: Vec::new(),
            vehicle_rx,
            launches: Vec::new(),
            launch_rx,
            sats: None,
            sat_rx,
            adsb_center,
            show_planes: true,
            show_sats: true,
            selected: None,
            last_markers: Vec::new(),
            marker_src: Vec::new(),
            marker_px: (1, 1),
            frame_px: (1.0, 1.0),
            cursor: (0.0, 0.0),
            down: None,
            dragged: false,
            pano_req,
            pano_rx,
            panos: Vec::new(),
            pending: None,
            last_pano_req: None,
            street: None,
            sv_heading: 0.0,
            sv_pitch: 0.0,
            sv_fov: 75.0,
            bldg_req,
            bldg_rx,
            buildings: Vec::new(),
            last_bldg_req: None,
            labels,
            base_labels,
        }
    }

    /// Zoom the street view by `factor`, leaving it when the view widens too far.
    fn sv_zoom(&mut self, factor: f64) {
        if self.street.is_none() {
            return;
        }
        let fov = self.sv_fov * factor;
        if fov > 100.0 {
            // Scrolled out past the widest useful view: drop back to the globe.
            // keep the pano pending so zooming straight back down re-enters it
            self.pending = self.street.take();
            self.nav.cam.alt_km = 0.15;
        } else {
            self.sv_fov = fov.clamp(30.0, 100.0);
        }
        self.input();
    }

    /// One-line description of the selected object, if it still exists.
    fn selection_text(&self) -> Option<String> {
        let (is_sat, i) = self.selected?;
        if is_sat {
            let name = self.sats.as_ref()?.names().get(i)?.clone();
            let p = self
                .last_markers
                .iter()
                .zip(&self.marker_src)
                .find(|(_, s)| **s == (true, i))
                .map(|(m, _)| m.pos)?;
            Some(format!(
                "selected sat: {name}  alt {:.0} km",
                p.length() - 6371.0
            ))
        } else {
            let p = self.planes.get(i)?;
            Some(format!(
                "selected plane: {} ({})  alt {:.0} m  {:.0} km/h  hdg {:.0}°",
                p.callsign,
                p.icao,
                p.alt_m,
                p.speed_mps * 3.6,
                p.heading_deg
            ))
        }
    }

    /// Build the marker list from satellites and planes, and draw it into `buf`.
    fn draw_traffic(&mut self, buf: &mut [u8], w: usize, h: usize, now: f64) {
        self.last_markers.clear();
        // marker size in px grows only when the camera is close: dots from orbit, icons near the ground
        let near = (1.0 - (self.nav.cam.alt_km / 2000.0).min(1.0)) as f32;
        self.marker_src.clear();
        if self.show_sats {
            if let Some(s) = &self.sats {
                for (i, (name, pos)) in s.names().iter().zip(s.positions(now)).enumerate() {
                    let iss = name.contains("ISS (ZARYA)");
                    self.last_markers.push(Marker {
                        pos,
                        color: if iss { [255, 255, 255] } else { [120, 220, 255] },
                        size: if iss { 2.0 } else { 0.6 },
                        heading_deg: None,
                    });
                    self.marker_src.push((true, i));
                }
            }
        }
        // Close to the ground, aircraft become 3D models instead of flat icons.
        let mut planes_3d = Vec::new();
        if self.show_planes {
            for (i, p) in self.planes.iter().enumerate() {
                let (lat, lon, alt_m) = p.at(now);
                let alt_km = alt_m / 1000.0;
                let pos = lla_to_xyz(lat, lon, alt_km);
                let color = if p.callsign.starts_with("MIL ") {
                    [255, 70, 60]
                } else if p.on_ground {
                    [160, 160, 160]
                } else {
                    [255, 200, 40]
                };
                // Keep the marker (so clicking still works) but hide its 2D icon
                // when the 3D model is drawn in its place.
                let size = if self.nav.cam.alt_km < 50.0 {
                    planes_3d.push(Plane3d {
                        pos,
                        heading_deg: p.heading_deg,
                        color,
                    });
                    0.0
                } else {
                    0.9 + 3.0 * near
                };
                self.last_markers.push(Marker {
                    pos,
                    color,
                    size,
                    heading_deg: Some(p.heading_deg),
                });
                self.marker_src.push((false, i));
            }
            // Surface vehicles ride on the same toggle as aircraft. They are
            // pushed after the planes and never enter `marker_src`, so `pick`
            // ignores them.
            for v in &self.vehicles {
                self.last_markers.push(Marker {
                    pos: lla_to_xyz(v.lat, v.lon, 0.0),
                    color: match v.kind {
                        Kind::Boat => [60, 200, 255],
                        Kind::Train => [80, 255, 120],
                    },
                    size: 0.9 + 3.0 * near,
                    heading_deg: Some(v.heading_deg),
                });
            }
        }
        // Launch pads are drawn regardless of the aircraft toggle.
        for l in &self.launches {
            self.last_markers.push(Marker {
                pos: lla_to_xyz(l.lat, l.lon, 0.0),
                color: [255, 120, 255],
                size: 2.0,
                heading_deg: None,
            });
        }
        draw_markers(buf, w, h, &self.nav.cam, &self.last_markers);
        if !planes_3d.is_empty() {
            draw_planes_3d(buf, w, h, &self.nav.cam, &planes_3d);
        }
        self.marker_px = (w, h);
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

        // Panorama lookups land from the background fetcher here.
        while let Ok((panos, pending)) = self.pano_rx.try_recv() {
            self.panos = panos;
            self.pending = pending;
            self.dirty = true;
        }
        // Building lookups land from the background fetcher here. Merge rather
        // than replace so blocks fetched for an earlier camera position stay put.
        while let Ok((buildings, streets)) = self.bldg_rx.try_recv() {
            merge_buildings(
                &mut self.buildings,
                buildings,
                self.nav.cam.lat,
                self.nav.cam.lon,
                20_000,
            );
            self.labels.truncate(self.base_labels);
            self.labels.extend(streets);
            self.dirty = true;
        }

        let alt_km = self.nav.cam.alt_km;
        let (lat, lon) = (self.nav.cam.lat, self.nav.cam.lon);
        if self.street.is_none() {
            // Below 0.5 km, ask the fetcher for panoramas nearby. Re-ask at most every
            // 3 s and only after moving 30 m; the worker builds `search_url(lat, lon, ..)`.
            if alt_km < 0.5 {
                let due = match self.last_pano_req {
                    None => true,
                    Some((plat, plon, at)) => {
                        at.elapsed() > Duration::from_secs(3)
                            && distance_m(plat, plon, lat, lon) > 30.0
                    }
                };
                if due {
                    let _ = self.pano_req.send((lat, lon));
                    self.last_pano_req = Some((lat, lon, Instant::now()));
                }
            }
            // Below 3 km, ask the fetcher for OSM buildings nearby. Re-ask at most
            // every 3 s and only after moving 200 m.
            if alt_km < 3.0 {
                let due = match self.last_bldg_req {
                    None => true,
                    Some((plat, plon, at)) => {
                        at.elapsed() > Duration::from_secs(3)
                            && distance_m(plat, plon, lat, lon) > 200.0
                    }
                };
                if due {
                    let _ = self.bldg_req.send((lat, lon));
                    self.last_bldg_req = Some((lat, lon, Instant::now()));
                }
            }
            // Enter the pending pano once the camera zooms down onto it.
            let matched = pano_to_enter(&self.panos, alt_km, lat, lon)
                .is_some_and(|p| self.pending.as_ref().is_some_and(|(pp, _)| pp.id == p.id));
            if matched {
                if let Some((pano, img)) = self.pending.take() {
                    self.sv_heading = self.nav.cam.heading_deg;
                    self.sv_pitch = 0.0;
                    self.sv_fov = 75.0;
                    self.street = Some((pano, img));
                    self.dirty = true;
                }
            }
        }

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
            let buf = if self.street.is_some() {
                // Entered a Panoramax pano: draw the equirect panorama instead of
                // the globe, at the same frame size, and skip the traffic markers.
                let (pano, img) = self.street.as_ref().unwrap();
                render_pano(
                    img,
                    pano.azimuth_deg,
                    self.sv_heading,
                    self.sv_pitch,
                    self.sv_fov,
                    rw,
                    rh,
                )
            } else {
                // Warm the next two zoom levels around the view before the
                // current level's own requests are queued by render_earth.
                let mpp = self.nav.cam.alt_km * 1000.0 * 2.0
                    * (self.nav.cam.fov_y_deg.to_radians() / 2.0).tan()
                    / rh as f64;
                let z = gpui_hello::tiles::zoom_for(mpp, self.nav.cam.lat, 20);
                self.tiles.prefetch(lat, lon, (z + 1).min(20), 2);
                self.tiles.prefetch(lat, lon, (z + 2).min(20), 1);
                self.scene.lod_h = h;
                let mut buf = render_earth(&self.scene, &self.nav.cam, rw, rh);
                if self.nav.cam.alt_km < 3.0 {
                    // Below 3 km shading is always daylight, so light the facades from
                    // the camera's own up vector rather than the sun.
                    let sun = lla_to_xyz(self.nav.cam.lat, self.nav.cam.lon, 0.0).normalize();
                    draw_buildings(
                        &mut buf,
                        rw,
                        rh,
                        &self.nav.cam,
                        &self.buildings,
                        sun,
                    );
                }
                let now = self.scene.unix_time;
                self.draw_traffic(&mut buf, rw, rh, now);
                buf
            };
            self.frame_px = (w as f64, h as f64);
            self.frame_ms = t0.elapsed().as_secs_f32() * 1e3;
            self.image = to_render_image(&buf, rw, rh);
            self.rendered_half = half;
            self.last_size = (w, h);
            self.last_render = Instant::now();
            self.dirty = false;
        }

        let mut overlay = div()
            .absolute()
            .bottom(px(6.))
            .left(px(8.))
            .px(px(8.))
            .py(px(6.))
            .max_w(px(560.))
            .text_color(rgba(0xffffff99))
            .text_xs()
            .flex()
            .flex_col();

        if let Some((pano, _)) = &self.street {
            overlay = overlay.child(format!(
                "Street view · Panoramax (CC-BY-SA) · {} · scroll out or Esc to exit",
                pano.datetime
            ));
        }
        if let Some(sel) = self.selection_text() {
            overlay = overlay.child(sel);
        }
        if let Some(l) = self
            .launches
            .iter()
            .filter(|l| l.net_unix > unix_now() - 3600.0) // LL2 "upcoming" keeps just-flown launches
            .min_by(|a, b| a.net_unix.total_cmp(&b.net_unix))
        {
            overlay = overlay.child(format!(
                "{}  {}",
                l.name,
                countdown(unix_now(), l.net_unix)
            ));
        }
        let attribution = "Imagery © Esri, Vantor, Earthstar Geographics, GIS User Community · NASA GIBS · NASA Blue/Black Marble · OpenSky Network · adsb.lol (ODbL) · CelesTrak";
        let attribution = if self.street.is_none()
            && self.nav.cam.alt_km < 3.0
            && !attribution.contains("OpenStreetMap")
        {
            format!("{attribution} · © OpenStreetMap contributors")
        } else {
            attribution.to_string()
        };
        let overlay = overlay.child(attribution);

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
                    if this.street.is_some() {
                        // Scrolling out widens the view until it pops back to the globe.
                        this.sv_zoom((-f64::from(d.y) * 0.01).exp());
                        cx.notify();
                        return;
                    }
                    if m.platform || m.control {
                        this.cursor = (f64::from(event.position.x) * s, f64::from(event.position.y) * s);
                        this.zoom_cursor((-f64::from(d.y) * 0.01).exp(), window);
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
                    |this: &mut Self, event: &MouseDownEvent, window: &mut Window, cx| {
                        if this.street.is_some() {
                            this.drag = Some((event.position, false));
                        } else if event.click_count == 2 {
                            let s = f64::from(window.scale_factor());
                            this.cursor = (f64::from(event.position.x) * s, f64::from(event.position.y) * s);
                            this.zoom_cursor(0.5, window);
                        } else {
                            this.drag = Some((event.position, false));
                            this.down = Some(event.position);
                            this.dragged = false;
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
                cx.listener(
                    |this: &mut Self, event: &MouseUpEvent, window: &mut Window, cx| {
                        let click = this.down.take();
                        let dragged = this.dragged;
                        this.dragged = false;
                        this.drag = None;
                        if click.is_some() && !dragged && this.street.is_none() {
                            let s = f64::from(window.scale_factor());
                            let (mw, mh) = this.marker_px;
                            let x = f64::from(event.position.x) * s * mw as f64 / this.frame_px.0;
                            let y = f64::from(event.position.y) * s * mh as f64 / this.frame_px.1;
                            this.selected = pick(&this.nav.cam, mw, mh, &this.last_markers, x, y)
                                .and_then(|i| this.marker_src.get(i).copied());
                        }
                        this.input();
                        cx.notify();
                    },
                ),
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
                        let sf = f64::from(window.scale_factor());
                        this.cursor = (f64::from(event.position.x) * sf, f64::from(event.position.y) * sf);
                        if let Some(d) = this.down {
                            let s = f64::from(window.scale_factor());
                            let dx = f64::from((event.position - d).x) * s;
                            let dy = f64::from((event.position - d).y) * s;
                            if dx * dx + dy * dy > 9.0 {
                                this.dragged = true;
                            }
                        }
                        if let Some((last, right)) = this.drag {
                            if event.pressed_button.is_some() {
                                let s = f64::from(window.scale_factor());
                                let dx = f64::from((event.position - last).x) * s;
                                let dy = f64::from((event.position - last).y) * s;
                                if this.street.is_some() {
                                    // Look around the panorama: drag right turns left,
                                    // drag down looks up (matching globe drag direction).
                                    this.sv_heading -= dx * 0.2;
                                    this.sv_pitch =
                                        (this.sv_pitch + dy * 0.2).clamp(-85.0, 85.0);
                                } else if right {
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
                    if this.street.is_some() {
                        if event.keystroke.key == "escape" {
                            // Leave the panorama: back to the globe just above ground.
                            this.pending = this.street.take();
                            this.nav.cam.alt_km = 0.15;
                            this.input();
                            cx.notify();
                        }
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "r" => this.nav.reset(),
                        "d" => this.scene.daylight = !this.scene.daylight,
                        "p" => this.show_planes = !this.show_planes,
                        "s" => this.show_sats = !this.show_sats,
                        _ => return,
                    }
                    this.input();
                    cx.notify();
                }),
            );

        if let Some(image) = self.image.clone() {
            root = root.child(img(image).size_full());
        }
        if self.street.is_none() {
            let s = window.scale_factor() as f64;
            for p in place(&self.labels, &self.nav.cam, w, h, 7.0 * s, 14.0 * s) {
                let l = &self.labels[p.idx];
                match l.kind {
                    LabelKind::Country => {
                        root = root.child(
                            div()
                                .absolute()
                                .left(px((p.x / s - l.name.len() as f64 * 3.5) as f32))
                                .top(px((p.y / s - 7.0) as f32))
                                .text_xs()
                                .text_color(rgb(0xf2e6c8))
                                .child(l.name.to_uppercase()),
                        );
                    }
                    LabelKind::Street => {
                        root = root.child(
                            div()
                                .absolute()
                                .left(px((p.x / s - l.name.len() as f64 * 3.0) as f32))
                                .top(px((p.y / s - 7.0) as f32))
                                .text_xs()
                                .text_color(rgb(0xdddddd))
                                .child(l.name.clone()),
                        );
                    }
                    LabelKind::City => {
                        root = root.child(
                            div()
                                .absolute()
                                .left(px((p.x / s - 2.5) as f32))
                                .top(px((p.y / s - 2.5) as f32))
                                .size(px(5.0))
                                .rounded_full()
                                .bg(rgb(0xffffff)),
                        );
                        root = root.child(
                            div()
                                .absolute()
                                .left(px((p.x / s + 4.0) as f32))
                                .top(px((p.y / s - 7.0) as f32))
                                .text_xs()
                                .text_color(rgb(0xffffff))
                                .child(l.name.clone()),
                        );
                    }
                }
            }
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
                                        let n = view.tiles.len() + view.night_tiles.len();
                                        if n != view.last_tiles_len {
                                            view.last_tiles_len = n;
                                            got = true;
                                        }

                                        while let Ok(gesture) = rx.try_recv() {
                                            match gesture {
                                                Gesture::Magnify(m) => {
                                                    if view.street.is_some() {
                                                        view.sv_zoom(1.0 / (1.0 + f64::from(m)));
                                                    } else {
                                                        let (w, h) = view.frame_px;
                                                        let (x, y) = view.cursor;
                                                        view.nav.zoom_at(1.0 / (1.0 + f64::from(m)), x, y, w as usize, h as usize)
                                                    }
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
                                        // Live traffic: merge aircraft, adopt satellites,
                                        // and keep the ADSB.lol polling centre current.
                                        let now_unix = unix_now();
                                        while let Ok(v) = view.plane_rx.try_recv() {
                                            merge(&mut view.planes, v, now_unix);
                                            got = true;
                                        }
                                        while let Ok(s) = view.sat_rx.try_recv() {
                                            view.sats = Some(s);
                                            got = true;
                                        }
                                        while let Ok(v) = view.vehicle_rx.try_recv() {
                                            view.vehicles = v;
                                            got = true;
                                        }
                                        while let Ok(v) = view.launch_rx.try_recv() {
                                            view.launches = v;
                                            got = true;
                                        }
                                        let cam = &view.nav.cam;
                                        *view.adsb_center.lock().unwrap() =
                                            (cam.lat, cam.lon, cam.alt_km < 1500.0);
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
