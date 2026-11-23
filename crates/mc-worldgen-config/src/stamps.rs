//! Sculpted stamps (world gen project, WG-T3, `docs/extensions/worldgen/DESIGN-TOOLS.md` section 2): reusable shapes the generator scatters
//! procedurally. A stamp is binary data (a heightfield landform, a signed-distance cave room, or a tube path), referenced from the config by
//! `{ name, sha }`; the bytes live in the pack (`worldgen/stamps/<name>.stamp`) and in the world (`worldgen/stamps/<sha256>.stamp`).
//!
//! * [`Stamp`]: decode / encode / sample the three kinds. Little endian: `MCST`, version 1, kind, then
//!   * height: `w u16, h u16, cell u8 (blocks per sample), unit u8 (samples per block)`, `w * h` i16;
//!   * volume: `n u8, cell u8, unit u8 (distance steps per block)`, `n^3` i8 signed distance (negative = inside), index `(y * n + z) * n + x`;
//!   * path: `count u8 (1..=16)`, then `x y z radius` as f32 each (a Catmull-Rom tube).
//! * [`StampScatter`]: one scatter entry (a biome's `stamps`, a stamps carver's `stamps`, a graph `scatter` node's `stamps`).
//! * [`ScatterSet`]: the entries compiled against the [`library`]. **Placement is pure**: one candidate per lattice cell, every draw a SplitMix64
//!   hash of `(seed, owner, entry index, cell)`, so a column or block gets the same answer from whichever chunk (or the Studio) asks.
//! * The library is a process-wide content-addressed cache (`sha -> bytes`): the world store loads its folder into it, packs and the Studio
//!   register into it, the generator reads it. A stamp that is not in the library is skipped by the generator.

use crate::canonical::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub const MAGIC: &[u8; 4] = b"MCST";
pub const STAMP_VERSION: u8 = 1;
/// The most bytes of one stamp file.
pub const MAX_STAMP_BYTES: usize = 512 * 1024;
/// The most stamps a pack carries.
pub const MAX_PACK_STAMPS: usize = 64;
/// The most scatter entries of one biome / carver / node.
pub const MAX_SCATTERS: usize = 8;
pub const MAX_PATH_POINTS: usize = 16;
pub const HEIGHT_SIDE: std::ops::RangeInclusive<usize> = 16..=128;
pub const VOLUME_SIDE: std::ops::RangeInclusive<usize> = 8..=64;
/// A cave stamp's signed distance beyond this many blocks counts as "far outside".
pub const SD_FAR: f64 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampKind {
    Height,
    Volume,
    Path,
}

impl StampKind {
    pub fn name(self) -> &'static str {
        match self {
            StampKind::Height => "height",
            StampKind::Volume => "volume",
            StampKind::Path => "path",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Height { w: usize, h: usize, cell: u8, unit: u8, samples: Vec<i16> },
    Volume { n: usize, cell: u8, unit: u8, sd: Vec<i8> },
    Path { points: Vec<PathPoint> },
}

/// A decoded stamp.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub shape: Shape,
    /// The path's Catmull-Rom curve as a polyline `[x, y, z, radius]` (empty for the other kinds).
    poly: Vec<[f64; 4]>,
}

const POLY_STEPS: usize = 8;

fn catmull(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t)
}

fn polyline(points: &[PathPoint]) -> Vec<[f64; 4]> {
    let at = |i: isize| {
        let p = points[i.clamp(0, points.len() as isize - 1) as usize];
        [p.x as f64, p.y as f64, p.z as f64, p.radius as f64]
    };
    if points.len() == 1 {
        return vec![at(0), at(0)];
    }
    let mut out = Vec::with_capacity((points.len() - 1) * POLY_STEPS + 1);
    for i in 0..points.len() - 1 {
        let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for s in 0..POLY_STEPS {
            let t = s as f64 / POLY_STEPS as f64;
            let mut q = [0.0; 4];
            for k in 0..3 {
                q[k] = catmull(a[k], b[k], c[k], d[k], t);
            }
            // (the radius is joined linearly, so a tube never swells past its points)
            q[3] = b[3] + (c[3] - b[3]) * t;
            out.push(q);
        }
    }
    out.push(at(points.len() as isize - 1));
    out
}

impl Stamp {
    pub fn new(shape: Shape) -> Self {
        let poly = if let Shape::Path { points } = &shape { polyline(points) } else { Vec::new() };
        Self { shape, poly }
    }

    /// The path's curve as a polyline of `[x, y, z, radius]` (empty for the other kinds).
    pub fn path_poly(&self) -> &[[f64; 4]] {
        &self.poly
    }

    /// A flat height stamp (all zero).
    pub fn flat_height(side: usize, cell: u8) -> Self {
        Self::new(Shape::Height { w: side, h: side, cell, unit: 8, samples: vec![0; side * side] })
    }

    pub fn kind(&self) -> StampKind {
        match self.shape {
            Shape::Height { .. } => StampKind::Height,
            Shape::Volume { .. } => StampKind::Volume,
            Shape::Path { .. } => StampKind::Path,
        }
    }

    /// `(w, h, d)` in samples for the sizes column of the library.
    pub fn dims(&self) -> (usize, usize, usize) {
        match &self.shape {
            Shape::Height { w, h, .. } => (*w, *h, 1),
            Shape::Volume { n, .. } => (*n, *n, *n),
            Shape::Path { points } => (points.len(), 1, 1),
        }
    }

    /// The footprint radius in blocks at scale 1: every column the stamp can touch lies inside this circle round the stamp's centre, whatever the
    /// rotation.
    pub fn half_extent(&self) -> f64 {
        match &self.shape {
            Shape::Height { w, h, cell, .. } => {
                let (a, b) = (*w as f64 * *cell as f64 * 0.5, *h as f64 * *cell as f64 * 0.5);
                (a * a + b * b).sqrt()
            }
            Shape::Volume { n, cell, .. } => {
                let a = *n as f64 * *cell as f64 * 0.5;
                (2.0 * a * a).sqrt()
            }
            Shape::Path { points } => points.iter().map(|p| (((p.x * p.x + p.z * p.z) as f64).sqrt()) + p.radius as f64).fold(1.0, f64::max),
        }
    }

    /// The half height in blocks at scale 1 (volumes and paths; 0 for a heightfield).
    pub fn half_height(&self) -> f64 {
        match &self.shape {
            Shape::Height { .. } => 0.0,
            Shape::Volume { n, cell, .. } => *n as f64 * *cell as f64 * 0.5,
            Shape::Path { points } => points.iter().map(|p| (p.y.abs() + p.radius) as f64).fold(1.0, f64::max),
        }
    }

    /// The height in blocks at the stamp-local position `(u, v)` (blocks from the centre, scale 1), with the distance in blocks to the nearest
    /// edge of the sampled area; `None` outside the area or for another kind.
    pub fn height_sample(&self, u: f64, v: f64) -> Option<(f64, f64)> {
        let Shape::Height { w, h, cell, unit, samples } = &self.shape else { return None };
        let cell_f = *cell as f64;
        let gx = u / cell_f + (*w as f64 - 1.0) * 0.5;
        let gz = v / cell_f + (*h as f64 - 1.0) * 0.5;
        if gx < 0.0 || gz < 0.0 || gx > (*w - 1) as f64 || gz > (*h - 1) as f64 {
            return None;
        }
        let (x0, z0) = ((gx.floor() as usize).min(*w - 2), (gz.floor() as usize).min(*h - 2));
        let (fx, fz) = (gx - x0 as f64, gz - z0 as f64);
        let s = |x: usize, z: usize| samples[z * *w + x] as f64;
        let top = s(x0, z0) + (s(x0 + 1, z0) - s(x0, z0)) * fx;
        let bot = s(x0, z0 + 1) + (s(x0 + 1, z0 + 1) - s(x0, z0 + 1)) * fx;
        let value = (top + (bot - top) * fz) / *unit as f64;
        let edge = gx.min((*w - 1) as f64 - gx).min(gz).min((*h - 1) as f64 - gz) * cell_f;
        Some((value, edge))
    }

    /// The signed distance in blocks (negative inside) at the stamp-local position (blocks from the centre, scale 1). Volumes: trilinear, `SD_FAR`
    /// outside the grid. Paths: the distance to the tube. Heightfields have no volume: `SD_FAR`.
    pub fn sdf(&self, x: f64, y: f64, z: f64) -> f64 {
        match &self.shape {
            Shape::Height { .. } => SD_FAR,
            Shape::Volume { n, cell, unit, sd } => {
                let c = *cell as f64;
                let m = (*n - 1) as f64 * 0.5;
                let (gx, gy, gz) = (x / c + m, y / c + m, z / c + m);
                let hi = (*n - 1) as f64;
                if gx < 0.0 || gy < 0.0 || gz < 0.0 || gx > hi || gy > hi || gz > hi {
                    return SD_FAR;
                }
                let (x0, y0, z0) = ((gx.floor() as usize).min(*n - 2), (gy.floor() as usize).min(*n - 2), (gz.floor() as usize).min(*n - 2));
                let (fx, fy, fz) = (gx - x0 as f64, gy - y0 as f64, gz - z0 as f64);
                let at = |x: usize, y: usize, z: usize| sd[(y * *n + z) * *n + x] as f64;
                let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
                let x00 = l(at(x0, y0, z0), at(x0 + 1, y0, z0), fx);
                let x10 = l(at(x0, y0 + 1, z0), at(x0 + 1, y0 + 1, z0), fx);
                let x01 = l(at(x0, y0, z0 + 1), at(x0 + 1, y0, z0 + 1), fx);
                let x11 = l(at(x0, y0 + 1, z0 + 1), at(x0 + 1, y0 + 1, z0 + 1), fx);
                l(l(x00, x10, fy), l(x01, x11, fy), fz) / *unit as f64
            }
            Shape::Path { .. } => {
                let mut best = f64::MAX;
                for w in self.poly.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let ap = [x - a[0], y - a[1], z - a[2]];
                    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
                    let t = if len2 < 1e-12 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0) };
                    let q = [a[0] + ab[0] * t - x, a[1] + ab[1] * t - y, a[2] + ab[2] * t - z];
                    let d = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt() - (a[3] + (b[3] - a[3]) * t);
                    best = best.min(d);
                }
                best.min(SD_FAR)
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------ bytes

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.push(STAMP_VERSION);
        match &self.shape {
            Shape::Height { w, h, cell, unit, samples } => {
                out.push(0);
                out.extend_from_slice(&(*w as u16).to_le_bytes());
                out.extend_from_slice(&(*h as u16).to_le_bytes());
                out.push(*cell);
                out.push(*unit);
                for s in samples {
                    out.extend_from_slice(&s.to_le_bytes());
                }
            }
            Shape::Volume { n, cell, unit, sd } => {
                out.push(1);
                out.push(*n as u8);
                out.push(*cell);
                out.push(*unit);
                out.extend(sd.iter().map(|&v| v as u8));
            }
            Shape::Path { points } => {
                out.push(2);
                out.push(points.len() as u8);
                for p in points {
                    for v in [p.x, p.y, p.z, p.radius] {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        out
    }

    /// Reads and checks a stamp file.
    pub fn decode(b: &[u8]) -> Result<Stamp, String> {
        if b.len() > MAX_STAMP_BYTES {
            return Err(format!("a stamp is at most {MAX_STAMP_BYTES} bytes (got {})", b.len()));
        }
        if b.len() < 6 || &b[..4] != MAGIC {
            return Err("not a stamp file".into());
        }
        if b[4] != STAMP_VERSION {
            return Err(format!("stamp format {} is not known (this version reads {STAMP_VERSION})", b[4]));
        }
        let body = &b[6..];
        match b[5] {
            0 => {
                if body.len() < 6 {
                    return Err("the stamp is cut short".into());
                }
                let (w, h) = (u16::from_le_bytes([body[0], body[1]]) as usize, u16::from_le_bytes([body[2], body[3]]) as usize);
                let (cell, unit) = (body[4], body[5]);
                if !HEIGHT_SIDE.contains(&w) || !HEIGHT_SIDE.contains(&h) {
                    return Err(format!("a height stamp is {}..{} samples on a side (got {w} x {h})", HEIGHT_SIDE.start(), HEIGHT_SIDE.end()));
                }
                if !(1..=16).contains(&cell) || !(1..=64).contains(&unit) {
                    return Err("a height stamp's cell is 1..16 blocks and its unit 1..64 steps per block".into());
                }
                let data = &body[6..];
                if data.len() != w * h * 2 {
                    return Err(format!("a {w} x {h} height stamp holds {} bytes of samples (got {})", w * h * 2, data.len()));
                }
                let samples = data.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
                Ok(Stamp::new(Shape::Height { w, h, cell, unit, samples }))
            }
            1 => {
                if body.len() < 3 {
                    return Err("the stamp is cut short".into());
                }
                let (n, cell, unit) = (body[0] as usize, body[1], body[2]);
                if !VOLUME_SIDE.contains(&n) {
                    return Err(format!("a volume stamp is {}..{} cells on a side (got {n})", VOLUME_SIDE.start(), VOLUME_SIDE.end()));
                }
                if !(1..=4).contains(&cell) || !(1..=16).contains(&unit) {
                    return Err("a volume stamp's cell is 1..4 blocks and its unit 1..16 steps per block".into());
                }
                let data = &body[3..];
                if data.len() != n * n * n {
                    return Err(format!("a {n}^3 volume stamp holds {} bytes (got {})", n * n * n, data.len()));
                }
                Ok(Stamp::new(Shape::Volume { n, cell, unit, sd: data.iter().map(|&v| v as i8).collect() }))
            }
            2 => {
                if body.is_empty() {
                    return Err("the stamp is cut short".into());
                }
                let count = body[0] as usize;
                if !(1..=MAX_PATH_POINTS).contains(&count) {
                    return Err(format!("a path stamp has 1..{MAX_PATH_POINTS} points (got {count})"));
                }
                let data = &body[1..];
                if data.len() != count * 16 {
                    return Err(format!("a path of {count} points holds {} bytes (got {})", count * 16, data.len()));
                }
                let mut points = Vec::new();
                for c in data.as_chunks::<16>().0 {
                    let f = |i: usize| f32::from_le_bytes([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]]);
                    let p = PathPoint { x: f(0), y: f(1), z: f(2), radius: f(3) };
                    if ![p.x, p.y, p.z, p.radius].iter().all(|v| v.is_finite()) || p.x.abs() > 512.0 || p.y.abs() > 512.0 || p.z.abs() > 512.0 || !(0.5..=16.0).contains(&p.radius) {
                        return Err("a path point needs finite coordinates within 512 blocks and a radius of 0.5..16".into());
                    }
                    points.push(p);
                }
                Ok(Stamp::new(Shape::Path { points }))
            }
            k => Err(format!("stamp kind {k} is not known")),
        }
    }

    pub fn sha(&self) -> String {
        sha256_hex(&self.encode())
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------
// the library

#[derive(Clone)]
struct Entry {
    stamp: Arc<Stamp>,
    bytes: Arc<Vec<u8>>,
}

fn lib() -> &'static RwLock<HashMap<String, Entry>> {
    static LIB: OnceLock<RwLock<HashMap<String, Entry>>> = OnceLock::new();
    LIB.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Checks the bytes and puts them in the library; returns the sha (64 hex digits) the config refers to them by.
pub fn register(bytes: &[u8]) -> Result<String, String> {
    let stamp = Stamp::decode(bytes)?;
    let sha = sha256_hex(bytes);
    let mut l = lib().write().unwrap_or_else(|e| e.into_inner());
    l.entry(sha.clone()).or_insert_with(|| Entry { stamp: Arc::new(stamp), bytes: Arc::new(bytes.to_vec()) });
    Ok(sha)
}

/// A registered stamp by sha.
pub fn lookup(sha: &str) -> Option<Arc<Stamp>> {
    lib().read().unwrap_or_else(|e| e.into_inner()).get(sha).map(|e| e.stamp.clone())
}

/// Takes a stamp out of the library again (tests of a client that does not have it yet).
pub fn forget(sha: &str) {
    lib().write().unwrap_or_else(|e| e.into_inner()).remove(sha);
}

/// The bytes of a registered stamp.
pub fn raw(sha: &str) -> Option<Arc<Vec<u8>>> {
    lib().read().unwrap_or_else(|e| e.into_inner()).get(sha).map(|e| e.bytes.clone())
}

/// Registers every `*.stamp` file of a folder (bad files are skipped). Returns how many were registered.
pub fn load_dir(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "stamp") && e.metadata().is_ok_and(|m| m.len() as usize <= MAX_STAMP_BYTES) {
            if let Ok(bytes) = std::fs::read(&p) {
                match register(&bytes) {
                    Ok(_) => n += 1,
                    Err(e) => eprintln!("[worldgen] {}: not a usable stamp, skipped ({e})", p.display()),
                }
            }
        }
    }
    n
}

pub fn valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Names of stamps: like biome names, `a-z 0-9 _ . -`, 1..=48 characters.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
}

// ----------------------------------------------------------------------------------------------------------------------------------
// config types

/// A reference to a stamp: the name for people, the sha for the generator (the hash of the config covers the sha).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StampRef {
    pub name: String,
    pub sha: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    /// Any angle.
    #[default]
    Any,
    /// 0, 90, 180 or 270 degrees.
    Quarter,
    /// Always as drawn.
    Fixed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    /// The stamp's heights are added to the ground.
    #[default]
    Add,
    /// The stamp can only raise (the higher of the ground's offset and the stamp).
    Max,
    /// The stamp can only lower.
    Min,
}

fn default_range() -> [f64; 2] {
    [1.0, 1.0]
}
fn is_default_range(r: &[f64; 2]) -> bool {
    *r == [1.0, 1.0]
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// One scatter entry: where and how a stamp is placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StampScatter {
    pub stamp: StampRef,
    /// The lattice cell in blocks (64..=2048); one candidate per cell.
    pub spacing: u32,
    /// The chance a cell has a stamp (0..=1).
    pub chance: f64,
    /// The size multiplier is drawn from this range (0.5..=4); heights are not scaled (use `amplitude`).
    #[serde(default = "default_range", skip_serializing_if = "is_default_range")]
    pub scale: [f64; 2],
    #[serde(default)]
    pub rotation: Rotation,
    /// Flip half of the placements.
    #[serde(default)]
    pub mirror: bool,
    /// Heights are multiplied by a value drawn from this range (-8..=8; negative turns a hill into a crater). Not used by cave stamps.
    #[serde(default = "default_range", skip_serializing_if = "is_default_range")]
    pub amplitude: [f64; 2],
    #[serde(default)]
    pub blend: Blend,
    /// Extra feather in blocks: the stamp's heights ease to 0 over this distance in from its edge.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub falloff: f64,
}

impl StampScatter {
    pub fn new(stamp: StampRef) -> Self {
        Self { stamp, spacing: 256, chance: 0.5, scale: [1.0, 1.0], rotation: Rotation::Any, mirror: false, amplitude: [1.0, 1.0], blend: Blend::Add, falloff: 0.0 }
    }

    /// Problems as `(path under the entry, message)`.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut err = |p: &str, m: String| out.push((p.to_string(), m));
        if !valid_name(&self.stamp.name) {
            err("stamp.name", format!("\"{}\" is not a stamp name (a-z 0-9 _ . -, up to 48 characters)", self.stamp.name));
        }
        if !valid_sha(&self.stamp.sha) {
            err("stamp.sha", "the stamp's sha is 64 lowercase hex digits".into());
        }
        if !(64..=2048).contains(&self.spacing) {
            err("spacing", format!("spacing must be between 64 and 2048 blocks (got {})", self.spacing));
        }
        if !(self.chance.is_finite() && (0.0..=1.0).contains(&self.chance)) {
            err("chance", format!("chance must be between 0 and 1 (got {})", self.chance));
        }
        for (k, r, lo, hi) in [("scale", self.scale, 0.5, 4.0), ("amplitude", self.amplitude, -8.0, 8.0)] {
            if !r.iter().all(|v| v.is_finite() && *v >= lo && *v <= hi) || r[0] > r[1] {
                err(k, format!("{k} is a range inside {lo}..{hi}, low first (got {} to {})", r[0], r[1]));
            }
        }
        if !(self.falloff.is_finite() && (0.0..=512.0).contains(&self.falloff)) {
            err("falloff", format!("falloff must be between 0 and 512 blocks (got {})", self.falloff));
        }
        out
    }
}

/// Problems of a scatter list as `(path, message)` with `base` in front of the path.
pub fn list_problems(base: &str, list: &[StampScatter]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if list.len() > MAX_SCATTERS {
        out.push((base.to_string(), format!("at most {MAX_SCATTERS} stamp entries (got {})", list.len())));
    }
    for (i, s) in list.iter().enumerate() {
        for (p, m) in s.problems() {
            out.push((format!("{base}[{i}].{p}"), m));
        }
    }
    out
}

/// Every stamp the config refers to, once each (by sha), in the order they are met.
pub fn referenced(gen: &crate::types::GenConfig) -> Vec<StampRef> {
    let mut out: Vec<StampRef> = Vec::new();
    let mut add = |list: &[StampScatter]| {
        for s in list {
            if !out.iter().any(|r| r.sha == s.stamp.sha) {
                out.push(s.stamp.clone());
            }
        }
    };
    let from_graph = |g: &Option<crate::graph::Graph>, add: &mut dyn FnMut(&[StampScatter])| {
        if let Some(g) = g {
            for n in &g.nodes {
                add(&n.stamps);
            }
        }
    };
    for b in &gen.band_biomes {
        add(&b.stamps);
        from_graph(&b.graph, &mut add);
        for l in &b.layers {
            match &l.kind {
                crate::layers::LayerKind::Stamps { stamps } => add(stamps),
                crate::layers::LayerKind::LegacyGraph { graph } => from_graph(&Some(graph.clone()), &mut add),
                _ => {}
            }
        }
    }
    for k in [&gen.carvers, &gen.deep.carvers] {
        for e in &k.extra {
            add(&e.stamps);
            from_graph(&e.graph, &mut add);
        }
    }
    out
}

// ----------------------------------------------------------------------------------------------------------------------------------
// placement

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn cell_hash(seed: u64, owner: u64, index: u32, i: i64, j: i64) -> u64 {
    let mut h = mix64(seed ^ 0x57a4_9c1d_e3b2_6f08);
    h = mix64(h ^ owner.wrapping_mul(0xd6e8_feb8_6659_fd93));
    h = mix64(h ^ (index as u64).wrapping_mul(0xa076_1d64_78bd_642f));
    h = mix64(h ^ (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    mix64(h ^ (j as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
}

/// One placed stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f64,
    pub z: f64,
    /// 0..1: where in the carver's rows a cave stamp sits.
    pub y_frac: f64,
    pub cos: f64,
    pub sin: f64,
    pub mirror: bool,
    pub scale: f64,
    pub amp: f64,
}

impl Placement {
    /// World offset -> stamp-local horizontal coordinates at scale 1.
    #[inline]
    pub fn local(&self, wx: f64, wz: f64) -> (f64, f64) {
        let (dx, dz) = (wx - self.x, wz - self.z);
        let u = (dx * self.cos + dz * self.sin) / self.scale;
        let v = (-dx * self.sin + dz * self.cos) / self.scale;
        (if self.mirror { -u } else { u }, v)
    }
}

/// The placements of one scatter entry whose lattice cell can reach the box `[x0, x1] x [z0, z1]` (blocks) with a footprint of `reach` blocks
/// (the stamp's `half_extent` at the largest scale, plus the falloff). In cell order (x, then z), so the order is the same for every caller.
pub fn placements(seed: u64, owner: u64, index: u32, s: &StampScatter, reach: f64, bounds: [f64; 4]) -> Vec<Placement> {
    let sp = s.spacing.max(1) as f64;
    let (i0, i1) = (((bounds[0] - reach) / sp).floor() as i64, ((bounds[2] + reach) / sp).floor() as i64);
    let (j0, j1) = (((bounds[1] - reach) / sp).floor() as i64, ((bounds[3] + reach) / sp).floor() as i64);
    let mut out = Vec::new();
    if (i1 - i0 + 1) * (j1 - j0 + 1) > 1_000_000 {
        return out;
    }
    for i in i0..=i1 {
        for j in j0..=j1 {
            let mut st = cell_hash(seed, owner, index, i, j);
            let mut next = || {
                st = st.wrapping_add(0x9e37_79b9_7f4a_7c15);
                (mix64(st) >> 11) as f64 / (1u64 << 53) as f64
            };
            let (d_chance, d_x, d_z, d_rot, d_mirror, d_scale, d_amp, d_y) = (next(), next(), next(), next(), next(), next(), next(), next());
            if d_chance >= s.chance {
                continue;
            }
            let angle = match s.rotation {
                Rotation::Any => d_rot * std::f64::consts::TAU,
                Rotation::Quarter => (d_rot * 4.0).floor().min(3.0) * std::f64::consts::FRAC_PI_2,
                Rotation::Fixed => 0.0,
            };
            out.push(Placement {
                x: (i as f64 + d_x) * sp,
                z: (j as f64 + d_z) * sp,
                y_frac: d_y,
                cos: mc_jvm::det_math::cos(angle),
                sin: mc_jvm::det_math::sin(angle),
                mirror: s.mirror && d_mirror < 0.5,
                scale: s.scale[0] + (s.scale[1] - s.scale[0]) * d_scale,
                amp: s.amplitude[0] + (s.amplitude[1] - s.amplitude[0]) * d_amp,
            });
        }
    }
    out
}

/// What a set is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Height,
    Cave,
}

struct SetEntry {
    s: StampScatter,
    stamp: Arc<Stamp>,
    index: u32,
}

/// A scatter list compiled against the library.
pub struct ScatterSet {
    seed: u64,
    owner: u64,
    entries: Vec<SetEntry>,
}

/// A placed cave stamp.
pub struct CavePlacement<'a> {
    stamp: &'a Stamp,
    pub p: Placement,
    pub y: f64,
    /// Horizontal and vertical reach in blocks.
    pub reach_xz: f64,
    pub reach_y: f64,
}

impl CavePlacement<'_> {
    /// The signed distance in blocks (negative inside) at a world position.
    #[inline]
    pub fn sd(&self, wx: f64, wy: f64, wz: f64) -> f64 {
        let (u, v) = self.p.local(wx, wz);
        self.stamp.sdf(u, (wy - self.y) / self.p.scale, v) * self.p.scale
    }

    /// Whether the placement can touch the box.
    pub fn reaches(&self, x0: f64, z0: f64, x1: f64, z1: f64, y0: f64, y1: f64) -> bool {
        self.p.x + self.reach_xz >= x0 && self.p.x - self.reach_xz <= x1 && self.p.z + self.reach_xz >= z0 && self.p.z - self.reach_xz <= z1 && self.y + self.reach_y >= y0 && self.y - self.reach_y <= y1
    }
}

/// Says once per stamp that a scatter entry was left out because the library does not have the stamp (the terrain then differs from the config's).
fn warn_dropped(r: &StampRef) {
    static SAID: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    if SAID.get_or_init(Default::default).lock().map_or(true, |mut s| s.insert(r.sha.clone())) {
        eprintln!("[worldgen] the stamp \"{}\" ({}) is not available: its scatter entries are left out, so the terrain differs from the config", r.name, r.sha);
    }
}

impl ScatterSet {
    /// Compiles the entries whose stamp is in the library and of the wanted kind (`first_index` numbers the entries, so two lists of one owner
    /// draw differently). `None` when nothing is left.
    pub fn new(seed: u64, owner: u64, first_index: u32, list: &[StampScatter], want: Want) -> Option<ScatterSet> {
        let entries: Vec<SetEntry> = list
            .iter()
            .enumerate()
            .filter_map(|(k, s)| {
                let Some(stamp) = lookup(&s.stamp.sha) else {
                    warn_dropped(&s.stamp);
                    return None;
                };
                let ok = match want {
                    Want::Height => stamp.kind() == StampKind::Height,
                    Want::Cave => stamp.kind() != StampKind::Height,
                };
                ok.then(|| SetEntry { s: s.clone(), stamp, index: first_index + k as u32 })
            })
            .collect();
        (!entries.is_empty()).then_some(ScatterSet { seed, owner, entries })
    }

    /// The farthest a stamp reaches from its centre (blocks), for margins.
    pub fn max_reach(&self) -> f64 {
        self.entries.iter().map(|e| e.stamp.half_extent() * e.s.scale[1] + e.s.falloff).fold(0.0, f64::max)
    }

    /// Terrain: the stamp heights in blocks at a grid of columns, written into `out` (index `i * sz + j`; the column's world position is
    /// `(ox + i * spacing, oz + j * spacing)`). `out` is overwritten. `mask` (0..1 per column) scales what a column gets.
    #[allow(clippy::too_many_arguments)]
    pub fn heights(&self, ox: f64, oz: f64, sx: usize, sz: usize, spacing: f64, mask: Option<&[f64]>, out: &mut [f64]) {
        out[..sx * sz].fill(0.0);
        if sx == 0 || sz == 0 {
            return;
        }
        let bounds = [ox, oz, ox + (sx - 1) as f64 * spacing, oz + (sz - 1) as f64 * spacing];
        for e in &self.entries {
            let reach = e.stamp.half_extent() * e.s.scale[1];
            for p in placements(self.seed, self.owner, e.index, &e.s, reach, bounds) {
                let r = e.stamp.half_extent() * p.scale;
                let (i_lo, i_hi) = (((p.x - r - ox) / spacing).ceil().max(0.0) as usize, (((p.x + r - ox) / spacing).floor() + 1.0).clamp(0.0, sx as f64) as usize);
                let (j_lo, j_hi) = (((p.z - r - oz) / spacing).ceil().max(0.0) as usize, (((p.z + r - oz) / spacing).floor() + 1.0).clamp(0.0, sz as f64) as usize);
                for i in i_lo..i_hi {
                    for j in j_lo..j_hi {
                        let (wx, wz) = (ox + i as f64 * spacing, oz + j as f64 * spacing);
                        let (u, v) = p.local(wx, wz);
                        let Some((h, edge)) = e.stamp.height_sample(u, v) else { continue };
                        let mut h = h * p.amp;
                        if e.s.falloff > 0.0 {
                            let t = (edge * p.scale / e.s.falloff).clamp(0.0, 1.0);
                            h *= t * t * (3.0 - 2.0 * t);
                        }
                        let c = i * sz + j;
                        if let Some(m) = mask {
                            h *= m[c].clamp(0.0, 1.0);
                        }
                        out[c] = match e.s.blend {
                            Blend::Add => out[c] + h,
                            Blend::Max => out[c].max(h),
                            Blend::Min => out[c].min(h),
                        };
                    }
                }
            }
        }
    }

    /// Caves: the stamps placed in the box `[x0, x1] x [z0, z1]` (blocks) between rows `min_y` and `max_y`.
    pub fn cave_placements(&self, min_y: i32, max_y: i32, bounds: [f64; 4]) -> Vec<CavePlacement<'_>> {
        let mut out = Vec::new();
        for e in &self.entries {
            let reach = e.stamp.half_extent() * e.s.scale[1];
            for p in placements(self.seed, self.owner, e.index, &e.s, reach, bounds) {
                let y = min_y as f64 + p.y_frac * (max_y - min_y) as f64;
                out.push(CavePlacement { stamp: &e.stamp, p, y, reach_xz: e.stamp.half_extent() * p.scale + 1.0, reach_y: e.stamp.half_height() * p.scale + 1.0 });
            }
        }
        out
    }
}

/// A heightfield stamp's mean absolute deviation, for thumbnails (blocks).
pub fn height_range(stamp: &Stamp) -> (f64, f64) {
    match &stamp.shape {
        Shape::Height { samples, unit, .. } => {
            let (lo, hi) = samples.iter().fold((i16::MAX, i16::MIN), |(a, b), &v| (a.min(v), b.max(v)));
            (lo as f64 / *unit as f64, hi as f64 / *unit as f64)
        }
        _ => (0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cone(side: usize) -> Stamp {
        let mut samples = vec![0i16; side * side];
        let m = (side - 1) as f64 / 2.0;
        for z in 0..side {
            for x in 0..side {
                let d = (((x as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() / m).min(1.0);
                samples[z * side + x] = ((1.0 - d) * 160.0) as i16;
            }
        }
        Stamp::new(Shape::Height { w: side, h: side, cell: 4, unit: 8, samples })
    }

    fn sphere(n: usize, r: f64) -> Stamp {
        let m = (n - 1) as f64 / 2.0;
        let mut sd = vec![0i8; n * n * n];
        for y in 0..n {
            for z in 0..n {
                for x in 0..n {
                    let d = ((x as f64 - m).powi(2) + (y as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() - r;
                    sd[(y * n + z) * n + x] = (d * 4.0).round().clamp(-127.0, 127.0) as i8;
                }
            }
        }
        Stamp::new(Shape::Volume { n, cell: 1, unit: 4, sd })
    }

    #[test]
    fn every_kind_round_trips_byte_identical() {
        let path = Stamp::new(Shape::Path { points: vec![PathPoint { x: -10.0, y: 0.0, z: 0.0, radius: 2.0 }, PathPoint { x: 0.0, y: 3.0, z: 4.0, radius: 3.0 }, PathPoint { x: 12.0, y: 0.0, z: -2.0, radius: 2.5 }] });
        for s in [cone(32), sphere(16, 5.0), path] {
            let bytes = s.encode();
            let back = Stamp::decode(&bytes).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.encode(), bytes);
            assert_eq!(back.sha(), s.sha());
            assert_eq!(register(&bytes).unwrap(), s.sha());
            assert_eq!(*raw(&s.sha()).unwrap(), bytes);
        }
    }

    #[test]
    fn bad_files_are_refused_not_crashed_on() {
        let good = cone(16).encode();
        for cut in [0, 3, 6, 11, good.len() - 1] {
            assert!(Stamp::decode(&good[..cut]).is_err(), "cut {cut}");
        }
        let mut bad = good.clone();
        bad[5] = 9;
        assert!(Stamp::decode(&bad).is_err());
        let mut bad = good.clone();
        bad[4] = 2;
        assert!(Stamp::decode(&bad).is_err());
        assert!(Stamp::decode(&vec![0u8; MAX_STAMP_BYTES + 1]).is_err());
    }

    fn entry(s: &Stamp) -> StampScatter {
        let sha = register(&s.encode()).unwrap();
        StampScatter { spacing: 128, chance: 1.0, ..StampScatter::new(StampRef { name: "t".into(), sha }) }
    }

    #[test]
    fn scatter_is_deterministic_and_independent_of_the_window() {
        let e = entry(&cone(32));
        let set = ScatterSet::new(42, 7, 0, std::slice::from_ref(&e), Want::Height).unwrap();
        // one big window and the same columns as 16 x 16 pieces agree exactly
        let mut big = vec![0.0; 128 * 128];
        set.heights(-256.0, -256.0, 128, 128, 4.0, None, &mut big);
        assert!(big.iter().any(|&v| v > 1.0), "something was placed");
        let mut again = vec![0.0; 128 * 128];
        set.heights(-256.0, -256.0, 128, 128, 4.0, None, &mut again);
        assert_eq!(big, again);
        for (ci, cj) in [(0usize, 0usize), (3, 5), (7, 7), (2, 6)] {
            let (ox, oz) = (-256.0 + ci as f64 * 64.0, -256.0 + cj as f64 * 64.0);
            let mut piece = vec![0.0; 16 * 16];
            set.heights(ox, oz, 16, 16, 4.0, None, &mut piece);
            for i in 0..16 {
                for j in 0..16 {
                    assert_eq!(piece[i * 16 + j], big[(ci * 16 + i) * 128 + cj * 16 + j], "piece {ci},{cj} at {i},{j}");
                }
            }
        }
        // another seed places differently
        let other = ScatterSet::new(43, 7, 0, std::slice::from_ref(&e), Want::Height).unwrap();
        let mut o = vec![0.0; 128 * 128];
        other.heights(-256.0, -256.0, 128, 128, 4.0, None, &mut o);
        assert_ne!(big, o);
    }

    #[test]
    fn a_stamp_lands_with_its_height_and_a_negative_amplitude_digs() {
        let c = cone(32);
        let mut e = entry(&c);
        e.rotation = Rotation::Fixed;
        e.spacing = 512;
        let set = ScatterSet::new(1, 1, 0, std::slice::from_ref(&e), Want::Height).unwrap();
        let ps = placements(1, 1, 0, &e, c.half_extent(), [0.0, 0.0, 0.0, 0.0]);
        assert!(!ps.is_empty(), "chance 1 places one per cell");
        let p = ps[0];
        let mut out = vec![0.0; 1];
        set.heights(p.x, p.z, 1, 1, 4.0, None, &mut out);
        // the centre of a cone of 160/8 = 20 blocks is about 20 (the centre lies between samples)
        assert!(out[0] > 17.0 && out[0] <= 20.0, "{}", out[0]);
        let mut crater = e.clone();
        crater.amplitude = [-1.0, -1.0];
        let set2 = ScatterSet::new(1, 1, 0, &[crater], Want::Height).unwrap();
        let mut out2 = vec![0.0; 1];
        set2.heights(p.x, p.z, 1, 1, 4.0, None, &mut out2);
        assert!((out[0] + out2[0]).abs() < 1e-9);
    }

    #[test]
    fn a_volume_is_negative_inside_and_a_path_is_a_tube() {
        let s = sphere(24, 6.0);
        assert!(s.sdf(0.0, 0.0, 0.0) < -5.0);
        assert!(s.sdf(9.0, 0.0, 0.0) > 2.0);
        assert_eq!(s.sdf(100.0, 0.0, 0.0), SD_FAR);
        let p = Stamp::new(Shape::Path { points: vec![PathPoint { x: -20.0, y: 0.0, z: 0.0, radius: 3.0 }, PathPoint { x: 20.0, y: 0.0, z: 0.0, radius: 3.0 }] });
        assert!((p.sdf(0.0, 0.0, 0.0) + 3.0).abs() < 1e-6);
        assert!((p.sdf(0.0, 5.0, 0.0) - 2.0).abs() < 1e-6);
        assert!(p.sdf(0.0, 0.0, 9.0) > 5.0);
    }

    #[test]
    fn cave_placements_are_pure_and_inside_the_rows() {
        let s = sphere(24, 6.0);
        let e = entry(&s);
        let set = ScatterSet::new(5, 9, 0, std::slice::from_ref(&e), Want::Cave).unwrap();
        let a = set.cave_placements(10, 50, [0.0, 0.0, 400.0, 400.0]);
        let b = set.cave_placements(10, 50, [0.0, 0.0, 400.0, 400.0]);
        assert!(!a.is_empty());
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.p, y.p);
            assert!(x.y >= 10.0 && x.y <= 50.0);
        }
        assert!(ScatterSet::new(5, 9, 0, std::slice::from_ref(&e), Want::Height).is_none(), "a cave stamp is not terrain");
    }

    #[test]
    fn scatter_problems_name_the_field() {
        let e = StampScatter { spacing: 10, chance: 2.0, scale: [3.0, 1.0], ..StampScatter::new(StampRef { name: "Bad Name".into(), sha: "x".into() }) };
        let paths: Vec<String> = e.problems().into_iter().map(|p| p.0).collect();
        for want in ["stamp.name", "stamp.sha", "spacing", "chance", "scale"] {
            assert!(paths.iter().any(|p| p == want), "{want} in {paths:?}");
        }
        assert!(StampScatter::new(StampRef { name: "ok".into(), sha: "a".repeat(64) }).problems().is_empty());
    }
}
