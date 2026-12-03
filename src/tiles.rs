//! Slippy-map tile cache: URL templates, zoom selection, an LRU cache with
//! parent-tile fallback, and a background curl fetcher.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use crate::earth::Imagery;
use crate::geo::tile_xy;

const S: usize = 256;
const TILE_BYTES: usize = S * S * 3;
const PENDING_CAP: usize = 256;

/// Replace `{z}`, `{x}` and `{y}` in a tile URL template.
pub fn tile_url(template: &str, z: u32, x: u32, y: u32) -> String {
    template
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

/// Zoom whose ground resolution is at least as fine as `m_per_px` at `lat_deg`.
pub fn zoom_for(m_per_px: f64, lat_deg: f64, max_zoom: u32) -> u32 {
    let ratio = 156543.03392 * lat_deg.to_radians().cos() / m_per_px;
    if !(ratio > 1.0) {
        return 0;
    }
    (ratio.log2().ceil() as u32).min(max_zoom)
}

struct Entry {
    rgb: Vec<u8>,
    stamp: AtomicU64,
}

/// Tiles not yet cached, drained by the fetcher. This is the only mutable
/// state `sample` needs on a miss, so it stays behind its own mutex.
#[derive(Default)]
struct Requests {
    wanted: Vec<(u32, u32, u32)>,
    pending: HashSet<(u32, u32, u32)>,
}

thread_local! {
    /// The last tile this thread found missing. Repeated misses for the same
    /// key skip the `requests` lock (at most one lock per tile per thread
    /// until another miss replaces it).
    static LAST_MISS: Cell<Option<(u32, u32, u32)>> = const { Cell::new(None) };
}

/// Thread-safe LRU cache of 256x256 RGB tiles, keyed by `(z, x, y)`.
pub struct TileCache {
    dir: PathBuf,
    template: String,
    max_zoom: u32,
    max_tiles: usize,
    tiles: RwLock<HashMap<(u32, u32, u32), Arc<Entry>>>,
    requests: Mutex<Requests>,
    stamp: AtomicU64,
}

impl TileCache {
    pub fn new(dir: PathBuf, template: &str, max_zoom: u32, max_tiles: usize) -> Self {
        Self {
            dir,
            template: template.to_string(),
            max_zoom,
            max_tiles,
            tiles: RwLock::new(HashMap::new()),
            requests: Mutex::new(Requests::default()),
            stamp: AtomicU64::new(0),
        }
    }

    fn path(&self, z: u32, x: u32, y: u32, ext: &str) -> PathBuf {
        self.dir
            .join(z.to_string())
            .join(x.to_string())
            .join(format!("{y}.{ext}"))
    }

    /// Store a 256x256 RGB8 tile, bumping its LRU stamp and evicting if needed.
    pub fn insert(&self, z: u32, x: u32, y: u32, mut rgb: Vec<u8>) {
        rgb.resize(TILE_BYTES, 0);
        let stamp = self.stamp.fetch_add(1, Ordering::Relaxed) + 1;
        let mut tiles = self.tiles.write().unwrap();
        tiles.insert((z, x, y), Arc::new(Entry { rgb, stamp: AtomicU64::new(stamp) }));
        while tiles.len() > self.max_tiles {
            // Coarse levels are the fallback for everything else; keep them.
            let victim = tiles
                .iter()
                .filter(|(k, _)| k.0 > 2)
                .min_by_key(|(_, e)| e.stamp.load(Ordering::Relaxed))
                .map(|(k, _)| *k);
            match victim {
                Some(k) => {
                    tiles.remove(&k);
                }
                None => break,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.tiles.read().unwrap().len()
    }

    /// Drain tiles requested by `sample` that were not yet cached.
    pub fn take_wanted(&self) -> Vec<(u32, u32, u32)> {
        let mut req = self.requests.lock().unwrap();
        let out = std::mem::take(&mut req.wanted);
        for t in &out {
            req.pending.remove(t);
        }
        out
    }

    /// Queue `key` for the fetcher unless this thread just did so.
    fn request_missing(&self, key: (u32, u32, u32)) {
        if LAST_MISS.with(|last| last.get() == Some(key)) {
            return;
        }
        LAST_MISS.with(|last| last.set(Some(key)));
        let mut req = self.requests.lock().unwrap();
        if req.pending.len() < PENDING_CAP && req.pending.insert(key) {
            req.wanted.push(key);
        }
    }

    fn decode(bytes: &[u8]) -> Result<Vec<u8>, String> {
        let img = image::load_from_memory(bytes)
            .map_err(|e| e.to_string())?
            .to_rgb8();
        if img.width() as usize == S && img.height() as usize == S {
            return Ok(img.into_raw());
        }
        Ok(image::imageops::resize(
            &img,
            S as u32,
            S as u32,
            image::imageops::FilterType::Triangle,
        )
        .into_raw())
    }

    /// Write a JPEG to `dir/z/x/y.jpg`, then decode and cache it.
    pub fn store_bytes(&self, z: u32, x: u32, y: u32, bytes: &[u8]) -> Result<(), String> {
        let rgb = Self::decode(bytes)?;
        let path = self.path(z, x, y, "jpg");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        self.insert(z, x, y, rgb);
        Ok(())
    }

    /// Decode `dir/z/x/y.jpg` if present and cache it.
    pub fn load_disk(&self, z: u32, x: u32, y: u32) -> bool {
        let Ok(bytes) = std::fs::read(self.path(z, x, y, "jpg")) else {
            return false;
        };
        let Ok(rgb) = Self::decode(&bytes) else {
            return false;
        };
        self.insert(z, x, y, rgb);
        true
    }

    pub fn template(&self) -> &str {
        &self.template
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Imagery for TileCache {
    fn sample(&self, lat: f64, lon: f64, m_per_px: f64) -> Option<[f32; 3]> {
        let z = zoom_for(m_per_px, lat, self.max_zoom);
        let (fx, fy) = tile_xy(lat, lon, z);
        let n = 1i64 << z;
        let want = (
            (fx.floor() as i64).clamp(0, n - 1) as u32,
            (fy.floor() as i64).clamp(0, n - 1) as u32,
        );

        // One read lock for the whole lookup. Only a miss touches `requests`.
        let tiles = self.tiles.read().unwrap();
        let key = (z, want.0, want.1);
        if !tiles.contains_key(&key) {
            self.request_missing(key);
        }

        // Walk up to the finest loaded ancestor of the requested tile.
        for zz in (0..=z).rev() {
            let scale = 2f64.powi((z - zz) as i32);
            let (gx, gy) = (fx / scale, fy / scale);
            let m = 1i64 << zz;
            let tx = (gx.floor() as i64).clamp(0, m - 1) as u32;
            let ty = (gy.floor() as i64).clamp(0, m - 1) as u32;
            let key = (zz, tx, ty);
            let Some(entry) = tiles.get(&key) else {
                continue;
            };

            // LRU touch via a cheap relaxed store; no lock needed.
            let stamp = self.stamp.fetch_add(1, Ordering::Relaxed) + 1;
            entry.stamp.store(stamp, Ordering::Relaxed);

            // Bilinear sample in pixel-center coordinates.
            let px = ((gx - tx as f64) * S as f64 - 0.5).clamp(0.0, 255.0);
            let py = ((gy - ty as f64) * S as f64 - 0.5).clamp(0.0, 255.0);
            let (x0, y0) = (px.floor() as usize, py.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(S - 1), (y0 + 1).min(S - 1));
            let (wx, wy) = (px - x0 as f64, py - y0 as f64);
            let rgb = &entry.rgb;
            let at = |xx: usize, yy: usize| {
                let i = (yy * S + xx) * 3;
                [
                    rgb[i] as f64 / 255.0,
                    rgb[i + 1] as f64 / 255.0,
                    rgb[i + 2] as f64 / 255.0,
                ]
            };
            let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            let mut out = [0f32; 3];
            for c in 0..3 {
                let top = p00[c] + (p10[c] - p00[c]) * wx;
                let bot = p01[c] + (p11[c] - p01[c]) * wx;
                out[c] = (top + (bot - top) * wy).powf(2.2) as f32; // sRGB -> linear
            }
            return Some(out);
        }
        None
    }
}

/// Background thread: fetch wanted tiles with curl, at most four at a time.
pub fn spawn_fetcher(cache: Arc<TileCache>, user_agent: &str) -> std::thread::JoinHandle<()> {
    let ua = user_agent.to_string();
    std::thread::spawn(move || loop {
        let mut wanted = cache.take_wanted();
        wanted.reverse(); // newest requests first
        if wanted.is_empty() {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        type Job = (Child, PathBuf, PathBuf, u32, u32, u32);
        let mut batch: Vec<Job> = Vec::new();
        let drain = |batch: &mut Vec<Job>| {
            for (mut child, part, jpg, z, x, y) in batch.drain(..) {
                let ok = child.wait().map(|s| s.success()).unwrap_or(false);
                if ok && std::fs::rename(&part, &jpg).is_ok() {
                    let _ = cache.load_disk(z, x, y);
                } else {
                    let _ = std::fs::remove_file(&part);
                }
            }
        };

        for (z, x, y) in wanted {
            if cache.load_disk(z, x, y) {
                continue;
            }
            let part = cache.path(z, x, y, "jpg.part");
            if let Some(parent) = part.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let jpg = cache.path(z, x, y, "jpg");
            let url = tile_url(cache.template(), z, x, y);
            let spawned = Command::new("curl")
                .args(["-sSfL", "--max-time", "15", "-A", ua.as_str(), "-o"])
                .arg(&part)
                .arg(&url)
                .spawn();
            if let Ok(child) = spawned {
                batch.push((child, part, jpg, z, x, y));
            }
            if batch.len() >= 4 {
                drain(&mut batch);
            }
        }
        drain(&mut batch);
    })
}
