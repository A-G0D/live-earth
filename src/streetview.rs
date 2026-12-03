//! Panoramax (Panorama/street-view) support: STAC search parsing, 360° pano
//! selection and an equirectangular-to-perspective renderer.

use serde_json::Value;

/// A single panorama from a Panoramax STAC search response.
#[derive(Clone, Debug)]
pub struct Pano {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    /// `properties."view:azimuth"` in degrees (0 if absent).
    pub azimuth_deg: f64,
    /// `properties."pers:interior_orientation".field_of_view` (0 if absent).
    pub fov_deg: f64,
    pub hd_url: String,
    pub sd_url: String,
    pub license: String,
    pub datetime: String,
}

fn f64_field(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Parse a Panoramax STAC item-search JSON document.
///
/// Errors when `features` is not an array; features without usable point
/// coordinates are skipped.
pub fn parse_search(s: &str) -> Result<Vec<Pano>, String> {
    let root: Value =
        serde_json::from_str(s).map_err(|e| format!("invalid JSON: {e}"))?;
    let features = root
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| "\"features\" is not an array".to_string())?;

    let mut out = Vec::with_capacity(features.len());
    for feature in features {
        let Some(coords) = feature
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let (Some(lon), Some(lat)) = (
            coords.first().and_then(Value::as_f64),
            coords.get(1).and_then(Value::as_f64),
        ) else {
            continue;
        };

        let props = feature.get("properties");
        let azimuth_deg = props
            .and_then(|p| f64_field(p, "view:azimuth"))
            .unwrap_or(0.0);
        let fov_deg = props
            .and_then(|p| p.get("pers:interior_orientation"))
            .and_then(|io| f64_field(io, "field_of_view"))
            .unwrap_or(0.0);

        let asset_href = |name: &str| {
            feature
                .get("assets")
                .and_then(|a| a.get(name))
                .and_then(|a| a.get("href"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };

        out.push(Pano {
            id: str_field(feature, "id"),
            lat,
            lon,
            azimuth_deg,
            fov_deg,
            hd_url: asset_href("hd"),
            sd_url: asset_href("sd"),
            license: props.map(|p| str_field(p, "license")).unwrap_or_default(),
            datetime: props.map(|p| str_field(p, "datetime")).unwrap_or_default(),
        });
    }
    Ok(out)
}

/// Great-circle distance in metres between two lat/lon points.
fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp * 0.5).sin().powi(2) + p1.cos() * p2.cos() * (dl * 0.5).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

/// Nearest full (360°) panorama to a point, or `None` if there is none.
pub fn nearest_360(p: &[Pano], lat: f64, lon: f64) -> Option<&Pano> {
    p.iter()
        .filter(|pano| pano.fov_deg >= 359.0)
        .min_by(|a, b| {
            let da = haversine_m(lat, lon, a.lat, a.lon);
            let db = haversine_m(lat, lon, b.lat, b.lon);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// The panorama worth automatically entering: the nearest 360° pano, but only
/// when `alt_km` is at street level (≤ 0.1 km) and it is within 50 m.
pub fn pano_to_enter(p: &[Pano], alt_km: f64, lat: f64, lon: f64) -> Option<&Pano> {
    if !(alt_km <= 0.1) {
        return None;
    }
    let pano = nearest_360(p, lat, lon)?;
    if haversine_m(lat, lon, pano.lat, pano.lon) <= 50.0 {
        Some(pano)
    } else {
        None
    }
}

/// Panoramax STAC search URL with a bbox of `radius_m` around the point.
pub fn search_url(lat: f64, lon: f64, radius_m: f64) -> String {
    let dlat = radius_m / 111_320.0;
    let dlon = dlat / lat.to_radians().cos();
    format!(
        "https://api.panoramax.xyz/api/search?bbox={},{},{},{}&limit=50",
        lon - dlon,
        lat - dlat,
        lon + dlon,
        lat + dlat
    )
}

/// An sRGB8 equirectangular panorama image.
pub struct PanoImage {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl PanoImage {
    /// Decode an encoded image (JPEG/PNG/...) into an equirectangular RGB buffer.
    pub fn decode(bytes: &[u8]) -> Result<PanoImage, String> {
        let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        let img = img.to_rgb8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        Ok(PanoImage {
            w,
            h,
            rgb: img.into_raw(),
        })
    }
}

/// Bilinearly sample the panorama at normalised coordinates `u` (wraps
/// horizontally) and `v` (clamped vertically). Returns sRGB bytes.
#[inline]
fn sample_bilinear(img: &PanoImage, u: f64, v: f64) -> [u8; 3] {
    let w = img.w;
    let h = img.h;
    let sx = u * w as f64 - 0.5;
    let sy = v * h as f64 - 0.5;

    let x0f = sx.floor();
    let y0f = sy.floor();
    let fx = sx - x0f;
    let fy = sy - y0f;

    let x0 = (x0f as isize).rem_euclid(w as isize) as usize;
    let x1 = ((x0f as isize) + 1).rem_euclid(w as isize) as usize;
    let y0 = (y0f as isize).clamp(0, h as isize - 1) as usize;
    let y1 = ((y0f as isize) + 1).clamp(0, h as isize - 1) as usize;

    let at = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * w + x) * 3;
        [img.rgb[i], img.rgb[i + 1], img.rgb[i + 2]]
    };
    let p00 = at(x0, y0);
    let p10 = at(x1, y0);
    let p01 = at(x0, y1);
    let p11 = at(x1, y1);

    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = p00[c] as f64 * (1.0 - fx) + p10[c] as f64 * fx;
        let bot = p01[c] as f64 * (1.0 - fx) + p11[c] as f64 * fx;
        let val = top * (1.0 - fy) + bot * fy;
        out[c] = val.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Render a perspective view of an equirectangular panorama into a BGRA buffer
/// (`w * h * 4` bytes, alpha 255).
///
/// The camera looks toward compass `heading_deg` (0 = north, 90 = east), pitched
/// up by `pitch_deg`; `fov_y_deg` is the vertical field of view. +y is down.
#[allow(clippy::too_many_arguments)]
pub fn render_pano(
    img: &PanoImage,
    pano_azimuth_deg: f64,
    heading_deg: f64,
    pitch_deg: f64,
    fov_y_deg: f64,
    w: usize,
    h: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    if w == 0 || h == 0 || img.w == 0 || img.h == 0 {
        return out;
    }

    // Camera basis in (east, north, up) world coordinates.
    let heading = heading_deg.to_radians();
    let pitch = pitch_deg.to_radians();
    let (sh, ch) = heading.sin_cos();
    let (sp, cp) = pitch.sin_cos();

    // Forward, right and up unit vectors.
    let fwd = [sh * cp, ch * cp, sp];
    let right = [ch, -sh, 0.0];
    let up = [-sh * sp, -ch * sp, cp];

    let tan_y = (fov_y_deg.to_radians() * 0.5).tan();
    let tan_x = tan_y * w as f64 / h as f64;

    let render_rows = |chunk: &mut [u8], y0: usize| {
        for (row, dst) in chunk.chunks_mut(w * 4).enumerate() {
            let y = y0 + row;
            // +1 pixel down corresponds to -up; ndc in [-1, 1].
            let ndc_y = 2.0 * (y as f64 + 0.5) / h as f64 - 1.0;
            let dy = -ndc_y * tan_y;
            for x in 0..w {
                let ndc_x = 2.0 * (x as f64 + 0.5) / w as f64 - 1.0;
                let dx = ndc_x * tan_x;

                let rx = fwd[0] + dx * right[0] + dy * up[0]; // east
                let ry = fwd[1] + dx * right[1] + dy * up[1]; // north
                let rz = fwd[2] + dx * right[2] + dy * up[2]; // up

                let len = (rx * rx + ry * ry + rz * rz).sqrt();
                let azimuth = rx.atan2(ry).to_degrees();
                let elevation = (rz / len).clamp(-1.0, 1.0).asin().to_degrees();

                let mut u = 0.5 + (azimuth - pano_azimuth_deg) / 360.0;
                u -= u.floor();
                let v = (0.5 - elevation / 180.0).clamp(0.0, 1.0);

                let [r, g, b] = sample_bilinear(img, u, v);
                let i = x * 4;
                dst[i] = b;
                dst[i + 1] = g;
                dst[i + 2] = r;
                dst[i + 3] = 255;
            }
        }
    };

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(h.max(1));
    let rows_per_chunk = h.div_ceil(threads);
    let chunk_len = rows_per_chunk * w * 4;

    std::thread::scope(|scope| {
        for (i, chunk) in out.chunks_mut(chunk_len).enumerate() {
            let y0 = i * rows_per_chunk;
            let render_rows = &render_rows;
            scope.spawn(move || render_rows(chunk, y0));
        }
    });

    out
}

/// Run `curl -sSf --max-time 30 <url>` and return its stdout on success.
fn curl_stdout(url: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("curl")
        .arg("-sSf")
        .arg("--max-time")
        .arg("30")
        .arg(url)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// Worker thread that turns the newest requested `(lat, lon)` into a list of
/// nearby panoramas plus, when one exists, the nearest 360° pano and its image.
///
/// Requests arriving while a fetch is in flight are coalesced: only the most
/// recent point is looked up. Errors are reported as an empty/partial result
/// with `None` rather than by panicking, so the caller can simply retry later.
pub fn spawn_pano_fetcher(
    req: std::sync::mpsc::Receiver<(f64, f64)>,
    tx: std::sync::mpsc::Sender<(Vec<Pano>, Option<(Pano, PanoImage)>)>,
) {
    std::thread::spawn(move || {
        while let Ok(mut point) = req.recv() {
            while let Ok(newest) = req.try_recv() {
                point = newest;
            }
            let (lat, lon) = point;

            let panos = curl_stdout(&search_url(lat, lon, 60.0))
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .and_then(|body| parse_search(&body).ok())
                .unwrap_or_default();

            let panorama = nearest_360(&panos, lat, lon).and_then(|pano| {
                let bytes = curl_stdout(&pano.sd_url)?;
                let image = PanoImage::decode(&bytes).ok()?;
                Some((pano.clone(), image))
            });

            if tx.send((panos, panorama)).is_err() {
                // Receiver gone: nobody left to serve.
                break;
            }
        }
    });
}
