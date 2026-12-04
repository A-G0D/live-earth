//! Parse OSM API 0.6 `map.json` responses into building footprints.

use crate::earth::{ray_sphere, EarthCam};
use crate::geo::{lla_to_xyz, DVec3, EARTH_RADIUS_KM};
use serde_json::Value;
use std::collections::HashMap;

/// A building footprint extracted from an OSM way.
#[derive(Debug, Clone)]
pub struct Building {
    pub id: u64,
    /// `(lat, lon)` per way node, in order.
    pub footprint: Vec<(f64, f64)>,
    pub height_m: f64,
    pub min_height_m: f64,
}

/// Takes the leading number of a tag value, e.g. `"12 m"` -> `12.0`.
fn leading_number(s: &str) -> Option<f64> {
    let s = s.trim();
    let end = s
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (c == '-' && i == 0)))
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    s[..end].parse::<f64>().ok()
}

/// Parses an OSM API 0.6 map response, keeping ways tagged as buildings.
pub fn parse_osm(json: &str) -> Result<Vec<Building>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let elements = root
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing elements array".to_string())?;

    let mut nodes: HashMap<u64, (f64, f64)> = HashMap::new();
    for el in elements {
        if el.get("type").and_then(Value::as_str) != Some("node") {
            continue;
        }
        let id = match el.get("id").and_then(Value::as_u64) {
            Some(id) => id,
            None => continue,
        };
        if let (Some(lat), Some(lon)) = (
            el.get("lat").and_then(Value::as_f64),
            el.get("lon").and_then(Value::as_f64),
        ) {
            nodes.insert(id, (lat, lon));
        }
    }

    let mut out = Vec::new();
    for el in elements {
        if el.get("type").and_then(Value::as_str) != Some("way") {
            continue;
        }
        let tags = match el.get("tags") {
            Some(t) => t,
            None => continue,
        };
        if !tags.get("building").is_some() {
            continue;
        }
        let id = match el.get("id").and_then(Value::as_u64) {
            Some(id) => id,
            None => continue,
        };
        let node_ids = match el.get("nodes").and_then(Value::as_array) {
            Some(n) => n,
            None => continue,
        };

        let mut footprint = Vec::with_capacity(node_ids.len());
        let mut missing = false;
        for n in node_ids {
            match n.as_u64().and_then(|nid| nodes.get(&nid).copied()) {
                Some(coord) => footprint.push(coord),
                None => {
                    missing = true;
                    break;
                }
            }
        }
        if missing {
            continue;
        }

        let height_m = tags
            .get("height")
            .and_then(Value::as_str)
            .and_then(leading_number)
            .or_else(|| {
                tags.get("building:levels")
                    .and_then(Value::as_str)
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .map(|levels| levels * 3.0)
            })
            .unwrap_or(8.0);

        let min_height_m = tags
            .get("min_height")
            .and_then(Value::as_str)
            .and_then(leading_number)
            .unwrap_or(0.0);

        out.push(Building {
            id,
            footprint,
            height_m,
            min_height_m,
        });
    }

    Ok(out)
}

/// Builds the OSM API `map.json` URL for a bounding box given in lat/lon.
pub fn map_url(lat0: f64, lon0: f64, lat1: f64, lon1: f64) -> String {
    format!(
        "https://api.openstreetmap.org/api/0.6/map.json?bbox={lon0},{lat0},{lon1},{lat1}"
    )
}

/// The 0.005-degree cell containing a point (cell size is about 555 m by 440 m
/// at mid latitudes).
pub fn cell_of(lat: f64, lon: f64) -> (i64, i64) {
    ((lat / 0.005).floor() as i64, (lon / 0.005).floor() as i64)
}

/// Bounding box `(lat0, lon0, lat1, lon1)` of a cell.
pub fn cell_bbox(i: i64, j: i64) -> (f64, f64, f64, f64) {
    (
        i as f64 * 0.005,
        j as f64 * 0.005,
        (i + 1) as f64 * 0.005,
        (j + 1) as f64 * 0.005,
    )
}

/// Merges a freshly fetched batch into the buildings already on screen.
///
/// Each fetch only covers the cells around the camera, so assigning its result
/// wholesale makes blocks blink out and back in as the camera moves between
/// fetches. Instead, keep every block we already have, let a newly fetched copy
/// replace an existing building with the same id (one copy per id), and add the
/// rest. `cap` bounds memory: past it, keep the buildings whose first footprint
/// node is nearest `(lat, lon)` by equirectangular distance, i.e. drop the
/// blocks farthest out of view.
pub fn merge_buildings(
    have: &mut Vec<Building>,
    new: Vec<Building>,
    lat: f64,
    lon: f64,
    cap: usize,
) {
    let mut pos: HashMap<u64, usize> = have.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
    for b in new {
        match pos.get(&b.id) {
            Some(&i) => have[i] = b,
            None => {
                pos.insert(b.id, have.len());
                have.push(b);
            }
        }
    }
    if have.len() > cap {
        let cos_lat = lat.to_radians().cos();
        let dist2 = |b: &Building| match b.footprint.first() {
            Some(&(blat, blon)) => {
                let dlat = blat - lat;
                let dlon = (blon - lon) * cos_lat;
                dlat * dlat + dlon * dlon
            }
            None => f64::INFINITY,
        };
        let mut order: Vec<usize> = (0..have.len()).collect();
        order.sort_by(|&a, &b| {
            dist2(&have[a])
                .partial_cmp(&dist2(&have[b]))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        order.truncate(cap);
        let mut keep = vec![false; have.len()];
        for i in order {
            keep[i] = true;
        }
        let mut it = keep.into_iter();
        have.retain(|_| it.next().unwrap_or(false));
    }
}

/// Fetches the 3x3 cell neighborhood around each requested point on a background
/// thread and replies with the deduplicated buildings it finds. Cells are cached
/// on disk under `cache_dir` and in memory for the lifetime of the thread.
pub fn spawn_building_fetcher(
    req: std::sync::mpsc::Receiver<(f64, f64)>,
    tx: std::sync::mpsc::Sender<(Vec<Building>, Vec<crate::labels::Label>)>,
    cache_dir: std::path::PathBuf,
) {
    std::thread::spawn(move || {
        let mut cells: HashMap<(i64, i64), (Vec<Building>, Vec<crate::labels::Label>)> =
            HashMap::new();
        loop {
            // Block for the next request, then take only the newest queued point.
            let mut point = match req.recv() {
                Ok(p) => p,
                Err(_) => return,
            };
            loop {
                match req.try_recv() {
                    Ok(p) => point = p,
                    Err(std::sync::mpsc::TryRecvError::Empty)
                    | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }

            let (ci, cj) = cell_of(point.0, point.1);
            let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
            let mut all = Vec::new();
            let mut street_names: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            let mut streets = Vec::new();

            for di in -1..=1i64 {
                for dj in -1..=1i64 {
                    let key = (ci + di, cj + dj);
                    if !cells.contains_key(&key) {
                        let path = cache_dir.join(format!("{}_{}.json", key.0, key.1));
                        let body = match std::fs::read_to_string(&path) {
                            Ok(b) => Some(b),
                            Err(_) => {
                                let (lat0, lon0, lat1, lon1) = cell_bbox(key.0, key.1);
                                let output = std::process::Command::new("curl")
                                    .arg("-sSf")
                                    .arg("--max-time")
                                    .arg("60")
                                    .arg("-A")
                                    .arg("gpui-hello-earth/0.1")
                                    .arg(map_url(lat0, lon0, lat1, lon1))
                                    .output();
                                // OSM API usage policy: at most one request per second.
                                std::thread::sleep(std::time::Duration::from_secs(1));
                                match output {
                                    Ok(out) if out.status.success() => {
                                        let b = String::from_utf8_lossy(&out.stdout).into_owned();
                                        if parse_osm(&b).is_ok() {
                                            let _ = std::fs::create_dir_all(&cache_dir);
                                            let _ = std::fs::write(&path, &b);
                                            Some(b)
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                }
                            }
                        };
                        // Cache failures as empty so a cell is only tried once.
                        let parsed = match body {
                            Some(b) => (
                                parse_osm(&b).unwrap_or_default(),
                                crate::labels::parse_streets(&b),
                            ),
                            None => (Vec::new(), Vec::new()),
                        };
                        cells.insert(key, parsed);
                    }
                    if let Some((buildings, labels)) = cells.get(&key) {
                        for b in buildings {
                            if seen.insert(b.id) {
                                all.push(b.clone());
                            }
                        }
                        for l in labels {
                            if street_names.insert(l.name.clone()) {
                                streets.push(l.clone());
                            }
                        }
                    }
                }
            }

            if tx.send((all, streets)).is_err() {
                return;
            }
        }
    });
}

/// Camera basis matching `earth::View`, used to project building geometry.
pub(crate) struct CamView {
    eye: DVec3,
    fwd: DVec3,
    right: DVec3,
    sup: DVec3,
    focal: f64,
    cx: f64,
    cy: f64,
}

impl CamView {
    pub(crate) fn new(cam: &EarthCam, w: usize, h: usize) -> Option<CamView> {
        if w == 0 || h == 0 || !(cam.fov_y_deg > 0.0 && cam.fov_y_deg < 180.0) {
            return None;
        }
        let (lat, lon) = (cam.lat.to_radians(), cam.lon.to_radians());
        let (sl, cl) = lat.sin_cos();
        let (so, co) = lon.sin_cos();
        let up = DVec3::new(cl * so, sl, cl * co);
        let north = DVec3::new(-sl * so, cl, -sl * co);
        let east = DVec3::new(co, 0.0, -so);
        let hd = cam.heading_deg.to_radians();
        let sup = north * hd.cos() + east * hd.sin();
        let tilt = cam.tilt_deg.to_radians();
        let fwd = (-up) * tilt.cos() + sup * tilt.sin();
        // screen-up tilts with the view so it stays perpendicular to fwd
        let sup = sup * tilt.cos() + up * tilt.sin();
        let right = fwd.cross(sup).normalize();
        Some(CamView {
            eye: cam.eye(),
            fwd,
            right,
            sup,
            focal: h as f64 * 0.5 / (cam.fov_y_deg.to_radians() * 0.5).tan(),
            cx: w as f64 * 0.5,
            cy: h as f64 * 0.5,
        })
    }

    /// Screen position and camera-forward depth of a world point.
    pub(crate) fn project(&self, p: DVec3) -> Option<(f64, f64, f64)> {
        let v = p - self.eye;
        let z = v.dot(self.fwd);
        if z < 1e-6 {
            return None;
        }
        let x = self.cx + self.focal * v.dot(self.right) / z;
        let y = self.cy - self.focal * v.dot(self.sup) / z;
        if x.is_finite() && y.is_finite() {
            Some((x, y, z))
        } else {
            None
        }
    }
}

fn cross2(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn srgb_u8(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// Lambert-shaded linear albedo -> BGRA bytes.
fn shade(albedo: [f64; 3], light: f64) -> [u8; 4] {
    [
        srgb_u8(albedo[2] * light),
        srgb_u8(albedo[1] * light),
        srgb_u8(albedo[0] * light),
        255,
    ]
}

/// Rasterizes one depth-tested triangle; `verts` are screen `(x, y, z)`.
pub(crate) fn raster_triangle(
    depth: &mut [f32],
    buf: &mut [u8],
    w: usize,
    h: usize,
    verts: [(f64, f64, f64); 3],
    color: [u8; 4],
) {
    let (a, b, c) = (
        (verts[0].0, verts[0].1),
        (verts[1].0, verts[1].1),
        (verts[2].0, verts[2].1),
    );
    let area = cross2(a, b, c);
    if !area.is_finite() || area.abs() < 1e-12 {
        return;
    }
    let (min_x, max_x) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
    let (min_y, max_y) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
    if !(min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite()) {
        return;
    }
    let x0 = min_x.floor().max(0.0) as usize;
    let y0 = min_y.floor().max(0.0) as usize;
    let x1 = max_x.ceil().min(w as f64 - 1.0).max(0.0) as usize;
    let y1 = max_y.ceil().min(h as f64 - 1.0).max(0.0) as usize;
    if x0 > x1 || y0 > y1 || x0 >= w || y0 >= h {
        return;
    }
    for y in y0..=y1 {
        let py = y as f64 + 0.5;
        for x in x0..=x1 {
            let px = x as f64 + 0.5;
            let l0 = cross2((b.0, b.1), (c.0, c.1), (px, py)) / area;
            let l1 = cross2((c.0, c.1), (a.0, a.1), (px, py)) / area;
            let l2 = 1.0 - l0 - l1;
            if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                continue;
            }
            let z = l0 * verts[0].2 + l1 * verts[1].2 + l2 * verts[2].2;
            let i = y * w + x;
            if z < depth[i] as f64 {
                depth[i] = z as f32;
                buf[i * 4..i * 4 + 4].copy_from_slice(&color);
            }
        }
    }
}

/// Ear-clips a simple polygon given in a consistent 2D frame. Returns index
/// triples; falls back to a fan if no ear can be found.
fn ear_clip(pts: &[(f64, f64)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    let mut out = Vec::new();
    if n < 3 {
        return out;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let area: f64 = (0..n)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    if area < 0.0 {
        idx.reverse();
    }
    let mut guard = n * n + 16;
    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let ia = idx[(i + m - 1) % m];
            let ib = idx[i];
            let ic = idx[(i + 1) % m];
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross2(a, b, c) <= 0.0 {
                continue;
            }
            let mut empty = true;
            for &j in idx.iter() {
                if j == ia || j == ib || j == ic {
                    continue;
                }
                let p = pts[j];
                let d1 = cross2(a, b, p);
                let d2 = cross2(b, c, p);
                let d3 = cross2(c, a, p);
                if (d1 > 0.0 && d2 > 0.0 && d3 > 0.0) || (d1 < 0.0 && d2 < 0.0 && d3 < 0.0) {
                    empty = false;
                    break;
                }
            }
            if empty {
                out.push([ia, ib, ic]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            for k in 1..idx.len() - 1 {
                out.push([idx[0], idx[k], idx[k + 1]]);
            }
            idx.clear();
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Draws extruded buildings over an existing BGRA frame, depth-tested.
pub fn draw_buildings(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cam: &EarthCam,
    b: &[Building],
    sun: DVec3,
) {
    if w == 0 || h == 0 || buf.len() < w * h * 4 {
        return;
    }
    let Some(view) = CamView::new(cam, w, h) else {
        return;
    };
    let sun = if sun.length() > 0.0 {
        sun.normalize()
    } else {
        DVec3::new(0.0, 0.0, 1.0)
    };

    const WALL: [f64; 3] = [0.72, 0.70, 0.66];
    const ROOF: [f64; 3] = [0.72 * 0.85, 0.70 * 0.85, 0.66 * 0.85];

    let mut depth = vec![f32::INFINITY; w * h];

    for bld in b {
        // Drop repeated vertices, including the closing one.
        let mut fp: Vec<(f64, f64)> = Vec::with_capacity(bld.footprint.len());
        for &p in &bld.footprint {
            if fp.last() != Some(&p) {
                fp.push(p);
            }
        }
        if fp.len() >= 2 && fp.first() == fp.last() {
            fp.pop();
        }
        if fp.len() < 3 {
            continue;
        }

        // Cull buildings hidden behind the globe.
        let (flat, flon) = fp[0];
        let ground = lla_to_xyz(flat, flon, 0.0);
        let to_p = ground - view.eye;
        let dist = to_p.length();
        if dist > 0.0 {
            if let Some(t) = ray_sphere(view.eye, to_p * (1.0 / dist), EARTH_RADIUS_KM - 0.001) {
                if t < dist - 1e-6 {
                    continue;
                }
            }
        }

        let n = fp.len();
        // dusk fade like the ground's day term; a little ambient keeps night shapes readable
        let ns = lla_to_xyz(fp[0].0, fp[0].1, 0.0).normalize().dot(sun);
        let t = ((ns + 0.05) / 0.15).clamp(0.0, 1.0);
        let day = 0.06 + 0.94 * t * t * (3.0 - 2.0 * t);
        let base_km = bld.min_height_m / 1000.0;
        let top_km = bld.height_m / 1000.0;
        let bottom: Vec<DVec3> = fp
            .iter()
            .map(|&(lat, lon)| lla_to_xyz(lat, lon, base_km))
            .collect();
        let top: Vec<DVec3> = fp
            .iter()
            .map(|&(lat, lon)| lla_to_xyz(lat, lon, top_km))
            .collect();

        // Walls: one quad per footprint edge.
        for i in 0..n {
            let j = (i + 1) % n;
            let (a0, b0, a1, b1) = (bottom[i], bottom[j], top[i], top[j]);
            let edge = b0 - a0;
            let mid_up = ((a0 + b0) * 0.5).normalize();
            let normal = mid_up.cross(edge);
            let len = normal.length();
            if len == 0.0 || !len.is_finite() {
                continue;
            }
            let normal = normal * (1.0 / len);
            let light = (0.35 + 0.65 * normal.dot(sun).abs()) * day;
            let color = shade(WALL, light);
            for tri in [[a0, b0, b1], [a0, b1, a1]] {
                let (Some(v0), Some(v1), Some(v2)) = (
                    view.project(tri[0]),
                    view.project(tri[1]),
                    view.project(tri[2]),
                ) else {
                    continue;
                };
                raster_triangle(&mut depth, buf, w, h, [v0, v1, v2], color);
            }
        }

        // Roof: triangulate the footprint in a local planar frame.
        let (mut slat, mut slon) = (0.0, 0.0);
        for &(lat, lon) in &fp {
            slat += lat;
            slon += lon;
        }
        let (clat, clon) = (slat / n as f64, slon / n as f64);
        let coslat = clat.to_radians().cos().abs().max(1e-6);
        let local: Vec<(f64, f64)> = fp
            .iter()
            .map(|&(lat, lon)| ((lon - clon) * coslat, lat - clat))
            .collect();
        let roof_pts: Vec<DVec3> = top.clone();
        let roof_up = lla_to_xyz(clat, clon, 0.0).normalize();
        let roof_light = (0.35 + 0.65 * roof_up.dot(sun).max(0.0)) * day;
        let roof_color = shade(ROOF, roof_light);
        for tri in ear_clip(&local) {
            let (Some(v0), Some(v1), Some(v2)) = (
                view.project(roof_pts[tri[0]]),
                view.project(roof_pts[tri[1]]),
                view.project(roof_pts[tri[2]]),
            ) else {
                continue;
            };
            raster_triangle(&mut depth, buf, w, h, [v0, v1, v2], roof_color);
        }
    }
}
