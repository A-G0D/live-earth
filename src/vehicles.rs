//! Surface vehicles (Digitraffic AIS boats, Amtraker trains) and upcoming
//! rocket launches (Launch Library 2).

use serde_json::Value;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Boat,
    Train,
}

#[derive(Debug, Clone)]
pub struct Vehicle {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub heading_deg: f64,
    pub speed_mps: f64,
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub net_unix: f64,
}

/// A JSON value that may be a number or a numeric string.
fn fnum(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// A JSON value that may be a string or an integer.
fn id_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn valid_lat(f: f64) -> bool {
    (-90.0..=90.0).contains(&f)
}

fn valid_lon(f: f64) -> bool {
    (-180.0..=180.0).contains(&f)
}

/// Parse a Digitraffic AIS `/api/ais/v1/locations` GeoJSON response.
pub fn parse_ais(s: &str) -> Result<Vec<Vehicle>, String> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let features = v
        .get("features")
        .and_then(Value::as_array)
        .ok_or("missing features")?;
    let mut out = Vec::new();
    for f in features {
        let coords = f
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(Value::as_array);
        let (Some(lon), Some(lat)) = (
            coords.and_then(|c| c.first()).and_then(Value::as_f64),
            coords.and_then(|c| c.get(1)).and_then(Value::as_f64),
        ) else {
            continue;
        };
        if !valid_lat(lat) || !valid_lon(lon) {
            continue;
        }
        let Some(id) = f.get("mmsi").and_then(id_string) else {
            continue;
        };
        let props = f.get("properties");
        let sog = fnum(props.and_then(|p| p.get("sog"))).unwrap_or(0.0);
        let cog = fnum(props.and_then(|p| p.get("cog")));
        let heading = fnum(props.and_then(|p| p.get("heading")));
        let heading_deg = match heading {
            Some(h) if h != 511.0 => h,
            _ => match cog {
                Some(c) if c < 360.0 => c,
                _ => 0.0,
            },
        }
        .rem_euclid(360.0);
        out.push(Vehicle {
            kind: Kind::Boat,
            name: format!("MMSI {id}"),
            id,
            lat,
            lon,
            heading_deg,
            speed_mps: sog * 0.514444,
        });
    }
    Ok(out)
}

fn compass_heading(s: &str) -> f64 {
    match s.trim().to_ascii_uppercase().as_str() {
        "N" => 0.0,
        "NE" => 45.0,
        "E" => 90.0,
        "SE" => 135.0,
        "S" => 180.0,
        "SW" => 225.0,
        "W" => 270.0,
        "NW" => 315.0,
        _ => 0.0,
    }
}

/// Parse an Amtraker `/v3/trains` response (object of per-train arrays).
pub fn parse_amtraker(s: &str) -> Result<Vec<Vehicle>, String> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let obj = v.as_object().ok_or("expected object of trains")?;
    let mut out = Vec::new();
    for trains in obj.values() {
        let Some(trains) = trains.as_array() else {
            continue;
        };
        for t in trains {
            let (Some(lat), Some(lon)) = (
                t.get("lat").and_then(Value::as_f64),
                t.get("lon").and_then(Value::as_f64),
            ) else {
                continue;
            };
            if !valid_lat(lat) || !valid_lon(lon) {
                continue;
            }
            let Some(id) = t.get("trainNum").and_then(id_string) else {
                continue;
            };
            let route = t.get("routeName").and_then(Value::as_str).unwrap_or("");
            let heading = t.get("heading").and_then(Value::as_str).unwrap_or("");
            let velocity = fnum(t.get("velocity")).unwrap_or(0.0);
            out.push(Vehicle {
                kind: Kind::Train,
                name: format!("{route} {id}"),
                id,
                lat,
                lon,
                heading_deg: compass_heading(heading),
                speed_mps: velocity * 0.44704,
            });
        }
    }
    Ok(out)
}

/// Days since 1970-01-01 for a proleptic Gregorian civil date
/// (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Parse an ISO 8601 UTC timestamp of the form `YYYY-MM-DDTHH:MM:SSZ`.
fn parse_iso_utc(s: &str) -> Option<f64> {
    let s = s.trim().strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let mo: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    if dp.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let mut tp = time.split(':');
    let h: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next()?.parse().ok()?;
    let sec: f64 = tp.next()?.parse().ok()?;
    if tp.next().is_some() || !(0..=23).contains(&h) || !(0..=59).contains(&mi) {
        return None;
    }
    Some(days_from_civil(y, mo, d) as f64 * 86400.0 + (h * 3600 + mi * 60) as f64 + sec)
}

/// Parse a Launch Library 2 `/launches/upcoming/` response.
pub fn parse_ll2(s: &str) -> Result<Vec<Launch>, String> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .ok_or("missing results")?;
    let mut out = Vec::new();
    for r in results {
        let Some(name) = r.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(net_unix) = r.get("net").and_then(Value::as_str).and_then(parse_iso_utc) else {
            continue;
        };
        let pad = r.get("pad").filter(|p| !p.is_null());
        let (Some(lat), Some(lon)) = (
            fnum(pad.and_then(|p| p.get("latitude"))),
            fnum(pad.and_then(|p| p.get("longitude"))),
        ) else {
            continue;
        };
        if !valid_lat(lat) || !valid_lon(lon) {
            continue;
        }
        out.push(Launch {
            name: name.to_string(),
            lat,
            lon,
            net_unix,
        });
    }
    Ok(out)
}

/// Human-readable T-minus / T-plus text for `net` at time `now`.
pub fn countdown(now: f64, net: f64) -> String {
    let sign = if net > now { "T-" } else { "T+" };
    let secs = (net - now).abs().floor() as i64;
    let days = secs / 86400;
    let rem = secs % 86400;
    let text = format!("{:02}:{:02}:{:02}", rem / 3600, (rem / 60) % 60, rem % 60);
    if days >= 1 {
        format!("{sign}{days}d {text}")
    } else {
        format!("{sign}{text}")
    }
}

fn curl(url: &str) -> Option<String> {
    let out = std::process::Command::new("curl")
        .args(["-sSf", "--compressed", "--max-time", "30", url])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())
        .flatten()
}

/// Poll Digitraffic AIS and Amtraker every two minutes and forward both.
pub fn spawn_vehicles(tx: Sender<Vec<Vehicle>>) {
    std::thread::spawn(move || loop {
        let mut got = false;
        let mut all = Vec::new();
        if let Some(body) = curl("https://meri.digitraffic.fi/api/ais/v1/locations") {
            if let Ok(v) = parse_ais(&body) {
                all.extend(v);
                got = true;
            }
        }
        if let Some(body) = curl("https://api-v3.amtraker.com/v3/trains") {
            if let Ok(v) = parse_amtraker(&body) {
                all.extend(v);
                got = true;
            }
        }
        if got && tx.send(all).is_err() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(120));
    });
}

/// Poll Launch Library 2 every 30 minutes and forward upcoming launches.
pub fn spawn_launches(tx: Sender<Vec<Launch>>) {
    std::thread::spawn(move || loop {
        let url = "https://ll.thespacedevs.com/2.3.0/launches/upcoming/?limit=10&mode=normal";
        if let Some(body) = curl(url) {
            if let Ok(v) = parse_ll2(&body) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1800));
    });
}
