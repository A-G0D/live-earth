//! Live traffic: OpenSky / ADSB.lol aircraft, dead reckoning, merging, and
//! CelesTrak satellite positions.

use crate::{geo, sgp4};
use geo::DVec3;
use serde_json::Value;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Plane {
    pub icao: String,
    pub callsign: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub heading_deg: f64,
    pub speed_mps: f64,
    pub on_ground: bool,
    pub t_pos: f64,
}

fn num(row: &Value, i: usize) -> Option<f64> {
    row.get(i)?.as_f64()
}

/// Parse an OpenSky `/states/all` response.
pub fn parse_opensky(s: &str) -> Result<Vec<Plane>, String> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let time = v.get("time").and_then(Value::as_f64).unwrap_or(0.0);
    let states = v
        .get("states")
        .and_then(Value::as_array)
        .ok_or("missing states")?;
    let mut out = Vec::new();
    for r in states {
        let (Some(lat), Some(lon)) = (num(r, 6), num(r, 5)) else {
            continue;
        };
        let on_ground = r.get(8).and_then(Value::as_bool).unwrap_or(false);
        let alt_m = if on_ground {
            0.0
        } else {
            num(r, 13).or_else(|| num(r, 7)).unwrap_or(0.0)
        };
        out.push(Plane {
            icao: r.get(0).and_then(Value::as_str).unwrap_or("").into(),
            callsign: r
                .get(1)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .into(),
            lat,
            lon,
            alt_m,
            heading_deg: num(r, 10).unwrap_or(0.0),
            speed_mps: num(r, 9).unwrap_or(0.0),
            on_ground,
            t_pos: num(r, 3).or_else(|| num(r, 4)).unwrap_or(time),
        });
    }
    Ok(out)
}

/// Parse an ADSB.lol `/v2/point/...` response.
pub fn parse_adsblol(s: &str) -> Result<Vec<Plane>, String> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let now = v.get("now").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
    let ac = v.get("ac").and_then(Value::as_array).ok_or("missing ac")?;
    let mut out = Vec::new();
    for a in ac {
        let (Some(lat), Some(lon)) = (
            a.get("lat").and_then(Value::as_f64),
            a.get("lon").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let baro = a.get("alt_baro");
        let on_ground = baro.and_then(Value::as_str) == Some("ground");
        let alt_m = if on_ground {
            0.0
        } else {
            a.get("alt_geom")
                .and_then(Value::as_f64)
                .or_else(|| baro.and_then(Value::as_f64))
                .unwrap_or(0.0)
                * 0.3048
        };
        out.push(Plane {
            icao: a.get("hex").and_then(Value::as_str).unwrap_or("").into(),
            callsign: a
                .get("flight")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .into(),
            lat,
            lon,
            alt_m,
            heading_deg: a.get("track").and_then(Value::as_f64).unwrap_or(0.0),
            speed_mps: a.get("gs").and_then(Value::as_f64).unwrap_or(0.0) * 0.514444,
            on_ground,
            t_pos: now - a.get("seen_pos").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    Ok(out)
}

impl Plane {
    /// Dead-reckoned `(lat, lon, alt_m)` at unix time `t`.
    pub fn at(&self, t: f64) -> (f64, f64, f64) {
        if self.on_ground && self.speed_mps < 1.0 {
            return (self.lat, self.lon, self.alt_m);
        }
        let d = self.speed_mps * (t - self.t_pos).clamp(0.0, 120.0) / 1000.0
            / geo::EARTH_RADIUS_KM;
        if d < 1e-12 {
            return (self.lat, self.lon, self.alt_m);
        }
        let (p1, l1, brg) = (
            self.lat.to_radians(),
            self.lon.to_radians(),
            self.heading_deg.to_radians(),
        );
        let lat2 = (p1.sin() * d.cos() + p1.cos() * d.sin() * brg.cos()).asin();
        let lon2 =
            l1 + (brg.sin() * d.sin() * p1.cos()).atan2(d.cos() - p1.sin() * lat2.sin());
        (
            lat2.to_degrees(),
            (lon2.to_degrees() + 180.0).rem_euclid(360.0) - 180.0,
            self.alt_m,
        )
    }
}

/// Upsert `new` into `list` by ICAO (newest `t_pos` wins), then drop stale rows.
pub fn merge(list: &mut Vec<Plane>, new: Vec<Plane>, now: f64) -> usize {
    let mut n = 0;
    for p in new {
        match list.iter_mut().find(|q| q.icao == p.icao) {
            Some(q) if p.t_pos > q.t_pos => {
                *q = p;
                n += 1;
            }
            Some(_) => {}
            None => {
                list.push(p);
                n += 1;
            }
        }
    }
    list.retain(|p| now - p.t_pos <= 300.0);
    n
}

pub struct SatSet {
    names: Vec<String>,
    elems: Vec<sgp4::Elements>,
    props: Vec<sgp4::Propagator>,
}

impl SatSet {
    pub fn from_csv(s: &str) -> SatSet {
        let mut set = SatSet {
            names: Vec::new(),
            elems: Vec::new(),
            props: Vec::new(),
        };
        for e in sgp4::parse_celestrak_csv(s) {
            if let Ok(p) = sgp4::Propagator::new(&e) {
                set.names.push(e.name.clone());
                set.elems.push(e);
                set.props.push(p);
            }
        }
        set
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Render-frame positions (km) at unix time `unix`.
    pub fn positions(&self, unix: f64) -> Vec<DVec3> {
        let jd = geo::julian_date(unix);
        let gmst = geo::gmst_rad(jd);
        let (elems, props) = (&self.elems, &self.props);
        let one = |i: usize| -> DVec3 {
            let minutes = sgp4::epoch_minutes(&elems[i], jd);
            match props[i].propagate(minutes) {
                Ok((r, _)) => geo::eci_to_ecef(r, gmst),
                Err(_) => DVec3::default(),
            }
        };
        let n = elems.len();
        if n <= 2000 {
            return (0..n).map(one).collect();
        }
        let threads = std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4);
        let chunk = (n + threads - 1) / threads;
        std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|k| {
                    let one = &one;
                    s.spawn(move || {
                        let lo = (k * chunk).min(n);
                        let hi = ((k + 1) * chunk).min(n);
                        (lo..hi).map(one).collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect()
        })
    }
}

fn curl(url: &str) -> Option<String> {
    let out = std::process::Command::new("curl")
        .args(["-sSf", "--max-time", "30", url])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())
        .flatten()
}

/// Poll OpenSky every 15 minutes and forward parsed planes.
pub fn spawn_opensky(tx: Sender<Vec<Plane>>) {
    std::thread::spawn(move || loop {
        if let Some(body) = curl("https://opensky-network.org/api/states/all") {
            if let Ok(v) = parse_opensky(&body) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(900));
    });
}

/// Poll ADSB.lol every minute while `center`'s zoomed-in flag is set.
pub fn spawn_adsblol(center: Arc<Mutex<(f64, f64, bool)>>, tx: Sender<Vec<Plane>>) {
    std::thread::spawn(move || loop {
        let (lat, lon, on) = *center.lock().unwrap();
        if on {
            let url = format!("https://api.adsb.lol/v2/point/{lat:.3}/{lon:.3}/250");
            if let Some(body) = curl(&url) {
                if let Ok(v) = parse_adsblol(&body) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    });
}

/// Poll ADSB.lol military aircraft every two minutes and forward them with
/// callsigns prefixed `MIL ` so the viewer can colour them distinctly.
pub fn spawn_adsb_mil(tx: Sender<Vec<Plane>>) {
    std::thread::spawn(move || loop {
        if let Some(body) = curl("https://api.adsb.lol/v2/mil") {
            if let Ok(mut v) = parse_adsblol(&body) {
                for p in &mut v {
                    p.callsign = format!("MIL {}", p.callsign);
                }
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(120));
    });
}

/// Return the CelesTrak CSV, refreshing `cache_path` when older than two hours.
pub fn fetch_celestrak(cache_path: &Path) -> Result<String, String> {
    let fresh = std::fs::metadata(cache_path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|age| age.as_secs() < 2 * 3600)
        .unwrap_or(false);
    if fresh {
        if let Ok(s) = std::fs::read_to_string(cache_path) {
            return Ok(s);
        }
    }
    let url = "https://celestrak.org/NORAD/elements/gp.php?GROUP=active&FORMAT=csv";
    match curl(url) {
        Some(body) => {
            if let Some(dir) = cache_path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(cache_path, &body);
            Ok(body)
        }
        None => std::fs::read_to_string(cache_path)
            .map_err(|e| format!("fetch failed and no cache: {e}")),
    }
}
