//! Custom features, the shape engine (World Studio feature builder; config types in `mc-worldgen-config/src/custom_features.rs`, placement in
//! `overworld/custom_features.rs`).
//!
//! Everything here is a pure function of the definition and a 64-bit seed, with no generator, no world and no `Random`:
//!
//! * [`candidates`] turns a lattice cell into the points (with their variant, sink, lift and shape seed) of a feature: SplitMix64 hashes of
//!   `(world seed, feature index, cell)`.
//! * [`build_grid`] grows one copy from a variant and a shape seed into a [`FeatureGrid`]: the primitives in order (add / carve), the block mixes
//!   rolled per block, then rotate / mirror, then erosion. The same seed always grows the same copy, so every chunk a feature touches sees the
//!   same blocks.
//! * [`grow_samples`] is the hook of the Studio's preview: N samples of a feature side by side in one small [`BlockGrid`].

use mc_worldgen_config::custom_features::{Axis, CustomFeature, MixEntry, PrimKind, PrimMode, Primitive, Replace, Spread, FEATURE_HALF, FEATURE_Y_CELLS, FEATURE_Y_MIN};

const SALT: u64 = 0xFEA7_0B01_D3A5_0001;
/// Cells along x and z of a grid (-12..=12) and along y.
pub const GX: usize = (FEATURE_HALF * 2 + 1) as usize;
pub const GY: usize = FEATURE_Y_CELLS as usize;

pub fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub fn u01(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// A hash of three block coordinates and a seed.
fn pos_hash(seed: u64, x: i32, y: i32, z: i32) -> u64 {
    mix64(mix64(mix64(seed ^ x as u32 as u64) ^ (y as u32 as u64).wrapping_mul(0x9E37_79B1)) ^ (z as u32 as u64).wrapping_mul(0x85EB_CA77))
}

/// Smooth 3D value noise in -1..1.
fn vnoise(seed: u64, x: f64, y: f64, z: f64) -> f64 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (sx, sy, sz) = (s(fx), s(fy), s(fz));
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let v = |dx: i32, dy: i32, dz: i32| u01(pos_hash(seed, ix + dx, iy + dy, iz + dz)) * 2.0 - 1.0;
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let c00 = lerp(v(0, 0, 0), v(1, 0, 0), sx);
    let c10 = lerp(v(0, 1, 0), v(1, 1, 0), sx);
    let c01 = lerp(v(0, 0, 1), v(1, 0, 1), sx);
    let c11 = lerp(v(0, 1, 1), v(1, 1, 1), sx);
    lerp(lerp(c00, c10, sy), lerp(c01, c11, sy), sz)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the grid of one copy

/// One built copy: the blocks of a `GX x GY x GX` box round the anchor. A cell is `block << 8 | meta`; 0 = empty. x and z run -12..=12, y runs
/// `FEATURE_Y_MIN..FEATURE_Y_MIN + 24` (y 0 is the first layer above the ground).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureGrid {
    cells: Vec<u16>,
}

impl FeatureGrid {
    pub fn empty() -> Self {
        Self { cells: vec![0; GX * GY * GX] }
    }

    fn idx(x: i32, y: i32, z: i32) -> Option<usize> {
        let (ix, iy, iz) = (x + FEATURE_HALF, y - FEATURE_Y_MIN, z + FEATURE_HALF);
        if (0..GX as i32).contains(&ix) && (0..GY as i32).contains(&iy) && (0..GX as i32).contains(&iz) {
            Some((iy as usize * GX + iz as usize) * GX + ix as usize)
        } else {
            None
        }
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        Self::idx(x, y, z).map_or(0, |i| self.cells[i])
    }

    fn set(&mut self, x: i32, y: i32, z: i32, v: u16) {
        if let Some(i) = Self::idx(x, y, z) {
            self.cells[i] = v;
        }
    }

    /// The number of filled cells.
    pub fn count(&self) -> usize {
        self.cells.iter().filter(|&&c| c != 0).count()
    }

    /// Every filled cell as `(x, y, z, block, meta)`.
    pub fn blocks(&self) -> impl Iterator<Item = (i32, i32, i32, u8, u8)> + '_ {
        self.cells.iter().enumerate().filter(|(_, &c)| c != 0).map(|(i, &c)| {
            let (x, rest) = ((i % GX) as i32 - FEATURE_HALF, i / GX);
            let (z, y) = ((rest % GX) as i32 - FEATURE_HALF, (rest / GX) as i32 + FEATURE_Y_MIN);
            (x, y, z, (c >> 8) as u8, (c & 255) as u8)
        })
    }
}

/// Whether a block is a log whose meta carries an orientation (oak..jungle logs, acacia / dark oak logs).
fn is_log(block: u8) -> bool {
    block == 17 || block == 162
}

fn axis_meta(a: Axis) -> u8 {
    match a {
        Axis::X => 4,
        Axis::Z => 8,
        Axis::Y => 0,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building

/// A tiny deterministic stream of uniform numbers.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> f64 {
        self.0 = mix64(self.0);
        u01(self.0)
    }

    fn range(&mut self, r: [f32; 2]) -> f64 {
        let u = self.next();
        r[0] as f64 + (r[1] - r[0]) as f64 * u
    }
}

/// The weighted pick of a mix by a uniform number in 0..1.
fn pick_mix(mix: &[MixEntry], u: f64) -> (u8, u8) {
    let total: f64 = mix.iter().map(|m| m.weight.max(0.0) as f64).sum();
    if total <= 0.0 {
        return mix.first().map_or((0, 0), state);
    }
    let mut t = u * total;
    for m in mix {
        let w = m.weight.max(0.0) as f64;
        if t < w {
            return state(m);
        }
        t -= w;
    }
    mix.last().map_or((0, 0), state)
}

/// The block and metadata a mix entry writes. Leaves (18, 161) carry the no-decay bit (4): a feature's leaf blob (a bush) has no log
/// within 4 blocks and would otherwise vanish when a neighbour updates.
fn state(m: &MixEntry) -> (u8, u8) {
    let b = m.block.clamp(0, 255) as u8;
    let meta = m.meta & 15;
    (b, if matches!(b, 18 | 161) { meta | 4 } else { meta })
}

/// One primitive with its numbers drawn for a copy.
struct Drawn {
    c: [f64; 3],
    half: [f64; 3],
    cos: f64,
    sin: f64,
    /// The axis in the frame after the yaw (a quarter turn swaps x and z).
    axis: Axis,
    noise: f64,
    noise_seed: u64,
    mix_seed: u64,
}

fn draw(p: &Primitive, seed: u64, scale: f64) -> Option<Drawn> {
    let mut s = Stream(seed);
    if s.next() >= p.chance as f64 {
        return None;
    }
    let size = [s.range(p.size[0]) * scale, s.range(p.size[1]) * scale, s.range(p.size[2]) * scale];
    let c = [s.range(p.offset[0]) * scale, s.range(p.offset[1]) * scale, s.range(p.offset[2]) * scale];
    let yaw = s.range(p.yaw);
    let noise_seed = mix64(s.0 ^ 0x4015E);
    let mix_seed = mix64(s.0 ^ 0x31A7);
    let a = yaw.to_radians();
    let quarter = (yaw / 90.0).round() as i64;
    let axis = match (p.axis, quarter.rem_euclid(2)) {
        (Axis::X, 1) => Axis::Z,
        (Axis::Z, 1) => Axis::X,
        (a, _) => a,
    };
    let noise = if p.kind == PrimKind::Blob { (p.noise as f64).max(0.35) } else { p.noise as f64 };
    Some(Drawn {
        c,
        half: [(size[0] * 0.5).max(0.5), (size[1] * 0.5).max(0.5), (size[2] * 0.5).max(0.5)],
        cos: mc_jvm::det_math::cos(a),
        sin: mc_jvm::det_math::sin(a),
        axis,
        noise,
        noise_seed,
        mix_seed,
    })
}

/// Whether the voxel `(x, y, z)` lies in the primitive.
fn inside(p: &Primitive, d: &Drawn, x: i32, y: i32, z: i32) -> bool {
    let (dx, dy, dz) = (x as f64 - d.c[0], y as f64 - d.c[1], z as f64 - d.c[2]);
    // into the primitive's own frame (turned by -yaw about its centre)
    let (lx, lz) = (dx * d.cos + dz * d.sin, -dx * d.sin + dz * d.cos);
    let n = |scale: f64| if d.noise > 0.0 { d.noise * vnoise(d.noise_seed, x as f64 / scale, y as f64 / scale, z as f64 / scale) } else { 0.0 };
    let (u, v, w) = (lx / d.half[0], dy / d.half[1], lz / d.half[2]);
    match p.kind {
        PrimKind::Sphere => {
            let lim = 1.0 + n(3.0);
            (u * u + v * v + w * w).sqrt() < lim
        }
        PrimKind::Blob => {
            let lim = 1.0 + n(2.5) + 0.5 * d.noise * vnoise(d.noise_seed ^ 0xB10B, x as f64 / 1.3, y as f64 / 1.3, z as f64 / 1.3);
            (u * u + v * v + w * w).sqrt() < lim
        }
        PrimKind::Cuboid => {
            let lim = 1.0 + n(3.0);
            u.abs().max(v.abs()).max(w.abs()) < lim
        }
        PrimKind::Cylinder | PrimKind::Cone => {
            // `t` along the axis, `a` and `b` across it, all normalised to the half sizes
            let (t, a, b) = match p.axis {
                Axis::X => (u, v, w),
                Axis::Y => (v, u, w),
                Axis::Z => (w, u, v),
            };
            let nn = n(3.0);
            let r = (a * a + b * b).sqrt();
            if p.kind == PrimKind::Cylinder {
                t.abs() < 1.0 && r < 1.0 + nn
            } else {
                let t = if p.flip { -t } else { t };
                t.abs() < 1.0 && r < (1.0 - t) * 0.5 + nn * 0.5
            }
        }
        PrimKind::Line => {
            let (t, a, b) = match p.axis {
                Axis::X => (lx, dy, lz),
                Axis::Y => (dy, lx, lz),
                Axis::Z => (lz, lx, dy),
            };
            let len = match p.axis {
                Axis::X => d.half[0],
                Axis::Y => d.half[1],
                Axis::Z => d.half[2],
            };
            t.abs() <= len + 0.01 && a.abs() < 0.5 && b.abs() < 0.5
        }
        PrimKind::Torus => {
            // `t` along the axis in blocks (the tube's half thickness is the half size along it), `a` and `b` across it normalised to the
            // outer half sizes: the tube's centre line is the ellipse at `1 - tube / big` of the outer one
            let (t, a, b, tube, big) = match p.axis {
                Axis::X => (lx, v, w, d.half[0], (d.half[1] + d.half[2]) * 0.5),
                Axis::Y => (dy, u, w, d.half[1], (d.half[0] + d.half[2]) * 0.5),
                Axis::Z => (lz, u, v, d.half[2], (d.half[0] + d.half[1]) * 0.5),
            };
            let tube = tube.min(big * 0.5);
            let dr = ((a * a + b * b).sqrt() - (1.0 - tube / big)) * big;
            (dr * dr + t * t).sqrt() < tube * (1.0 + n(3.0))
        }
    }
}

/// Grows one copy. `variant` indexes `f.variants`; `seed` makes every number of the copy.
pub fn build_grid(f: &CustomFeature, variant: usize, seed: u64) -> FeatureGrid {
    let mut grid = FeatureGrid::empty();
    let Some(v) = f.variants.get(variant) else { return grid };
    let mut s = Stream(mix64(seed ^ SALT));
    let (rot_u, mir_u, scale_u) = (s.next(), s.next(), s.next());
    let scale = f.variation.scale[0] as f64 + (f.variation.scale[1] - f.variation.scale[0]) as f64 * scale_u;
    // with a top layer somewhere: which primitive (index + 1) wrote each cell, carried through the turn and the mirror
    let caps = v.primitives.iter().any(|p| !p.top.is_empty());
    let mut owner: Vec<u8> = if caps { vec![0; GX * GY * GX] } else { Vec::new() };
    for (pi, p) in v.primitives.iter().enumerate() {
        let Some(d) = draw(p, mix64(seed ^ SALT ^ (pi as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)), scale) else { continue };
        // the box the primitive can fill
        let r = 0.5 * ((d.half[0] * 2.0).powi(2) + (d.half[1] * 2.0).powi(2) + (d.half[2] * 2.0).powi(2)).sqrt() * (1.0 + d.noise * 1.6) + 2.0;
        let (x0, x1) = (((d.c[0] - r).floor() as i32).max(-FEATURE_HALF), ((d.c[0] + r).ceil() as i32).min(FEATURE_HALF));
        let (y0, y1) = (((d.c[1] - r).floor() as i32).max(FEATURE_Y_MIN), ((d.c[1] + r).ceil() as i32).min(FEATURE_Y_MIN + FEATURE_Y_CELLS - 1));
        let (z0, z1) = (((d.c[2] - r).floor() as i32).max(-FEATURE_HALF), ((d.c[2] + r).ceil() as i32).min(FEATURE_HALF));
        let oriented = matches!(p.kind, PrimKind::Line | PrimKind::Cylinder);
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if !inside(p, &d, x, y, z) {
                        continue;
                    }
                    match p.mode {
                        PrimMode::Carve => grid.set(x, y, z, 0),
                        PrimMode::Add => {
                            let (b, mut m) = pick_mix(&p.material, u01(pos_hash(d.mix_seed, x, y, z)));
                            if b == 0 {
                                continue;
                            }
                            if oriented && is_log(b) {
                                m = (m & 3) | axis_meta(d.axis);
                            }
                            grid.set(x, y, z, (b as u16) << 8 | m as u16);
                            if caps {
                                if let Some(i) = FeatureGrid::idx(x, y, z) {
                                    owner[i] = pi as u8 + 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // rotate (quarter turns about the vertical axis) and mirror (x)
    let rot = if f.variation.rotate { (rot_u * 4.0) as u32 & 3 } else { 0 };
    let mirror = f.variation.mirror && mir_u >= 0.5;
    if rot != 0 || mirror {
        let mut out = FeatureGrid::empty();
        let mut owner_out: Vec<u8> = vec![0; owner.len()];
        for (sx, y, sz, b, m) in grid.blocks() {
            let (mut x, mut z) = (sx, sz);
            if mirror {
                x = -x;
            }
            for _ in 0..rot {
                (x, z) = (-z, x);
            }
            let mut m = m;
            if rot & 1 == 1 && is_log(b) {
                m = match m & 12 {
                    4 => (m & 3) | 8,
                    8 => (m & 3) | 4,
                    _ => m,
                };
            }
            out.set(x, y, z, (b as u16) << 8 | m as u16);
            if caps {
                if let (Some(from), Some(to)) = (FeatureGrid::idx(sx, y, sz), FeatureGrid::idx(x, y, z)) {
                    owner_out[to] = owner[from];
                }
            }
        }
        grid = out;
        owner = owner_out;
    }
    // erosion: a block with an air neighbour (outside the box counts as air) is dropped with the chance, judged on the grid before erosion
    if f.variation.erosion > 0.0 {
        let eros = f.variation.erosion as f64;
        let eseed = mix64(seed ^ SALT ^ 0xE205);
        let before = grid.clone();
        for (x, y, z, _, _) in before.blocks() {
            let open = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|&(dx, dy, dz)| before.get(x + dx, y + dy, z + dz) == 0);
            if open && u01(pos_hash(eseed, x, y, z)) < eros {
                grid.set(x, y, z, 0);
            }
        }
    }
    // the top layers: a block with nothing over it in the finished copy (the top of the box counts as open) takes its primitive's `top` mix
    if caps {
        let cseed = mix64(seed ^ SALT ^ 0xCA95);
        let done = grid.clone();
        for (x, y, z, _, _) in done.blocks() {
            let Some(i) = FeatureGrid::idx(x, y, z) else { continue };
            let Some(p) = owner[i].checked_sub(1).and_then(|k| v.primitives.get(k as usize)) else { continue };
            if p.top.is_empty() || done.get(x, y + 1, z) != 0 {
                continue;
            }
            let (b, m) = pick_mix(&p.top, u01(pos_hash(cseed, x, y, z)));
            if b != 0 {
                grid.set(x, y, z, (b as u16) << 8 | m as u16);
            }
        }
    }
    grid
}

// ---------------------------------------------------------------------------------------------------------------------------------
// points

/// One point of a feature, made by its lattice cell alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub wx: i32,
    pub wz: i32,
    pub variant: usize,
    /// The seed of the copy's shape.
    pub seed: u64,
    /// Blocks the anchor sinks (a draw from `placement.sink`).
    pub sink: i32,
    /// Blocks above the ground of a floating copy.
    pub lift: i32,
    /// A uniform number for choosing among the caves of a column.
    pub pick: f64,
}

fn cell_hash(seed: u64, fi: usize, ix: i32, iz: i32) -> u64 {
    mix64(mix64(mix64(seed ^ SALT ^ mix64(fi as u64 + 1)).wrapping_add(ix as u32 as u64)).wrapping_add((iz as u32 as u64) << 1 | 1))
}

/// The variant a uniform number picks by weight.
pub fn pick_variant(f: &CustomFeature, u: f64) -> usize {
    let total = f.total_weight() as f64;
    if total <= 0.0 || f.variants.is_empty() {
        return 0;
    }
    let mut t = u * total;
    for (i, v) in f.variants.iter().enumerate() {
        let w = v.weight.max(0.0) as f64;
        if t < w {
            return i;
        }
        t -= w;
    }
    f.variants.len() - 1
}

fn irange(s: &mut Stream, r: [i32; 2]) -> i32 {
    let span = (r[1] - r[0] + 1).max(1) as f64;
    r[0] + (s.next() * span) as i32
}

/// The points of cell `(ix, iz)` of feature `fi` (cluster members included). Positions are snapped to the 4-block grid, the grid of the density
/// the ground is read from. A pure function of the world seed.
pub fn candidates(f: &CustomFeature, fi: usize, seed: u64, ix: i32, iz: i32) -> Vec<Candidate> {
    let pl = &f.placement;
    let cell = pl.cell() as i64;
    let h0 = cell_hash(seed, fi, ix, iz);
    if u01(h0) >= pl.chance as f64 || f.variants.is_empty() {
        return Vec::new();
    }
    let mut s = Stream(h0);
    let points = match pl.spread {
        Spread::Lattice => 1,
        Spread::PerChunk => irange(&mut s, [pl.count[0] as i32, pl.count[1] as i32]),
    };
    let mut out = Vec::new();
    for _ in 0..points {
        let px = ix as i64 * cell + (s.next() * cell as f64) as i64;
        let pz = iz as i64 * cell + (s.next() * cell as f64) as i64;
        let members = match &pl.cluster {
            Some(c) => irange(&mut s, [c.count[0] as i32, c.count[1] as i32]).max(1),
            None => 1,
        };
        for _ in 0..members {
            let (mut dx, mut dz) = (0.0, 0.0);
            if let Some(c) = &pl.cluster {
                let a = s.next() * std::f64::consts::TAU;
                let r = c.radius as f64 * s.next().sqrt();
                dx = mc_jvm::det_math::cos(a) * r;
                dz = mc_jvm::det_math::sin(a) * r;
            }
            let wx = ((px as f64 + dx).round() as i64 as i32) & !3;
            let wz = ((pz as f64 + dz).round() as i64 as i32) & !3;
            let variant = pick_variant(f, s.next());
            let sink = irange(&mut s, pl.sink);
            let lift = irange(&mut s, pl.height);
            let pick = s.next();
            out.push(Candidate { wx, wz, variant, seed: mix64(s.0 ^ 0xFEA7), sink, lift, pick });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the preview hook

/// A small block grid for a preview: `cells[(y * d + z) * w + x]`, each `block << 8 | meta`, 0 = empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockGrid {
    pub w: usize,
    pub h: usize,
    pub d: usize,
    pub cells: Vec<u16>,
}

impl BlockGrid {
    pub fn get(&self, x: usize, y: usize, z: usize) -> u16 {
        if x < self.w && y < self.h && z < self.d {
            self.cells[(y * self.d + z) * self.w + x]
        } else {
            0
        }
    }
}

/// Whether a copy may overwrite the block `b` under the rule `rule` (the generator's paint and the Studio's preview).
pub fn writable(b: u8, rule: Replace) -> bool {
    let soft = matches!(b, 0 | 6 | 8 | 9 | 31 | 32 | 37 | 38 | 39 | 40 | 83 | 106);
    match rule {
        Replace::Soft => soft,
        Replace::Ground => soft || matches!(b, 1 | 2 | 3 | 12 | 13 | 14 | 15 | 16 | 21 | 24 | 56 | 73 | 78 | 79 | 80 | 82 | 110 | 159 | 172),
        Replace::Anything => b != 7,
    }
}

/// One sample copy of the preview: its grid and its own draws of the sink and the lift (floating height).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub grid: FeatureGrid,
    pub sink: i32,
    pub lift: i32,
}

/// Sample `k` of a feature for the preview seed `world_seed` (the copy `grow_samples` puts in slot `k`).
pub fn sample(f: &CustomFeature, world_seed: u64, k: usize) -> Sample {
    let h0 = mix64(world_seed ^ SALT ^ (k as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407));
    let variant = pick_variant(f, u01(h0));
    let grid = build_grid(f, variant, mix64(h0));
    let mut s = Stream(mix64(h0 ^ 0x5A3B_1E0F));
    let sink = irange(&mut s, f.placement.sink);
    let lift = irange(&mut s, f.placement.height);
    Sample { grid, sink, lift }
}

/// The preview hook: grows `n` samples of a feature (different seeds, so different copies) side by side along x with a gap of 2, ground at row
/// `FEATURE_HALF`... y 0 of the grid is the layer `FEATURE_Y_MIN` of a copy. The Studio's 3D preview (`world-studio/src/feature_preview.rs`)
/// places the [`sample`]s one by one instead (with their sink and lift, on the ground of the placement).
pub fn grow_samples(f: &CustomFeature, world_seed: u64, n: usize) -> BlockGrid {
    let n = n.max(1);
    let gap = 2usize;
    let (w, h, d) = (n * GX + (n - 1) * gap, GY, GX);
    let mut cells = vec![0u16; w * h * d];
    for k in 0..n {
        let grid = sample(f, world_seed, k).grid;
        for (x, y, z, b, m) in grid.blocks() {
            let (ix, iy, iz) = (k * (GX + gap) + (x + FEATURE_HALF) as usize, (y - FEATURE_Y_MIN) as usize, (z + FEATURE_HALF) as usize);
            cells[(iy * d + iz) * w + ix] = (b as u16) << 8 | m as u16;
        }
    }
    BlockGrid { w, h, d, cells }
}

#[cfg(test)]
#[path = "custom_feature_tests.rs"]
mod tests;
