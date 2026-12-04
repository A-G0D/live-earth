//! Slippy-map tile cache: URL templates, zoom selection, an LRU cache with
//! parent-tile fallback, and a background curl fetcher.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// FxHash: the tile key is three u32s; SipHash showed up in profiles.
#[derive(Default)]
struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, b: &[u8]) { for &x in b { self.write_u64(x as u64) } }
    fn write_u32(&mut self, v: u32) { self.write_u64(v as u64) }
    fn write_u64(&mut self, v: u64) { self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95) }
}
type TileMap = HashMap<(u32, u32, u32), Arc<Entry>, BuildHasherDefault<Fx>>;

/// sRGB u8 -> linear, replacing a per-pixel powf.
fn to_linear() -> &'static [f32; 256] {
    static T: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)))
}
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use crate::earth::Imagery;
use crate::geo::tile_xy;

const S: usize = 256;
const TILE_BYTES: usize = S * S * 3;
const PENDING_CAP: usize = 1024;

/// Esri answers out-of-coverage z20 requests with HTTP 200 and a flat light-grey
/// "Map data not yet available" image. Detect it so it is never cached or
/// fetched twice. True when >= 85% of pixels sit within 8 levels of one grey
/// in 180..=230 and the channels are within 6 of each other.
fn is_placeholder(rgb: &[u8]) -> bool {
    // shortcut: a real flat-grey z20 roof could trip it; the cost is only that
    // this one tile is remembered as absent and the ancestor stays on screen.
    let n = rgb.len() / 3;
    if n == 0 {
        return false;
    }
    let mut hist = [0u32; 256];
    for p in rgb.chunks_exact(3) {
        let (r, g, b) = (p[0], p[1], p[2]);
        if r.max(g).max(b) - r.min(g).min(b) <= 6 {
            hist[r as usize] += 1;
        }
    }
    let need = (n as u64 * 85).div_ceil(100); // 85%, rounded up
    (180..=230u32).any(|c| {
        let win: u64 = hist[c.saturating_sub(8) as usize..=(c + 8).min(255) as usize]
            .iter()
            .map(|&v| v as u64)
            .sum();
        win >= need
    })
}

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

/// A thread's remembered lookup: the id it was made for, the tile actually
/// used, and its pixels.
type Hit = ((usize, u64, (u32, u32, u32)), (u32, u32, u32), Arc<Entry>);

/// Slot in `slots` belonging to the cache matched by `is_cache`, else a free
/// one, else slot 0. A few slots per thread keep two caches sampled in turn
/// (imagery, night lights) from evicting each other.
fn slot_for<T>(slots: &[Option<T>; 4], is_cache: impl Fn(&T) -> bool) -> usize {
    if let Some(i) = slots.iter().position(|s| s.as_ref().map_or(false, &is_cache)) {
        return i;
    }
    slots.iter().position(|s| s.is_none()).unwrap_or(0)
}

thread_local! {
    /// Per-thread last lookup, one slot per recently sampled `TileCache`, keyed
    /// by the cache's address. The stamp in the id invalidates it as soon as
    /// that cache changes.
    /// (cache addr, stamp, wanted key) -> loaded tile used for it.
    static LAST_HIT: std::cell::RefCell<[Option<Hit>; 4]> = const { std::cell::RefCell::new([None, None, None, None]) };
    /// Per-thread last missed tile, one slot per cache. Repeated misses for the
    /// same key skip the `requests` lock (at most one lock per tile per thread
    /// until another miss replaces it).
    static LAST_MISS: Cell<[Option<(usize, (u32, u32, u32))>; 4]> = const { Cell::new([None, None, None, None]) };
}

/// Thread-safe LRU cache of 256x256 RGB tiles, keyed by `(z, x, y)`.
pub struct TileCache {
    dir: PathBuf,
    template: String,
    max_zoom: u32,
    max_tiles: usize,
    tiles: RwLock<TileMap>,
    requests: Mutex<Requests>,
    /// Tiles the server has no imagery for (placeholder or HTTP error). Never
    /// requested again; mirrored to an empty `dir/z/x/y.none` marker so the
    /// knowledge survives a restart.
    absent: Mutex<HashSet<(u32, u32, u32)>>,
    stamp: AtomicU64,
}

impl TileCache {
    pub fn new(dir: PathBuf, template: &str, max_zoom: u32, max_tiles: usize) -> Self {
        Self {
            dir,
            template: template.to_string(),
            max_zoom,
            max_tiles,
            tiles: RwLock::new(TileMap::default()),
            requests: Mutex::new(Requests::default()),
            absent: Mutex::new(HashSet::new()),
            stamp: AtomicU64::new(0),
        }
    }

    fn path(&self, z: u32, x: u32, y: u32, ext: &str) -> PathBuf {
        self.dir
            .join(z.to_string())
            .join(x.to_string())
            .join(format!("{y}.{ext}"))
    }

    /// Remember that `key` has no imagery, on disk and in memory.
    fn mark_absent(&self, z: u32, x: u32, y: u32) {
        self.absent.lock().unwrap().insert((z, x, y));
        let path = self.path(z, x, y, "none");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, []);
    }

    /// True if `key` is known to be absent, in memory or via its `.none` marker.
    fn known_absent(&self, key: (u32, u32, u32)) -> bool {
        if self.absent.lock().unwrap().contains(&key) {
            return true;
        }
        if !self.path(key.0, key.1, key.2, "none").exists() {
            return false;
        }
        self.absent.lock().unwrap().insert(key);
        true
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

    /// Queue every tile within `r` of the tile containing `(lat, lon)` at zoom
    /// `z`, skipping tiles already cached or queued. Farthest tiles go first
    /// and the centre lands last, so the fetcher (which serves the newest
    /// request first) fetches the most important tile first.
    pub fn prefetch(&self, lat: f64, lon: f64, z: u32, r: u32) {
        if z > self.max_zoom {
            return;
        }
        let (fx, fy) = tile_xy(lat, lon, z);
        let n = 1i64 << z;
        let cx = (fx.floor() as i64).clamp(0, n - 1);
        let cy = (fy.floor() as i64).clamp(0, n - 1);
        let r = r as i64;
        // Clipping to the valid tile range gives the ring with no duplicates.
        let (x0, x1) = ((cx - r).max(0), (cx + r).min(n - 1));
        let (y0, y1) = ((cy - r).max(0), (cy + r).min(n - 1));
        let mut ring = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = (x - cx) * (x - cx) + (y - cy) * (y - cy);
                ring.push((d, (z, x as u32, y as u32)));
            }
        }
        ring.sort_by_key(|&(d, _)| std::cmp::Reverse(d));

        let tiles = self.tiles.read().unwrap();
        let mut req = self.requests.lock().unwrap();
        let absent = self.absent.lock().unwrap();
        for (_, key) in ring {
            if tiles.contains_key(&key) || absent.contains(&key) {
                continue;
            }
            if req.pending.len() >= PENDING_CAP {
                break;
            }
            if req.pending.insert(key) {
                req.wanted.push(key);
            }
        }
    }

    /// Queue `key` for the fetcher unless this thread just did so.
    /// Finest loaded ancestor of `want` (requesting `want` itself if missing).
    fn lookup(&self, want: (u32, u32, u32), fx: f64, fy: f64) -> Option<((u32, u32, u32), Arc<Entry>)> {
        let tiles = self.tiles.read().unwrap();
        if !tiles.contains_key(&want) {
            self.request_missing(want);
        }
        let z = want.0;
        for zz in (0..=z).rev() {
            let scale = (1u64 << (z - zz)) as f64;
            let m = 1i64 << zz;
            let tx = ((fx / scale).floor() as i64).clamp(0, m - 1) as u32;
            let ty = ((fy / scale).floor() as i64).clamp(0, m - 1) as u32;
            if let Some(e) = tiles.get(&(zz, tx, ty)) {
                let stamp = self.stamp.load(Ordering::Relaxed);
                if e.stamp.load(Ordering::Relaxed) != stamp {
                    e.stamp.store(stamp, Ordering::Relaxed);
                }
                return Some(((zz, tx, ty), e.clone()));
            }
        }
        None
    }

    fn request_missing(&self, key: (u32, u32, u32)) {
        let cache = self as *const Self as usize;
        let known = LAST_MISS.with(|last| {
            let mut slots = last.get();
            if slots.iter().any(|s| matches!(s, Some((a, k)) if *a == cache && *k == key)) {
                return true;
            }
            let i = slot_for(&slots, |s| s.0 == cache);
            slots[i] = Some((cache, key));
            last.set(slots);
            false
        });
        // Checked after the per-thread dedupe: it locks and stats the disk.
        if known || self.known_absent(key) {
            return;
        }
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
        if is_placeholder(&rgb) {
            self.mark_absent(z, x, y);
            return Err("placeholder tile".into());
        }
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
        // Known absent: nothing to load, and nothing to fetch.
        if self.known_absent((z, x, y)) {
            return true;
        }
        let Ok(bytes) = std::fs::read(self.path(z, x, y, "jpg")) else {
            return false;
        };
        let Ok(rgb) = Self::decode(&bytes) else {
            return false;
        };
        if is_placeholder(&rgb) {
            self.mark_absent(z, x, y);
            let _ = std::fs::remove_file(self.path(z, x, y, "jpg"));
            return true;
        }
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
            z,
            (fx.floor() as i64).clamp(0, n - 1) as u32,
            (fy.floor() as i64).clamp(0, n - 1) as u32,
        );
        // `stamp` changes on every insert (the only place tiles are added or evicted),
        // so a thread's last lookup stays valid while it is unchanged: no shared lock per pixel.
        let id = (self as *const Self as usize, self.stamp.load(Ordering::Relaxed), want);
        let (hit, entry) = LAST_HIT.with(|c| {
            {
                let slots = c.borrow();
                for (cid, hit, e) in slots.iter().flatten() {
                    if *cid == id {
                        return Some((*hit, e.clone()));
                    }
                }
            }
            let found = self.lookup(want, fx, fy);
            let mut slots = c.borrow_mut();
            match &found {
                Some((k, e)) => {
                    let i = slot_for(&slots, |s| s.0.0 == id.0);
                    slots[i] = Some((id, *k, e.clone()));
                }
                None => {
                    if let Some(i) = slots.iter().position(|s| s.as_ref().map_or(false, |s| s.0.0 == id.0)) {
                        slots[i] = None;
                    }
                }
            }
            found
        })?;
        let scale = (1u64 << (z - hit.0)) as f64;
        let (gx, gy) = (fx / scale, fy / scale);
        let (tx, ty) = (hit.1, hit.2);
        let rgb = &entry.rgb;
        // Bilinear sample in pixel-center coordinates.
        let px = ((gx - tx as f64) * S as f64 - 0.5).clamp(0.0, 255.0);
        let py = ((gy - ty as f64) * S as f64 - 0.5).clamp(0.0, 255.0);
        let (x0, y0) = (px.floor() as usize, py.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(S - 1), (y0 + 1).min(S - 1));
        let (wx, wy) = (px - x0 as f64, py - y0 as f64);
        let lin = to_linear();
        let at = |xx: usize, yy: usize| {
            let i = (yy * S + xx) * 3;
            [lin[rgb[i] as usize] as f64, lin[rgb[i + 1] as usize] as f64, lin[rgb[i + 2] as usize] as f64]
        };
        let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        let mut out = [0f32; 3];
        for c in 0..3 {
            let top = p00[c] + (p10[c] - p00[c]) * wx;
            let bot = p01[c] + (p11[c] - p01[c]) * wx;
            out[c] = (top + (bot - top) * wy) as f32; // already linear
        }
    Some(out)
}
}

/// Background thread: fetch wanted tiles with one parallel `curl` per batch.
pub fn spawn_fetcher(cache: Arc<TileCache>, user_agent: &str) -> std::thread::JoinHandle<()> {
    const BATCH: usize = 48;
    let ua = user_agent.to_string();
    std::thread::spawn(move || loop {
        let mut wanted = cache.take_wanted();
        wanted.reverse(); // newest requests first
        if wanted.is_empty() {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }

        // Disk already satisfies some of these; don't hit the network for them.
        let mut batch: Vec<(u32, u32, u32)> = Vec::new();
        for key in wanted {
            if !cache.load_disk(key.0, key.1, key.2) {
                batch.push(key);
            }
        }
        // Anything past the batch size goes back on the queue for a later round.
        let rest = if batch.len() > BATCH { batch.split_off(BATCH) } else { Vec::new() };

        if !batch.is_empty() {
            let mut cmd = Command::new("curl");
            cmd.args([
                "-sSL", "--fail", "--max-time", "20", "-A", ua.as_str(),
                "--parallel", "--parallel-max", "16", "--parallel-immediate",
            ]);
            let mut parts = Vec::with_capacity(batch.len());
            for &(z, x, y) in &batch {
                let part = cache.path(z, x, y, "jpg.part");
                if let Some(parent) = part.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                cmd.arg("-o")
                    .arg(&part)
                    .arg(tile_url(cache.template(), z, x, y));
                parts.push(part);
            }
            // Some transfers may fail; each tile is judged by its output file.
            let _ = cmd.status();

            for (&(z, x, y), part) in batch.iter().zip(parts) {
                let jpg = cache.path(z, x, y, "jpg");
                let downloaded = std::fs::metadata(&part)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false);
                if downloaded && std::fs::rename(&part, &jpg).is_ok() {
                    if !cache.load_disk(z, x, y) {
                        let _ = std::fs::remove_file(&jpg);
                    }
                } else {
                    let _ = std::fs::remove_file(&part);
                    if !downloaded && z >= 20 {
                        // curl --fail left no output: the server has no tile there.
                        cache.mark_absent(z, x, y);
                    }
                }
            }
        }

        if !rest.is_empty() {
            let mut req = cache.requests.lock().unwrap();
            // `rest` is newest-first; push back oldest-first to keep arrival order.
            for key in rest.into_iter().rev() {
                if req.pending.insert(key) {
                    req.wanted.push(key);
                }
            }
        }
    })
}
