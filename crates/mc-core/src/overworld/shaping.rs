//! The shaping toolkit of custom biomes (world gen project, WG-F2): extra density terms, the wide biome blend kernel and surface rules.
//!
//! Everything here is built from the optional `shaping` / `surface_rules` of the config's custom biomes. A generator whose config has none of
//! them holds `None` for both ([`Shaping::new`], [`RuleSet::new`]) and runs the vanilla code unchanged; a column that no shaped biome or wide
//! kernel reaches is computed by the vanilla expressions, operation for operation.
//!
//! * **Wide blend kernel.** The terrain height of a column is a weighted mean of the biomes round it (vanilla: 5x5 noise-biome cells, +-8
//!   blocks). A biome with a `blend_radius` brings a kernel of that many cells instead: every pair (column biome, neighbour biome) uses the
//!   wider of their two radii, so both sides of an edge see each other over the same distance and the ground rises over about twice the
//!   radius instead of a wall. The kernel is a smooth bump of the same total weight as the vanilla one, separable (`P(dx) * P(dz)`).
//! * **Terms.** Each shaped biome has a share in a column (its part of the blend weights); its terms move the column's centre height and
//!   variation, damp its noise, in proportion to the share, so a term changes terrain only where its biome is.
//! * **Surface rules** are read by `build_surfaces_ext`; they draw nothing from the generator `Random`.

use super::Column;
use crate::gen_config::GenConfig;
use crate::noise::PerlinNoise;
use mc_jvm::JavaRandom;
use super::graph_terrain::{ColumnCtx, GraphOut, TerrainGraph};
use super::surface2::{altitude_chance, altitude_ok, column_unit, dist_ok, DistanceFields, Pick};
use crate::biome_source::BiomeSource;
use mc_worldgen_config::{BiomeShaping, CurveInput, DistRange, DistanceTarget, HeightCurve, SurfaceRule, MAX_SHAPED_BIOMES};

/// Normalised noise = `sum / (2^octaves - 1) * NOISE_GAIN`, clamped to -1..1 (a single `ImprovedNoise` has a standard deviation of about 0.3).
const NOISE_GAIN: f64 = 2.2;
/// How many blocks above its centre the crests of a column with height variation 1 reach (measured: a biome of variation 0.64 peaks about 19
/// blocks over its mean). `peak_height` raises the centre and the variation of a column until its crests are at the wanted y.
pub(super) const PEAK_REACH: f64 = 30.0;
/// The share of the missing height `peak_height` fills by lifting the biome (the rest is more variation).
pub(super) const PEAK_LIFT: f64 = 0.7;
/// Cells (4 blocks) of the vanilla kernel's radius.
pub(super) const VANILLA_RADIUS: i32 = 2;
/// The widest kernel, in cells (64 blocks).
const MAX_RADIUS: usize = 16;
const NONE: u8 = 255;

/// A fractal noise over the ground plane with its own seed.
pub(super) struct Octaves {
    noise: PerlinNoise,
    /// Frequency of the finest octave per block.
    freq0: f64,
    inv_norm: f64,
    /// WG-PRESETS-C: the domain warp, when the noise has one.
    warp: Option<Box<Warp>>,
}

/// A domain warp (WG-PRESETS-C): the sampling position of a noise is pushed by `amount` blocks times two noises of their own (the same
/// wavelength as the warped noise, two octaves), so ridges bend and valleys meander instead of running in the straight lanes of plain fractal noise.
/// A pure function of the world position: a column warps the same whichever chunk makes it.
struct Warp {
    amount: f64,
    a: Octaves,
    b: Octaves,
}

impl Octaves {
    pub(super) fn new(seed: i64, salt: i64, wavelength: f32, octaves: i32) -> Self {
        let random = JavaRandom::new(seed ^ salt.wrapping_mul(0x1F3D_5B79_A7C3_E1D5));
        let o = octaves.clamp(1, 6) as usize;
        Self { noise: PerlinNoise::new(&random, o), freq0: 2f64.powi(o as i32 - 1) / wavelength.max(1.0) as f64, inv_norm: NOISE_GAIN / ((1u32 << o) - 1) as f64, warp: None }
    }

    /// The same noise with its sampling position warped by `amount` blocks (0 = none); the two warp noises are seeded from `salt` with offsets of
    /// their own, so they are neither this noise nor each other.
    pub(super) fn warped(mut self, seed: i64, salt: i64, wavelength: f32, amount: f64) -> Self {
        self.warp = (amount > 0.0).then(|| {
            let a = Octaves::new(seed, salt ^ 0x5bd1_e995_7f4a_7c15, wavelength, 2);
            let b = Octaves::new(seed, salt ^ 0x27d4_eb2f_1656_67c5, wavelength, 2);
            Box::new(Warp { amount, a, b })
        });
        self
    }

    /// `sx * sz` samples at `(x + i) * spacing` blocks, `(z + j) * spacing` blocks (index `i * sz + j`), about -1..1.
    pub(super) fn grid(&self, x: i32, z: i32, sx: i32, sz: i32, spacing: f64) -> Vec<f64> {
        let s = self.freq0 * spacing;
        let mut v = match &self.warp {
            None => self.noise.get_region_2d(None, x, z, sx, sz, s, s, 0.5),
            Some(w) => {
                let (wa, wb) = (w.a.grid(x, z, sx, sz, spacing), w.b.grid(x, z, sx, sz, spacing));
                let mut v = vec![0.0; (sx * sz) as usize];
                for (k, e) in v.iter_mut().enumerate() {
                    let (i, j) = ((k / sz as usize) as f64, (k % sz as usize) as f64);
                    let px = (x as f64 + i) * spacing + w.amount * wa[k];
                    let pz = (z as f64 + j) * spacing + w.amount * wb[k];
                    // (the lattice sample is at index * freq0 * spacing: a block position is index * spacing, so the per-block scale is freq0)
                    *e = self.noise.sample_2d(px, pz, self.freq0);
                }
                v
            }
        };
        for e in &mut v {
            *e = (*e * self.inv_norm).clamp(-1.0, 1.0);
        }
        v
    }
}

pub(super) fn salt(id: i32, term: i64) -> i64 {
    (id as i64 + 1) * 1_000_003 + term * 7919
}

struct ShapedBiome {
    /// The biome id (the interior rise only lifts the columns whose own noise biome this is).
    id: usize,
    p: BiomeShaping,
    /// The summit noise of the interior rise (WG-INTERIOR).
    summit: Option<Octaves>,
    ridged: Option<Octaves>,
    billow: Option<Octaves>,
    curve: Option<Octaves>,
    cliff: Option<Octaves>,
    has_terms: bool,
    /// The node graph that shapes this biome instead of the classic terms (WG-T2).
    graph: Option<TerrainGraph>,
    /// The y height curve (classic) or the graph's y warp.
    ycurve: Option<HeightCurve>,
    /// WG-T3: the sculpted stamps scattered over this biome's ground (added to the height offset after the terms or the graph).
    stamps: Option<mc_worldgen_config::stamps::ScatterSet>,
}

/// The kernel of a radius: a bump `P(d / (r + 1))` per axis, scaled so that all its cells weigh as much as the vanilla 25.
struct WideKernel {
    prof: [f32; MAX_RADIUS + 1],
    norm: f32,
}

impl WideKernel {
    fn new(r: usize, vanilla_total: f32) -> Self {
        let mut prof = [0f32; MAX_RADIUS + 1];
        for (d, p) in prof.iter_mut().enumerate().take(r + 1) {
            let t = d as f32 / (r + 1) as f32;
            // (1 - smoothstep(t)): flat at the centre and at the edge
            *p = (1.0 - t) * (1.0 - t) * (1.0 + 2.0 * t);
        }
        let mut sum = 0f32;
        for dx in -(r as i32)..=r as i32 {
            for dz in -(r as i32)..=r as i32 {
                sum += prof[dx.unsigned_abs() as usize] * prof[dz.unsigned_abs() as usize];
            }
        }
        Self { prof, norm: vanilla_total / sum }
    }
}

/// Summed-area tables over a grid of noise-biome ids: how many wide-kernel cells, and how many neighbouring pairs of different ids, a window holds.
pub(super) struct Sat {
    w: i32,
    wide: Vec<u16>,
    hdiff: Vec<u16>,
    vdiff: Vec<u16>,
}

impl Sat {
    fn table(w: i32, h: i32, f: impl Fn(i32, i32) -> bool) -> Vec<u16> {
        let sw = (w + 1) as usize;
        let mut t = vec![0u16; sw * (h + 1) as usize];
        for z in 0..h {
            let mut row = 0u16;
            for x in 0..w {
                row += f(x, z) as u16;
                t[(x as usize + 1) + (z as usize + 1) * sw] = t[(x as usize + 1) + z as usize * sw] + row;
            }
        }
        t
    }

    fn sum(&self, t: &[u16], x0: i32, z0: i32, x1: i32, z1: i32) -> u32 {
        if x1 < x0 || z1 < z0 {
            return 0;
        }
        let sw = (self.w + 1) as usize;
        let at = |x: i32, z: i32| t[x as usize + z as usize * sw] as i64;
        (at(x1 + 1, z1 + 1) - at(x0, z1 + 1) - at(x1 + 1, z0) + at(x0, z0)) as u32
    }
}

/// The per-generator state of the shaping toolkit.
pub(super) struct Shaping {
    slot_of: [u8; 256],
    biomes: Vec<ShapedBiome>,
    base: [f32; 256],
    var: [f32; 256],
    /// `1 / (base + height_weight_offset)`.
    inv_h: [f32; 256],
    /// Kernel radius per biome id, in cells (2 = the vanilla kernel).
    rad: [u8; 256],
    /// Margin of the noise-biome grid a chunk needs round its 5 x 5 columns: the widest kernel (2 without wide biomes).
    pub(super) margin: i32,
    any_wide: bool,
    /// Some biome has terms (not only a blend radius).
    pub(super) any_terms: bool,
    y_curves: Vec<usize>,
    wide: Vec<Option<WideKernel>>,
    sea: f64,
}

/// The extra numbers of the shaped columns, per column of the grid (index `i * sz + j`).
pub(super) type Shares = [f32; MAX_SHAPED_BIOMES];

impl Shaping {
    /// `None` unless a custom biome shapes terrain or brings a wide kernel.
    pub(super) fn new(cfg: &GenConfig, seed: i64, source: &crate::biome_source::BiomeSource, weights: &[f32; 25]) -> Option<Self> {
        let used: Vec<_> = cfg
            .band_biomes
            .iter()
            .filter(|b| b.graph.is_some() || b.has_layers() || !b.stamps.is_empty() || b.shaping.as_ref().is_some_and(|s| s.has_terms() || s.blend_radius.is_some_and(|r| r > 8)))
            .take(MAX_SHAPED_BIOMES)
            .collect();
        if used.is_empty() {
            return None;
        }
        let mut s = Self {
            slot_of: [NONE; 256],
            biomes: Vec::new(),
            base: [0.1; 256],
            var: [0.3; 256],
            inv_h: [0.0; 256],
            rad: [VANILLA_RADIUS as u8; 256],
            margin: VANILLA_RADIUS,
            any_wide: false,
            any_terms: false,
            y_curves: Vec::new(),
            wide: (0..=MAX_RADIUS).map(|_| None).collect(),
            sea: cfg.terrain.sea_level as f64,
        };
        for id in 0..255 {
            let b = source.biome(id);
            s.base[id as usize] = b.base_height;
            s.var[id as usize] = b.height_variation;
            s.inv_h[id as usize] = 1.0 / (b.base_height + cfg.terrain.height_weight_offset);
        }
        let total: f32 = weights.iter().sum();
        for b in used {
            let id = b.id.clamp(0, 254) as usize;
            let no_shaping = BiomeShaping::default();
            let sh = b.shaping.as_ref().unwrap_or(&no_shaping);
            let graph = b.terrain_graph().and_then(|g| TerrainGraph::new(&g, b.id, seed));
            let slot = s.biomes.len();
            s.slot_of[id] = slot as u8;
            let oct = |t: &mc_worldgen_config::NoiseTerm, term: i64| Octaves::new(seed, salt(b.id, term), t.scale, t.octaves);
            let curve = sh.height_curve.as_ref().filter(|c| c.input == CurveInput::Noise).map(|c| Octaves::new(seed, salt(b.id, 3), c.scale, c.octaves));
            let ycurve = sh.height_curve.as_ref().filter(|c| c.input == CurveInput::Y).cloned().or_else(|| graph.as_ref().and_then(|g| g.y_curve.clone()));
            if ycurve.is_some() {
                s.y_curves.push(slot);
            }
            let stamps = mc_worldgen_config::stamps::ScatterSet::new(seed as u64, b.id as u64, 0, &b.stamps, mc_worldgen_config::stamps::Want::Height);
            let has_terms = sh.has_terms() || graph.is_some() || stamps.is_some();
            s.any_terms |= has_terms;
            if let Some(r) = sh.blend_radius.filter(|&r| r > 8) {
                let cells = ((r + 3) / 4).clamp(VANILLA_RADIUS + 1, MAX_RADIUS as i32);
                s.rad[id] = cells as u8;
                s.margin = s.margin.max(cells);
                s.any_wide = true;
                if s.wide[cells as usize].is_none() {
                    s.wide[cells as usize] = Some(WideKernel::new(cells as usize, total));
                }
            }
            let summit = sh.interior_rise.as_ref().and_then(|r| r.summit.as_ref()).map(|t| Octaves::new(seed, salt(b.id, 5), t.scale, t.octaves));
            s.biomes.push(ShapedBiome { id, summit, graph, ycurve, has_terms, stamps, cliff: sh.cliffs.as_ref().map(|k| Octaves::new(seed, salt(b.id, 4), k.scale, 2)), ridged: sh.ridged.as_ref().map(|t| oct(t, 1)), billow: sh.billow.as_ref().map(|t| oct(t, 2)), curve, p: sh.clone() });
        }
        Some(s)
    }

    /// The tables for a grid of ids `w * h` (row-major by z), if the config has a wide kernel.
    pub(super) fn sat(&self, ids: &[i32], w: i32, h: i32) -> Option<Sat> {
        if !self.any_wide {
            return None;
        }
        let id = |x: i32, z: i32| ids[(x + z * w) as usize];
        Some(Sat {
            w,
            wide: Sat::table(w, h, |x, z| self.rad[id(x, z).clamp(0, 255) as usize] as i32 > VANILLA_RADIUS),
            hdiff: Sat::table(w, h, |x, z| x + 1 < w && id(x, z) != id(x + 1, z)),
            vdiff: Sat::table(w, h, |x, z| z + 1 < h && id(x, z) != id(x, z + 1)),
        })
    }

    /// The weighted sums of a column (grid column `(i, j)` of a `stride`-wide id grid with `margin` cells round the columns): `(variation,
    /// height, total)` before the division by the total, and the weight each shaped biome had (`shares`, not yet divided).
    ///
    /// A column no wide kernel reaches is the vanilla 5 x 5 loop (the same float operations in the same order).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blend(&self, ids: &[i32], stride: i32, i: i32, j: i32, weights: &[f32; 25], offset: f32, sat: Option<&Sat>, shares: &mut Shares) -> (f32, f32, f32) {
        let m = self.margin;
        let (cx, cz) = (i + m, j + m);
        let at = |x: i32, z: i32| ids[(x + z * stride) as usize].clamp(0, 255) as usize;
        let cid = at(cx, cz);
        if let Some(s) = sat {
            let (x0, x1, z0, z1) = (cx - m, cx + m, cz - m, cz + m);
            if s.sum(&s.wide, x0, z0, x1, z1) > 0 {
                let uniform = s.sum(&s.hdiff, x0, z0, x1 - 1, z1) == 0 && s.sum(&s.vdiff, x0, z0, x1, z1 - 1) == 0;
                if uniform {
                    if self.slot_of[cid] != NONE {
                        shares[self.slot_of[cid] as usize] = 1.0;
                    }
                    return (self.var[cid], self.base[cid], 1.0);
                }
                return self.blend_wide(&at, cid, cx, cz, weights, offset, shares);
            }
        }
        let (mut variation, mut height, mut total) = (0f32, 0f32, 0f32);
        let cbase = self.base[cid];
        for di in -2..=2 {
            for dj in -2..=2 {
                let id = at(cx + di, cz + dj);
                let base = self.base[id];
                let mut w = weights[(di + 2 + (dj + 2) * 5) as usize] / (base + offset);
                if base > cbase {
                    w /= 2.0f32;
                }
                variation += self.var[id] * w;
                height += base * w;
                total += w;
                if self.slot_of[id] != NONE {
                    shares[self.slot_of[id] as usize] += w;
                }
            }
        }
        (variation, height, total)
    }

    #[allow(clippy::too_many_arguments)]
    fn blend_wide(&self, at: &dyn Fn(i32, i32) -> usize, cid: usize, cx: i32, cz: i32, weights: &[f32; 25], offset: f32, shares: &mut Shares) -> (f32, f32, f32) {
        let m = self.margin;
        let rc = self.rad[cid] as i32;
        let cbase = self.base[cid];
        let (mut variation, mut height, mut total) = (0f32, 0f32, 0f32);
        for dz in -m..=m {
            for dx in -m..=m {
                let id = at(cx + dx, cz + dz);
                let rp = rc.max(self.rad[id] as i32);
                if dx.abs() > rp || dz.abs() > rp {
                    continue;
                }
                let base = self.base[id];
                let w = if rp <= VANILLA_RADIUS {
                    let mut w = weights[(dx + 2 + (dz + 2) * 5) as usize] / (base + offset);
                    if base > cbase {
                        w /= 2.0f32;
                    }
                    w
                } else {
                    let k = self.wide[rp as usize].as_ref().expect("a kernel per used radius");
                    k.norm * k.prof[dx.unsigned_abs() as usize] * k.prof[dz.unsigned_abs() as usize] * self.inv_h[id]
                };
                variation += self.var[id] * w;
                height += base * w;
                total += w;
                if self.slot_of[id] != NONE {
                    shares[self.slot_of[id] as usize] += w;
                }
            }
        }
        (variation, height, total)
    }

    /// How many rows the y curves shift the world up at `y` blocks (`kf` rows are `kf * 8` blocks), summed over the shaped biomes by share.
    #[inline]
    pub(super) fn warp_rows(&self, shares: &Shares, y: f64) -> f64 {
        let mut s = 0.0;
        for &slot in &self.y_curves {
            let w = shares[slot] as f64;
            if w > 0.0 {
                if let Some(c) = &self.biomes[slot].ycurve {
                    s += w * c.eval(y);
                }
            }
        }
        s / 8.0
    }

    pub(super) fn has_y_curve(&self) -> bool {
        !self.y_curves.is_empty()
    }

    /// Applies the terms of the shaped biomes to the columns of a chunk's grid: `shares[c]` are the shares of column `c` (index `i * sz + j`),
    /// `(x, z)` the grid origin in noise cells. Columns without any share keep the vanilla numbers (`shaped` stays false).
    ///
    /// `own` / `dist` (WG-INTERIOR; empty without a rise): the noise-biome id of each column's own cell and its interior distance in blocks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_terms(&self, cols: &mut [Column], shares: &[Shares], x: i32, z: i32, sx: i32, sz: i32, own: &[i32], dist: &[f32], ocean: &[f32], regions: &[super::regions::RegionCol]) {
        if !self.any_terms {
            return;
        }
        // the noises of the biomes that have a share somewhere in the chunk
        let mut active = [false; MAX_SHAPED_BIOMES];
        for sh in shares {
            for (a, &w) in active.iter_mut().zip(sh.iter()) {
                *a |= w > 0.0;
            }
        }
        struct Samples {
            ridged: Vec<f64>,
            billow: Vec<f64>,
            curve: Vec<f64>,
            cliff: Vec<f64>,
            summit: Vec<f64>,
        }
        let samples: Vec<Option<Samples>> = self
            .biomes
            .iter()
            .enumerate()
            .map(|(slot, b)| {
                if !active[slot] || !b.has_terms {
                    return None;
                }
                let g = |o: &Option<Octaves>| o.as_ref().map(|o| o.grid(x, z, sx, sz, 4.0)).unwrap_or_default();
                Some(Samples { ridged: g(&b.ridged), billow: g(&b.billow), curve: g(&b.curve), cliff: g(&b.cliff), summit: g(&b.summit) })
            })
            .collect();
        let sea = self.sea;
        // (WG-T2) the node graphs of the biomes that have a share in the chunk, run over all its columns
        let graph_outs: Vec<Option<GraphOut>> = if self.biomes.iter().any(|b| b.graph.is_some()) {
            let h0: Vec<f64> = cols.iter().map(|c| c.center_y * 8.0).collect();
            let rough: Vec<f64> = cols.iter().map(|c| c.v).collect();
            let stretch: Vec<f64> = cols.iter().map(|c| c.stretch).collect();
            self.biomes
                .iter()
                .enumerate()
                .map(|(slot, b)| {
                    let g = b.graph.as_ref().filter(|_| active[slot])?;
                    Some(g.run(&ColumnCtx { h0: &h0, v: &rough, stretch: &stretch, dist, own, ocean, regions, biome: b.id, x, z, sx: sx as usize, sz: sz as usize, sea, spacing: 4.0 }))
                })
                .collect()
        } else {
            Vec::new()
        };
        // (WG-T3) the stamp heights of the biomes that have a share in the chunk, over the same columns
        let stamp_h: Vec<Option<Vec<f64>>> = self
            .biomes
            .iter()
            .enumerate()
            .map(|(slot, b)| {
                let set = b.stamps.as_ref().filter(|_| active[slot])?;
                let mut out = vec![0.0; cols.len()];
                set.heights(x as f64 * 4.0, z as f64 * 4.0, sx as usize, sz as usize, 4.0, None, &mut out);
                Some(out)
            })
            .collect();
        for (c, col) in cols.iter_mut().enumerate() {
            let sh = &shares[c];
            if !self.biomes.iter().enumerate().any(|(s, b)| b.has_terms && sh[s] > 0.0) {
                continue;
            }
            let h0 = col.center_y * 8.0;
            let v = col.v;
            // pass 1: the height each biome asks for, and the variation its peak height needs
            let mut off = [0f64; MAX_SHAPED_BIOMES];
            let mut v_add = 0.0;
            for (slot, b) in self.biomes.iter().enumerate() {
                let w = sh[slot] as f64;
                let Some(sm) = samples[slot].as_ref().filter(|_| w > 0.0) else { continue };
                if let Some(out) = graph_outs.get(slot).and_then(Option::as_ref) {
                    // (a node graph: its height offset is final, and a peak shortfall makes the crests rougher like the classic peak height)
                    off[slot] = out.offset[c];
                    if out.gap[c] > 0.0 {
                        v_add += w * (1.0 - PEAK_LIFT) * out.gap[c] / PEAK_REACH;
                    }
                    continue;
                }
                let mut o = 0.0;
                if let (Some(r), false) = (&b.p.interior_rise, dist.is_empty()) {
                    // (interior rise: only the columns of the biome itself, in blocks of the real ground, so a stretched tall column rises as much)
                    if own[c].clamp(0, 255) as usize == b.id {
                        let f = r.factor(dist[c] as f64);
                        if f > 0.0 {
                            let mut real = r.height as f64 * f;
                            if let (Some(t), Some(_)) = (&r.summit, &b.summit) {
                                let n = sm.summit[c];
                                real += t.amplitude as f64 * f * if t.ridged { (1.0 - n.abs()) * (1.0 - n.abs()) } else { n.abs() };
                            }
                            let s = col.stretch;
                            let real_top = if h0 > sea { sea + (h0 - sea) * s } else { h0 } + real;
                            let new_h = if real_top > sea { sea + (real_top - sea) / s } else { real_top };
                            o += new_h - h0;
                        }
                    }
                }
                if let Some(t) = &b.p.ridged {
                    let r = 1.0 - sm.ridged[c].abs();
                    o += t.amplitude as f64 * r * r;
                }
                if let Some(t) = &b.p.billow {
                    o += t.amplitude as f64 * sm.billow[c].abs();
                }
                if let Some(hc) = b.p.height_curve.as_ref().filter(|hc| hc.input == CurveInput::Noise) {
                    o += hc.eval(sm.curve[c]);
                }
                if let Some(k) = &b.p.cliffs {
                    // (the noise remapped to 0..1; the step is a smoothstep over a band that narrows with the sharpness)
                    let band = 0.5 - 0.49 * k.sharpness as f64;
                    let t = (((sm.cliff[c] + 1.0) * 0.5 - k.threshold as f64) / band + 0.5).clamp(0.0, 1.0);
                    o += k.height as f64 * t * t * (3.0 - 2.0 * t);
                }
                if let Some(peak) = b.p.peak_height {
                    // (most of the missing height comes from lifting the whole biome, the rest from taller crests)
                    let need = peak as f64 - (h0 + o + PEAK_REACH * v);
                    if need > 0.0 {
                        o += PEAK_LIFT * need;
                        v_add += w * (1.0 - PEAK_LIFT) * need / PEAK_REACH;
                    }
                }
                off[slot] = o;
            }
            let s_col = col.stretch;
            // pass 2: terraces (on the height as the stretched world shows it), noise damping, overhang, cliffs
            let mut centre = h0;
            let (mut damp, mut over) = (0.0, 0.0);
            for (slot, b) in self.biomes.iter().enumerate() {
                let w = sh[slot] as f64;
                if w <= 0.0 || !b.has_terms {
                    continue;
                }
                let mut o = off[slot];
                let st = stamp_h.get(slot).and_then(Option::as_ref).map_or(0.0, |v| v[c]);
                if let Some(out) = graph_outs.get(slot).and_then(Option::as_ref) {
                    damp += w * 0.9 * out.damp[c];
                    centre += w * (o + st);
                    over += w * out.over[c];
                    continue;
                }
                if let Some(t) = &b.p.terraces {
                    let hb = h0 + o;
                    let up = |h: f64| if h > sea { sea + (h - sea) * s_col } else { h };
                    let down = |p: f64| if p > sea { sea + (p - sea) / s_col } else { p };
                    o = down(terrace(up(hb), t.step as f64, t.smoothness as f64)) - h0;
                    damp += w * 0.9 * (1.0 - t.smoothness as f64);
                }
                centre += w * (o + st);
                over += w * b.p.overhang.unwrap_or(0.0) as f64;
            }
            col.center_y = centre / 8.0;
            col.v += v_add;
            col.shaped = true;
            col.damp = (1.0 - damp).max(0.05);
            col.noise_mul = 1.0 + over;
        }
    }
}

/// Snaps a height to steps of `step` blocks. `smooth` 0 = flat treads and risers of 8 % of a step, 1 = the height itself.
pub(super) fn terrace(h: f64, step: f64, smooth: f64) -> f64 {
    let n = (h / step).floor();
    let frac = h / step - n;
    let w = 0.08 + 0.4 * smooth;
    let e = 0.5 * (1.0 - w);
    let t = ((frac - e) / w).clamp(0.0, 1.0);
    let q = t * t * (3.0 - 2.0 * t);
    (n + (1.0 - smooth) * q + smooth * frac) * step
}

// ---------------------------------------------------------------------------------------------------------------------------------
// surface rules

struct RuleBiome {
    id: i32,
    rules: Vec<SurfaceRule>,
    noises: Vec<Option<Octaves>>,
    needs_slope: bool,
    /// WG-SURF2: the altitude jitter noise of each rule.
    jitters: Vec<Option<Octaves>>,
    /// WG-SURF2: the distance conditions of each rule: `(field index, range)`.
    dists: Vec<Vec<(usize, DistRange)>>,
}

/// The surface rules of every custom biome that has some.
pub(super) struct RuleSet {
    slot_of: [u8; 256],
    biomes: Vec<RuleBiome>,
    seed: i64,
}

/// What the rules of one chunk read: the ground height and slope of its columns, and the noise of each rule that has one.
pub(super) struct ChunkRules<'a> {
    set: &'a RuleSet,
    /// The chunk (world coordinates of a column for the blend dice).
    chunk_x: i32,
    chunk_z: i32,
    /// Rule-biome slot of each column (index `x | z << 4`), `NONE` without rules.
    slot: [u8; 256],
    slope: [f32; 256],
    noise: Vec<Vec<Vec<f64>>>,
    /// WG-SURF2: the jitter noise of each rule (empty without one), index `x | z << 4`.
    jitter: Vec<Vec<Vec<f64>>>,
    /// WG-SURF2: the chunk's columns of each distance field the present biomes read.
    dist: Vec<Option<Box<[f32; 256]>>>,
}

impl RuleSet {
    pub(super) fn new(cfg: &GenConfig, seed: i64, fields: &DistanceFields) -> Option<Self> {
        let mut set = Self { slot_of: [NONE; 256], biomes: Vec::new(), seed };
        for b in cfg.band_biomes.iter().filter(|b| !b.surface_rules.is_empty()).take(255) {
            set.slot_of[b.id.clamp(0, 254) as usize] = set.biomes.len() as u8;
            let noises = b.surface_rules.iter().enumerate().map(|(r, rule)| rule.noise.map(|n| Octaves::new(seed, salt(b.id, 100 + r as i64), n.scale, n.octaves))).collect();
            let jitters = b.surface_rules.iter().enumerate().map(|(r, rule)| rule.y_jitter.map(|n| Octaves::new(seed, salt(b.id, 300 + r as i64), n.scale, n.octaves))).collect();
            let dists = b
                .surface_rules
                .iter()
                .map(|rule| {
                    let mut v = Vec::new();
                    if let Some(d) = &rule.ocean_distance {
                        v.extend(fields.index(&DistanceTarget::Ocean).map(|i| (i, *d)));
                    }
                    if let Some(d) = &rule.distance {
                        v.extend(fields.index(&d.to).map(|i| (i, d.range())));
                    }
                    v
                })
                .collect();
            set.biomes.push(RuleBiome { id: b.id, rules: b.surface_rules.clone(), noises, needs_slope: b.surface_rules.iter().any(SurfaceRule::needs_slope), jitters, dists });
        }
        (!set.biomes.is_empty()).then_some(set)
    }

    /// The rules' view of a chunk before its surface is built (`blocks` as the terrain left them), or `None` when no column has a rule biome.
    pub(super) fn chunk(&self, chunk_x: i32, chunk_z: i32, blocks: &[u8], biomes: &[i32], fields: &mut DistanceFields, src: &mut BiomeSource) -> Option<ChunkRules<'_>> {
        let mut slot = [NONE; 256];
        let mut any = false;
        let mut present = vec![false; self.biomes.len()];
        for (s, &id) in slot.iter_mut().zip(biomes.iter()) {
            *s = self.slot_of[id.clamp(0, 255) as usize];
            if *s != NONE {
                any = true;
                present[*s as usize] = true;
            }
        }
        if !any {
            return None;
        }
        let height = blocks.len() / 256;
        let mut slope = [0f32; 256];
        if present.iter().enumerate().any(|(i, &p)| p && self.biomes[i].needs_slope) {
            // the ground height of each column: the top stone (a column of water only has its sea floor)
            let mut h = [0i32; 256];
            for x in 0..16usize {
                for z in 0..16usize {
                    let col = &blocks[(x * 16 + z) * height..][..height];
                    h[x | z << 4] = col.iter().rposition(|&b| b == crate::biome::block::STONE).map_or(0, |p| p as i32);
                }
            }
            let at = |x: i32, z: i32| h[(x.clamp(0, 15) | z.clamp(0, 15) << 4) as usize];
            for x in 0..16i32 {
                for z in 0..16i32 {
                    let (xa, xb, za, zb) = ((x - 1).max(0), (x + 1).min(15), (z - 1).max(0), (z + 1).min(15));
                    let dx = (at(xb, z) - at(xa, z)).abs() as f32 / (xb - xa) as f32;
                    let dz = (at(x, zb) - at(x, za)).abs() as f32 / (zb - za) as f32;
                    slope[(x | z << 4) as usize] = dx.max(dz);
                }
            }
        }
        let noise = self
            .biomes
            .iter()
            .enumerate()
            .map(|(i, b)| {
                b.noises
                    .iter()
                    .map(|n| match n {
                        Some(o) if present[i] => {
                            // (index x | z << 4 from the grid's i * 16 + j)
                            let g = o.grid(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16, 1.0);
                            let mut out = vec![0f64; 256];
                            for x in 0..16 {
                                for z in 0..16 {
                                    out[x | z << 4] = g[x * 16 + z];
                                }
                            }
                            out
                        }
                        _ => Vec::new(),
                    })
                    .collect()
            })
            .collect();
        let grid = |o: &Octaves| {
            let g = o.grid(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16, 1.0);
            let mut out = vec![0f64; 256];
            for x in 0..16 {
                for z in 0..16 {
                    out[x | z << 4] = g[x * 16 + z];
                }
            }
            out
        };
        let jitter = self.biomes.iter().enumerate().map(|(i, b)| b.jitters.iter().map(|n| match n { Some(o) if present[i] => grid(o), _ => Vec::new() }).collect()).collect();
        let mut dist: Vec<Option<Box<[f32; 256]>>> = Vec::new();
        for b in self.biomes.iter().zip(present.iter()).filter(|(_, &p)| p).map(|(b, _)| b) {
            for &(f, _) in b.dists.iter().flatten() {
                if dist.len() <= f {
                    dist.resize_with(f + 1, || None);
                }
                if dist[f].is_none() {
                    dist[f] = Some(fields.chunk(f, src, chunk_x, chunk_z, biomes));
                }
            }
        }
        Some(ChunkRules { set: self, chunk_x, chunk_z, slot, slope, noise, jitter, dist })
    }
}

impl ChunkRules<'_> {
    /// The top and filler block of the first rule of the column's biome that holds for a surface block at `y` (sea level `sea`).
    #[inline(never)]
    pub(super) fn pick(&self, column: usize, y: i32, sea: i32) -> Option<Pick> {
        let s = self.slot[column];
        if s == NONE {
            return None;
        }
        let b = &self.set.biomes[s as usize];
        let depth = (sea - y).max(0);
        for (r, rule) in b.rules.iter().enumerate() {
            let ey = match &rule.y_jitter {
                Some(j) => y as f64 - self.jitter[s as usize][r][column] * j.amplitude as f64,
                None => y as f64,
            };
            match rule.y_blend {
                // (WG-SURF2) a blend band: the rule holds with a chance that ramps across the threshold, decided by a per-column hash
                Some(w) if w > 0.0 && (rule.min_y.is_some() || rule.max_y.is_some()) => {
                    let p = altitude_chance(rule.min_y, rule.max_y, ey, w as f64);
                    let (wx, wz) = (self.chunk_x.wrapping_mul(16).wrapping_add((column & 15) as i32), self.chunk_z.wrapping_mul(16).wrapping_add((column >> 4) as i32));
                    if column_unit(self.set.seed, salt(b.id, 700 + r as i64), wx, wz) >= p {
                        continue;
                    }
                }
                _ => {
                    if !altitude_ok(rule.min_y, rule.max_y, ey) {
                        continue;
                    }
                }
            }
            if rule.min_depth.is_some_and(|m| depth < m) || rule.max_depth.is_some_and(|m| depth > m) {
                continue;
            }
            let slope = self.slope[column];
            if rule.min_slope.is_some_and(|m| slope < m) || rule.max_slope.is_some_and(|m| slope > m) {
                continue;
            }
            if let Some(n) = &rule.noise {
                let v = self.noise[s as usize][r][column];
                if (v >= n.threshold as f64) != n.above {
                    continue;
                }
            }
            if b.dists[r].iter().any(|(f, range)| !self.dist.get(*f).and_then(|d| d.as_ref()).is_none_or(|d| dist_ok(range, d[column]))) {
                continue;
            }
            return Some(Pick {
                top: rule.top as u8,
                filler: rule.filler as u8,
                top_meta: rule.top_meta.unwrap_or(0) & 15,
                filler_meta: rule.filler_meta.unwrap_or(0) & 15,
                depth: rule.depth,
                snow_layer: rule.snow_layer,
                under_water: rule.under_water.map(|u| (u.block as u8, u.meta & 15)),
            });
        }
        None
    }
}
