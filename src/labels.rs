//! Map label parsing and decluttering.

use serde_json::Value;

/// What a label names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelKind {
    /// A country.
    Country,
    /// A city or populated place.
    City,
    /// A named street.
    Street,
}

/// A positioned label with its visible zoom range.
#[derive(Clone, Debug)]
pub struct Label {
    /// Display name.
    pub name: String,
    /// Latitude in degrees.
    pub lat: f64,
    /// Longitude in degrees.
    pub lon: f64,
    /// First zoom at which the label appears.
    pub min_zoom: f64,
    /// Zoom at which the label disappears.
    pub max_zoom: f64,
    /// Kind of place.
    pub kind: LabelKind,
}

fn features(geojson: &str) -> Vec<Value> {
    let Ok(v) = serde_json::from_str::<Value>(geojson) else {
        return Vec::new();
    };
    v.get("features")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Parse Natural Earth populated places into city labels.
pub fn parse_places(geojson: &str) -> Vec<Label> {
    let mut out = Vec::new();
    for f in features(geojson) {
        let p = f.get("properties");
        let (Some(p), Some(name), Some(lat), Some(lon), Some(min_zoom)) = (
            p,
            p.and_then(|p| p.get("name")).and_then(Value::as_str),
            p.and_then(|p| p.get("latitude")).and_then(Value::as_f64),
            p.and_then(|p| p.get("longitude")).and_then(Value::as_f64),
            p.and_then(|p| p.get("min_zoom")).and_then(Value::as_f64),
        ) else {
            continue;
        };
        out.push(Label {
            name: name.to_string(),
            lat,
            lon,
            min_zoom,
            max_zoom: 99.0,
            kind: LabelKind::City,
        });
    }
    out
}

/// Parse GeoNames cities500.txt (tab-separated) into city labels.
///
/// Columns used: name (1), latitude (4), longitude (5), population (14).
pub fn parse_geonames(tsv: &str) -> Vec<Label> {
    let mut out = Vec::new();
    for line in tsv.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 15 {
            continue;
        }
        let (Some(lat), Some(lon), Some(pop)) = (
            f[4].trim().parse::<f64>().ok(),
            f[5].trim().parse::<f64>().ok(),
            f[14].trim().parse::<f64>().ok(),
        ) else {
            continue;
        };
        let name = f[1].trim();
        if name.is_empty() {
            continue;
        }
        out.push(Label {
            name: name.to_string(),
            lat,
            lon,
            min_zoom: (15.0 - 1.5 * pop.max(1.0).log10()).clamp(6.0, 12.0),
            max_zoom: 99.0,
            kind: LabelKind::City,
        });
    }
    out
}

/// Parse an OSM map.json into one street label per named highway way.
pub fn parse_streets(osm_json: &str) -> Vec<Label> {
    use std::collections::{HashMap, HashSet};

    let Ok(v) = serde_json::from_str::<Value>(osm_json) else {
        return Vec::new();
    };
    let Some(elements) = v.get("elements").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut nodes: HashMap<i64, (f64, f64)> = HashMap::new();
    for e in elements {
        if e.get("type").and_then(Value::as_str) != Some("node") {
            continue;
        }
        let (Some(id), Some(lat), Some(lon)) = (
            e.get("id").and_then(Value::as_i64),
            e.get("lat").and_then(Value::as_f64),
            e.get("lon").and_then(Value::as_f64),
        ) else {
            continue;
        };
        nodes.insert(id, (lat, lon));
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in elements {
        if e.get("type").and_then(Value::as_str) != Some("way") {
            continue;
        }
        let Some(tags) = e.get("tags") else {
            continue;
        };
        let (Some(name), Some(_)) = (
            tags.get("name").and_then(Value::as_str),
            tags.get("highway").and_then(Value::as_str),
        ) else {
            continue;
        };
        if seen.contains(name) {
            continue;
        }
        let Some(ids) = e.get("nodes").and_then(Value::as_array) else {
            continue;
        };
        let Some(id) = ids.get(ids.len() / 2).and_then(Value::as_i64) else {
            continue;
        };
        let Some(&(lat, lon)) = nodes.get(&id) else {
            continue;
        };
        seen.insert(name.to_string());
        out.push(Label {
            name: name.to_string(),
            lat,
            lon,
            min_zoom: 16.0,
            max_zoom: 99.0,
            kind: LabelKind::Street,
        });
    }
    out
}

/// Parse Natural Earth country polygons into country labels.
pub fn parse_countries(geojson: &str) -> Vec<Label> {
    let mut out = Vec::new();
    for f in features(geojson) {
        let p = f.get("properties");
        let (Some(name), Some(lat), Some(lon), Some(min_zoom), Some(max_zoom)) = (
            p.and_then(|p| p.get("NAME")).and_then(Value::as_str),
            p.and_then(|p| p.get("LABEL_Y")).and_then(Value::as_f64),
            p.and_then(|p| p.get("LABEL_X")).and_then(Value::as_f64),
            p.and_then(|p| p.get("MIN_LABEL")).and_then(Value::as_f64),
            p.and_then(|p| p.get("MAX_LABEL")).and_then(Value::as_f64),
        ) else {
            continue;
        };
        out.push(Label {
            name: name.to_string(),
            lat,
            lon,
            min_zoom,
            max_zoom,
            kind: LabelKind::Country,
        });
    }
    out
}

/// Indices of labels visible at `zoom`, stably sorted by `min_zoom`.
pub fn pick(labels: &[Label], zoom: f64) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..labels.len())
        .filter(|&i| labels[i].min_zoom <= zoom && zoom < labels[i].max_zoom)
        .collect();
    idx.sort_by(|&a, &b| labels[a].min_zoom.partial_cmp(&labels[b].min_zoom).unwrap());
    idx
}

/// Greedily keep non-overlapping boxes, returning kept indices in order.
pub fn declutter(boxes: &[(f64, f64, f64, f64)]) -> Vec<usize> {
    let mut kept = Vec::new();
    for (i, &(x, y, w, h)) in boxes.iter().enumerate() {
        let overlaps = kept.iter().any(|&k| {
            let (kx, ky, kw, kh) = boxes[k];
            x < kx + kw && kx < x + w && y < ky + kh && ky < y + h
        });
        if !overlaps {
            kept.push(i);
        }
    }
    kept
}

/// A label that survived placement, with the screen point it anchors.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    /// Index into the input label slice.
    pub idx: usize,
    /// Screen x of the projected anchor point.
    pub x: f64,
    /// Screen y of the projected anchor point.
    pub y: f64,
}

/// Project visible labels for `cam` and declutter them, keeping the best 80.
pub fn place(labels: &[Label], cam: &crate::earth::EarthCam, w: usize, h: usize, char_w: f64, line_h: f64) -> Vec<Placed> {
    let m_per_px = cam.alt_km * 1000.0 * 2.0 * (cam.fov_y_deg.to_radians() / 2.0).tan() / h as f64;
    let zoom = (156543.03392 * cam.lat.to_radians().cos() / m_per_px).log2();
    // Cheap great-circle cull before any projection: labels beyond the visible
    // horizon cap are invisible, and with ~245k GeoNames entries most are.
    let r = crate::geo::EARTH_RADIUS_KM;
    let cap_cos = (r / (r + cam.alt_km.max(0.0))).min(1.0);
    let (clat, clon) = (cam.lat.to_radians(), cam.lon.to_radians());
    let (sclat, cclat) = clat.sin_cos();
    let (sclon, cclon) = clon.sin_cos();
    let cam_dir = (cclat * sclon, sclat, cclat * cclon);
    // Angular radius of the visible cap. A label whose latitude differs from
    // the camera's by more than this cannot be inside the cap, so it is
    // rejected with one float compare before any trig.
    let cap_deg = cap_cos.acos().to_degrees();
    // Only labels that survive zoom and both culls get sorted; up close the
    // GeoNames set would otherwise sort all ~245k entries every frame.
    let mut cand: Vec<usize> = (0..labels.len())
        .filter(|&i| {
            let l = &labels[i];
            if !(l.min_zoom <= zoom && zoom < l.max_zoom) {
                return false;
            }
            if (l.lat - cam.lat).abs() > cap_deg {
                return false;
            }
            let (slat, clat_l) = l.lat.to_radians().sin_cos();
            let (slon, clon_l) = l.lon.to_radians().sin_cos();
            let dot = cam_dir.0 * clat_l * slon + cam_dir.1 * slat + cam_dir.2 * clat_l * clon_l;
            dot >= cap_cos
        })
        .collect();
    cand.sort_unstable_by(|&a, &b| labels[a].min_zoom.total_cmp(&labels[b].min_zoom));
    let mut points = Vec::new();
    let mut boxes = Vec::new();
    // The same city can be listed by two sources (Natural Earth places and
    // GeoNames) a few km apart. Skip a candidate whose name was already
    // accepted within ~25 km of it, so the city is drawn only once.
    let mut accepted: std::collections::HashMap<&str, Vec<(f64, f64)>> =
        std::collections::HashMap::new();
    for idx in cand {
        if points.len() >= 400 {
            break;
        }
        let l = &labels[idx];
        let Some((x, y)) = cam.project(crate::geo::lla_to_xyz(l.lat, l.lon, 0.0), w, h) else {
            continue;
        };
        if !(0.0..w as f64).contains(&x) || !(0.0..h as f64).contains(&y) {
            continue;
        }
        let duplicate = accepted.get(l.name.as_str()).is_some_and(|ps| {
            // ~25 km on the ground: same-named places farther apart are distinct towns
            ps.iter().any(|&(la, lo)| (la - l.lat).abs() < 0.23 && (lo - l.lon).abs() * l.lat.to_radians().cos() < 0.23)
        });
        if duplicate {
            continue;
        }
        accepted.entry(l.name.as_str()).or_default().push((l.lat, l.lon));
        let width = l.name.chars().count() as f64 * char_w;
        let (bx, by) = match l.kind {
            LabelKind::Country => (x - width / 2.0, y - line_h / 2.0),
            LabelKind::City | LabelKind::Street => (x + 4.0, y - line_h / 2.0),
        };
        points.push((idx, x, y));
        boxes.push((bx, by, width, line_h));
    }
    declutter(&boxes)
        .into_iter()
        .take(80)
        .map(|i| {
            let (idx, x, y) = points[i];
            Placed { idx, x, y }
        })
        .collect()
}
