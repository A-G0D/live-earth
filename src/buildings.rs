//! Parse OSM API 0.6 `map.json` responses into building footprints.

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
