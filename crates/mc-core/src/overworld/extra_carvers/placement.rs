//! Where an extra carver appears (deep-carver rarity, `ExtraCarver::placement`): regions of a cellular field, like the biome regions.
//!
//! The field is a jittered grid (one feature point per `region_size` cell); a column belongs to the region of its nearest point. A region is
//! *active* for a carver when the carver's hash of the point says so (1 in `one_in`), or - for a group - when the group's pick of the point is
//! that carver. Inside an active region the weight is 1; within `edge` blocks of the border to an inactive region it falls to 0 (the distance to
//! the bisector between the two points), and a smooth 2D noise decides which columns of the fade are kept, so the type thins out instead of
//! ending at a wall. Everything is a function of (seed, carver list, position): independent of the generation order and of the chunk borders.

use super::{hash, mix64, unit, value3};
use crate::gen_config::{ExtraCarver, CarverPlacement};

const SALT_POINT: u64 = 0x6a09_e667_f3bc_c908;
const SALT_ACTIVE: u64 = 0xbb67_ae85_84ca_a73b;
const SALT_PICK: u64 = 0x3c6e_f372_fe94_f82b;
const SALT_SOLO: u64 = 0xa54f_f53a_5f1d_36f1;
const SALT_GROUP: u64 = 0x510e_527f_ade6_82d1;
const SALT_DITHER: u64 = 0x9b05_688c_2b3e_6c1f;

/// The width of the noise that decides which columns of an edge fade are kept.
const DITHER_SCALE: f64 = 10.0;

/// The columns of one chunk a carver may work in (index `x | z << 4`).
pub(super) struct ColMask {
    pub cols: [bool; 256],
    /// Any column at all: a carver with none is skipped for the chunk.
    pub any: bool,
}

/// How a carver's regions are made.
struct Regions {
    /// Seed of the feature points.
    points: u64,
    /// Seed of the activity (solo) or the group pick.
    pick: u64,
    size: f64,
    edge: f64,
    who: Who,
}

enum Who {
    /// Active in a region when its roll is below this.
    Solo(f64),
    /// The group's pick of the region is carver `me`: `rare` = (carver, end of its share), `fallback` = (carver, end of its share of the rest).
    Group { me: usize, rare: Vec<(usize, f64)>, rare_total: f64, fallback: Vec<(usize, f64)> },
}

fn fnv(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h
}

impl Regions {
    /// The regions of carver `idx` of `list`, or `None` when it is not limited to regions.
    fn of(seed: u64, list: &[ExtraCarver], idx: usize) -> Option<Regions> {
        let pl = list.get(idx)?.placement.as_ref().filter(|p| p.uses_regions())?;
        if pl.group.is_empty() {
            let s = mix64(seed ^ SALT_SOLO ^ (idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            return Some(Regions { points: s, pick: mix64(s ^ SALT_ACTIVE), size: pl.region_size.max(8.0), edge: pl.edge.max(0.0), who: Who::Solo(1.0 / pl.one_in.max(1.0)) });
        }
        let members: Vec<(usize, &CarverPlacement)> =
            list.iter().enumerate().filter_map(|(i, e)| e.placement.as_ref().filter(|p| p.group == pl.group).map(|p| (i, p))).collect();
        let first = members[0].1;
        let s = mix64(seed ^ SALT_GROUP ^ fnv(&pl.group));
        // the rare members take 1 / one_in each (scaled down to at most 1 in all), the rest goes to the everywhere members by weight
        let raw: Vec<(usize, f64)> = members.iter().filter(|(_, p)| p.one_in > 1.0).map(|&(i, p)| (i, 1.0 / p.one_in)).collect();
        let sum: f64 = raw.iter().map(|r| r.1).sum();
        let k = if sum > 1.0 { 1.0 / sum } else { 1.0 };
        let mut acc = 0.0;
        let rare: Vec<(usize, f64)> = raw.iter().map(|&(i, p)| {
            acc += p * k;
            (i, acc)
        }).collect();
        let rare_total = acc;
        let ev: Vec<(usize, f64)> = members.iter().filter(|(_, p)| p.one_in <= 1.0).map(|&(i, p)| (i, p.weight.max(0.0))).collect();
        let wsum: f64 = ev.iter().map(|r| r.1).sum();
        let mut acc = 0.0;
        let fallback: Vec<(usize, f64)> = ev.iter().map(|&(i, w)| {
            acc += if wsum > 0.0 { w / wsum } else { 0.0 };
            (i, acc)
        }).collect();
        Some(Regions {
            points: s,
            pick: mix64(s ^ SALT_PICK),
            size: first.region_size.max(8.0),
            edge: pl.edge.max(0.0),
            who: Who::Group { me: idx, rare, rare_total, fallback },
        })
    }

    /// The feature point of grid cell (gx, gz).
    #[inline]
    fn point(&self, gx: i32, gz: i32) -> (f64, f64) {
        ((gx as f64 + unit(hash(self.points, SALT_POINT, gx, gz, 0))) * self.size, (gz as f64 + unit(hash(self.points, SALT_POINT, gx, gz, 1))) * self.size)
    }

    /// Whether the region of grid cell (gx, gz) has the carver.
    fn active(&self, gx: i32, gz: i32) -> bool {
        let r = unit(hash(self.pick, SALT_ACTIVE, gx, gz, 0));
        match &self.who {
            Who::Solo(p) => r < *p,
            Who::Group { me, rare, rare_total, fallback } => {
                if let Some(&(i, _)) = rare.iter().find(|&&(_, end)| r < end) {
                    return i == *me;
                }
                if *rare_total >= 1.0 {
                    return false;
                }
                let t = (r - rare_total) / (1.0 - rare_total);
                fallback.iter().find(|&&(_, end)| t < end).is_some_and(|&(i, _)| i == *me)
            }
        }
    }
}

/// The placement weight (0 = absent, 1 = fully present) of carver `idx` at the centres of a `w` x `h` grid of samples `step` blocks apart,
/// the first at the block `(x0, z0)`. `None` = the carver is not limited to regions (weight 1 everywhere).
pub fn weights(seed: u64, list: &[ExtraCarver], idx: usize, (x0, z0): (i32, i32), (w, h): (usize, usize), step: i32) -> Option<Vec<f32>> {
    let reg = Regions::of(seed, list, idx)?;
    let st = step.max(1) as f64;
    let half = st * 0.5;
    let (xa, xb) = (x0 as f64 + half, x0 as f64 + (w.saturating_sub(1)) as f64 * st + half);
    let (za, zb) = (z0 as f64 + half, z0 as f64 + (h.saturating_sub(1)) as f64 * st + half);
    let g = |v: f64| (v / reg.size).floor() as i32;
    let (gx0, gx1, gz0, gz1) = (g(xa) - 1, g(xb) + 1, g(za) - 1, g(zb) + 1);
    let nx = (gx1 - gx0 + 1) as usize;
    let cells: Vec<(f64, f64, bool)> = (gz0..=gz1).flat_map(|gz| (gx0..=gx1).map(move |gx| (gx, gz))).map(|(gx, gz)| {
        let (px, pz) = reg.point(gx, gz);
        (px, pz, reg.active(gx, gz))
    }).collect();
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        let z = z0 as f64 + j as f64 * st + half;
        for i in 0..w {
            let x = x0 as f64 + i as f64 * st + half;
            let (cx, cz) = (g(x), g(z));
            let at = |dx: i32, dz: i32| &cells[((cz + dz - gz0) as usize) * nx + (cx + dx - gx0) as usize];
            let mut best = (f64::MAX, 0usize, 0usize);
            for dz in -1..=1i32 {
                for dx in -1..=1i32 {
                    let c = at(dx, dz);
                    let d = (c.0 - x).powi(2) + (c.1 - z).powi(2);
                    if d < best.0 {
                        best = (d, (dx + 1) as usize, (dz + 1) as usize);
                    }
                }
            }
            let own = at(best.1 as i32 - 1, best.2 as i32 - 1);
            if !own.2 {
                out.push(0.0);
                continue;
            }
            if reg.edge <= 0.0 {
                out.push(1.0);
                continue;
            }
            let mut wgt = 1.0f64;
            for dz in -1..=1i32 {
                for dx in -1..=1i32 {
                    let c = at(dx, dz);
                    if c.2 || (dx + 1) as usize == best.1 && (dz + 1) as usize == best.2 {
                        continue;
                    }
                    let dq = (c.0 - x).powi(2) + (c.1 - z).powi(2);
                    let sep = ((c.0 - own.0).powi(2) + (c.1 - own.1).powi(2)).sqrt().max(1e-6);
                    wgt = wgt.min(((dq - best.0) / (2.0 * sep) / reg.edge).clamp(0.0, 1.0));
                }
            }
            out.push(wgt as f32);
        }
    }
    Some(out)
}

/// Whether a column of weight `wt` is kept: the fade keeps the columns where the weight is above a smooth noise.
#[inline]
fn keep(dseed: u64, wt: f64, x: i32, z: i32) -> bool {
    wt >= 1.0 || (wt > 0.0 && wt > value3(dseed, x as f64, 0.0, z as f64, DITHER_SCALE))
}

/// The columns of the chunk with corner `(base_x, base_z)` that carver `idx` may work in; `None` = all.
pub(super) fn column_mask(seed: u64, list: &[ExtraCarver], idx: usize, base_x: i32, base_z: i32) -> Option<ColMask> {
    let w = weights(seed, list, idx, (base_x, base_z), (16, 16), 1)?;
    let dseed = mix64(seed ^ SALT_DITHER ^ (idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let mut m = ColMask { cols: [false; 256], any: false };
    for z in 0..16usize {
        for x in 0..16usize {
            let wt = w[z * 16 + x] as f64;
            let keep = keep(dseed, wt, base_x.wrapping_add(x as i32), base_z.wrapping_add(z as i32));
            m.cols[x | z << 4] = keep;
            m.any |= keep;
        }
    }
    Some(m)
}

/// Whether any enabled carver of the list is limited to regions.
pub(super) fn any_regions(list: &[ExtraCarver]) -> bool {
    list.iter().any(|e| e.enabled && e.placement.as_ref().is_some_and(CarverPlacement::uses_regions))
}

/// The column masks of every carver of the list for a chunk; empty when none is limited to regions.
pub(super) fn build_masks(seed: u64, list: &[ExtraCarver], base_x: i32, base_z: i32) -> Vec<Option<ColMask>> {
    if !any_regions(list) {
        return Vec::new();
    }
    (0..list.len()).map(|i| if list[i].enabled { column_mask(seed, list, i, base_x, base_z) } else { None }).collect()
}

/// The rows a carver is limited to by its placement (intersected with the rows of its kind).
pub(super) fn y_clip(e: &ExtraCarver) -> Option<(i32, i32)> {
    e.placement.as_ref().and_then(|p| p.y_range).map(|[a, b]| (a, b))
}

/// Whether the column (world x, z) is in carver `idx`'s accepted set - the same decision the generator makes (for previews).
pub fn present_at(seed: u64, list: &[ExtraCarver], idx: usize, x: i32, z: i32) -> bool {
    match weights(seed, list, idx, (x, z), (1, 1), 1) {
        None => true,
        Some(w) => {
            keep(mix64(seed ^ SALT_DITHER ^ (idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)), w[0] as f64, x, z)
        }
    }
}
