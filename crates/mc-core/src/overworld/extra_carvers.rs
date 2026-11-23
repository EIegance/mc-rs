//! The extra carvers of the cave builder (WG-F6, `CarverConfig::extra`): large caverns, noise caves and vertical shafts, run after the
//! vanilla caves and ravines on the same block array. They exist only when the config lists them; an empty list never gets here.
//!
//! **Pure and chunk-order independent**, like the vanilla carvers: a start (caverns, shafts) draws its features from a `Random` seeded by
//! (world seed, carver index, start chunk) alone and is clipped to the chunk being made, so two chunks agree on a feature that crosses their
//! border; the noise caves are a function of the block position alone. None of them reads the neighbouring chunks.
//!
//! A carved cell is stone, dirt or grass (the vanilla rule: ores, bedrock, water, gravel, sand stay). It becomes air, or - below the carver's
//! fill level - water or lava. A cell with water right above it is left alone unless it is filled with water itself (no leaks into oceans and lakes).
//!
//! The blocks are laid out `(x * 16 + z) * column_height + row`; `row` is the world's y for the surface carvers and `y + 128` for the deep ones.
//!
//! WG-CAVES2 added kinds and options: the noise-field kinds ([`fields`]: cheese, noodles, sheets, recipe, fluid zone), tube networks and rifts
//! ([`worms`]), crystal rooms ([`geode`]), the surface rules of a carver ([`rules`]) and the band biome a carver gives its cells ([`CellTags`]). The new
//! kinds change only the rows `min_y ..= max_y` of their carver.

mod cavity;
mod fields;
mod geode;
mod graph;
#[cfg(test)]
mod graph_tests;
mod noise;
mod placement;
mod rules;
mod stamps;
mod worms;

use super::SurfaceAt;
use crate::band_cells::{BiomeCells, NO_CELL};
use crate::biome::block;
use crate::gen_config::{CarverConfig, ExtraCarver, ExtraKind, Fill};
use crate::math_helper::floor_d;
use mc_jvm::JavaRandom;

pub use cavity::{Cell as CavityCell, Hollow as CavityHollow};
pub use fields::{field_at, slice as field_slice};
pub use graph::graph_slice;
pub use placement::{present_at as placement_present_at, weights as placement_weights};

const SALT_CAVERN: u64 = 0x243f_6a88_85a3_08d3;
const SALT_SHAFT: u64 = 0x1319_8a2e_0370_7344;
const SALT_NOISE: u64 = 0xa409_3822_299f_31d0;
const SALT_SHAPE: u64 = 0x082e_fa98_ec4e_6c89;

/// splitmix64.
#[inline]
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A hash of the seed, a salt and three integers.
#[inline]
fn hash(seed: u64, salt: u64, a: i32, b: i32, c: i32) -> u64 {
    mix64(mix64(mix64(mix64(seed ^ salt).wrapping_add(a as u32 as u64)).wrapping_add((b as u32 as u64) << 1 | 1)).wrapping_add((c as u32 as u64) << 2 | 3))
}

/// 0..1 from a hash.
#[inline]
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

#[inline]
fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth 3D value noise in 0..1, features about `scale` blocks wide.
fn value3(seed: u64, x: f64, y: f64, z: f64, scale: f64) -> f64 {
    let (fx, fy, fz) = (x / scale, y / scale, z / scale);
    let (ix, iy, iz) = (floor_d(fx), floor_d(fy), floor_d(fz));
    let (sx, sy, sz) = (smooth(fx - ix as f64), smooth(fy - iy as f64), smooth(fz - iz as f64));
    let c = |dx: i32, dy: i32, dz: i32| unit(hash(seed, SALT_SHAPE, ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz)));
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x00 = l(c(0, 0, 0), c(1, 0, 0), sx);
    let x10 = l(c(0, 1, 0), c(1, 1, 0), sx);
    let x01 = l(c(0, 0, 1), c(1, 0, 1), sx);
    let x11 = l(c(0, 1, 1), c(1, 1, 1), sx);
    l(l(x00, x10, sy), l(x01, x11, sy), sz)
}

/// What an extra carver does to a cell, and the chunk it works in.
struct Sink<'a> {
    blocks: &'a mut [u8],
    col_h: i32,
    base_x: i32,
    base_z: i32,
    /// The biome ids of the chunk's columns (index `x | z << 4`); `None` for the deep band (no column biomes).
    biomes: Option<&'a [i32]>,
    surface_at: SurfaceAt<'a>,
    /// The cells (block indices) each carver of the list made, for the carvers that have surface rules (WG-CAVES2): a flag per block of the chunk,
    /// allocated by the carver's first cell; the list is empty when the rules are not wanted.
    carved: Vec<Vec<u8>>,
    /// The band biome cells the carvers that name one made (WG-CAVES2).
    tags: Option<Tags>,
    /// The carver being run belongs to another config (chunk blending): its cells are not recorded.
    foreign: bool,
    /// Per carver of the list being run: the columns of this chunk its placement allows (deep-carver rarity); empty = no carver is limited.
    masks: Vec<Option<placement::ColMask>>,
    /// The regions near the chunk, for the volcano hollows (WG-VOLC; empty without a hollow).
    anchors: &'a [crate::overworld::RegionAnchor],
    /// The cells a carver emptied under sand or gravel ([`Sink::hold_up`]).
    hold: Vec<usize>,
}

/// Gravel (the biome module names no constant for it).
const GRAVEL: u8 = 13;

/// A cell must hold at least this many blocks of a carver to take its band biome.
const TAG_MIN: u8 = 4;

/// Per 4 x 4 x 4 cell: the band biome of the carver that made most of it so far and how many of its blocks it made.
struct Tags {
    ids: Vec<u8>,
    counts: Vec<u8>,
}

impl Tags {
    fn new(col_h: i32) -> Self {
        let n = 16 * ((col_h as usize).div_ceil(4) + 1);
        Tags { ids: vec![NO_CELL; n], counts: vec![0; n] }
    }

    #[inline]
    fn bump(&mut self, id: u8, x: i32, z: i32, row: i32) {
        let i = (row >> 2) as usize * 16 + (((z >> 2) << 2) | (x >> 2)) as usize;
        if self.ids[i] == id {
            self.counts[i] = self.counts[i].saturating_add(1);
        } else if self.counts[i] < TAG_MIN {
            self.ids[i] = id;
            self.counts[i] = 1;
        }
    }

    fn finish(self) -> Option<CellTags> {
        let ids: Vec<u8> = self.ids.iter().zip(&self.counts).map(|(&id, &c)| if c >= TAG_MIN { id } else { NO_CELL }).collect();
        ids.iter().any(|&i| i != NO_CELL).then_some(CellTags { ids, y0: 0 })
    }
}

/// The band biome cells the extra carvers made in a chunk (WG-CAVES2, `ExtraCarver::band_biome`): a 4 x 4 x 4 cell that holds at least 4 blocks
/// of such a carver takes its band biome. Index `(row >> 2) * 16 + (z >> 2) * 4 + (x >> 2)`; `NO_CELL` = no change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellTags {
    ids: Vec<u8>,
    /// The world y of row 0 (0 for the surface carvers, -128 for the deep ones).
    y0: i32,
}

impl CellTags {
    /// The same tags with row 0 at world y `y0`.
    pub fn at_y0(mut self, y0: i32) -> Self {
        self.y0 = y0;
        self
    }

    /// How many cells are tagged.
    pub fn count(&self) -> usize {
        self.ids.iter().filter(|&&i| i != NO_CELL).count()
    }

    /// The band biome of the cell holding the chunk-local block (x, row, z), if tagged.
    pub fn get(&self, x: i32, row: i32, z: i32) -> Option<u8> {
        let i = (row >> 2) as usize * 16 + (((z >> 2) << 2) | (x >> 2)) as usize;
        self.ids.get(i).copied().filter(|&id| id != NO_CELL)
    }

    /// Puts the tagged cells into a chunk's biome cells.
    pub fn apply(&self, cells: &mut BiomeCells) {
        for (i, &id) in self.ids.iter().enumerate() {
            if id == NO_CELL {
                continue;
            }
            let (cy, rest) = (i / 16, i % 16);
            cells.set((rest & 3) as i32 * 4, self.y0 + cy as i32 * 4, (rest >> 2) as i32 * 4, id);
        }
    }
}

/// One carver's cell rule.
struct Rule<'a> {
    new: u8,
    fill: u8,
    fill_level: i32,
    biomes: &'a [i32],
    /// The index of the carver in its list.
    idx: usize,
    /// The band biome the cells get (WG-CAVES2).
    tag: Option<u8>,
    /// The carver has surface rules: its cells are recorded.
    record: bool,
    /// The new kinds change only these rows.
    clip: Option<(i32, i32)>,
    /// Blocks the carver cuts besides stone, dirt and grass (`ExtraCarver::carves`; empty = the three, as ever).
    also: &'a [i32],
    /// `ExtraCarver::dry_sides`: a cell with water at one of its four sides (in the chunk) is left alone.
    dry_sides: bool,
}

impl<'a> Rule<'a> {
    fn of(e: &'a ExtraCarver, idx: usize) -> Self {
        let fill = match e.fill {
            Fill::Air => block::AIR,
            Fill::Water => block::WATER,
            Fill::Lava => block::FLOWING_LAVA,
        };
        Rule {
            new: block::AIR,
            fill,
            fill_level: if e.fill == Fill::Air { i32::MIN } else { e.fill_level },
            biomes: &e.biomes,
            idx,
            tag: e.band_biome.and_then(|b| u8::try_from(b).ok()).filter(|&b| b != NO_CELL),
            record: !e.rules.is_empty(),
            clip: match (e.kind.clips_to_rows().then_some((e.min_y, e.max_y)), placement::y_clip(e)) {
                (Some((a, b)), Some((c, d))) => Some((a.max(c), b.min(d))),
                (a, b) => a.or(b),
            },
            also: &e.carves,
            dry_sides: e.dry_sides,
        }
    }
}

impl Sink<'_> {
    /// Carves the cell (x, z in the chunk, row of the column) by the rule, if it is carvable.
    #[inline]
    fn carve(&mut self, rule: &Rule, x: i32, z: i32, row: i32) {
        if row < 1 || row >= self.col_h - 1 {
            return;
        }
        if let Some((a, b)) = rule.clip {
            if row < a || row > b {
                return;
            }
        }
        if !self.biome_ok(rule, x, z) {
            return;
        }
        let idx = ((x * 16 + z) * self.col_h + row) as usize;
        let b = self.blocks[idx];
        if b != block::STONE && b != block::DIRT && b != block::GRASS && !(b > block::LAVA && rule.also.contains(&(b as i32))) {
            return;
        }
        let new = if row < rule.fill_level { rule.fill } else { rule.new };
        let above = self.blocks[idx + 1];
        if (above == block::WATER || above == block::FLOWING_WATER) && new != block::WATER {
            return;
        }
        if rule.dry_sides && new != block::WATER && self.water_beside(idx, x, z) {
            return;
        }
        self.blocks[idx] = new;
        self.note(rule, x, z, row, idx);
        if matches!(above, block::SAND | GRAVEL) {
            self.hold.push(idx);
        }
        if new == block::AIR {
            if above == block::SNOW_LAYER {
                self.blocks[idx + 1] = block::AIR;
            }
            // (as the vanilla carvers: the dirt under a removed grass block becomes the biome's surface block)
            if b == block::GRASS && self.blocks[idx - 1] == block::DIRT {
                self.blocks[idx - 1] = (self.surface_at)(x.wrapping_add(self.base_x), z.wrapping_add(self.base_z));
            }
        }
    }
}

impl Sink<'_> {
    /// Whether one of the four horizontal neighbours of the cell at `idx` (column x, z of the chunk) holds water.
    fn water_beside(&self, idx: usize, x: i32, z: i32) -> bool {
        let (sx, sz) = ((self.col_h * 16) as usize, self.col_h as usize);
        let wet = |i: usize| matches!(self.blocks[i], block::WATER | block::FLOWING_WATER);
        (x > 0 && wet(idx - sx)) || (x < 15 && wet(idx + sx)) || (z > 0 && wet(idx - sz)) || (z < 15 && wet(idx + sz))
    }

    /// Whether the carver may work in the column (its biome list).
    #[inline]
    fn biome_ok(&self, rule: &Rule, x: i32, z: i32) -> bool {
        if let Some(Some(m)) = self.masks.get(rule.idx) {
            if !m.cols[(x | z << 4) as usize] {
                return false;
            }
        }
        match self.biomes {
            Some(b) if !rule.biomes.is_empty() => rule.biomes.contains(&b[(x | z << 4) as usize]),
            _ => true,
        }
    }

    /// The carver made the cell at block index `idx`: record it for its surface rules and its band biome.
    #[inline]
    fn note(&mut self, rule: &Rule, x: i32, z: i32, row: i32, idx: usize) {
        if self.foreign {
            return;
        }
        if rule.record {
            if let Some(v) = self.carved.get_mut(rule.idx) {
                if v.is_empty() {
                    v.resize(self.blocks.len(), 0);
                }
                v[idx] = 1;
            }
        }
        if let (Some(t), Some(tags)) = (rule.tag, self.tags.as_mut()) {
            tags.bump(t, x, z, row);
        }
    }

    /// Sets the cell to `id` whatever it was (not bedrock), inside the carver's rows (shells, linings).
    fn put(&mut self, rule: &Rule, x: i32, z: i32, row: i32, id: u8) {
        if row < 1 || row >= self.col_h - 1 || !self.in_clip(rule, row) || !self.biome_ok(rule, x, z) {
            return;
        }
        let idx = ((x * 16 + z) * self.col_h + row) as usize;
        if self.blocks[idx] != block::BEDROCK {
            self.blocks[idx] = id;
        }
    }

    /// Empties the cell (air, or the fill below the fill level) whatever it was (not bedrock), inside the carver's rows (the hollow of a room).
    fn clear(&mut self, rule: &Rule, x: i32, z: i32, row: i32) {
        if row < 1 || row >= self.col_h - 1 || !self.in_clip(rule, row) || !self.biome_ok(rule, x, z) {
            return;
        }
        let idx = ((x * 16 + z) * self.col_h + row) as usize;
        if self.blocks[idx] == block::BEDROCK {
            return;
        }
        self.blocks[idx] = if row < rule.fill_level { rule.fill } else { rule.new };
        self.note(rule, x, z, row, idx);
        if matches!(self.blocks[idx + 1], block::SAND | GRAVEL) {
            self.hold.push(idx);
        }
    }

    /// Sand or gravel left over a cell a carver emptied would fall at its first update: once every carver ran, such a block becomes sandstone
    /// or stone (as later versions do). A sand block a later carver removed, or a cell a later carver did not leave empty, is left alone, so
    /// the order the carvers ran in does not matter. Only the extra carvers do this; the vanilla carvers' sand floats as it does in 1.6.4.
    fn hold_up(&mut self) {
        let hold = std::mem::take(&mut self.hold);
        for idx in hold {
            if !matches!(self.blocks[idx], block::AIR | block::FLOWING_WATER | block::WATER | block::FLOWING_LAVA | block::LAVA) {
                continue;
            }
            match self.blocks[idx + 1] {
                block::SAND => self.blocks[idx + 1] = block::SANDSTONE,
                GRAVEL => self.blocks[idx + 1] = block::STONE,
                _ => {}
            }
        }
    }

    /// A fluid zone: an air cell below the fill level becomes the fill.
    fn flood(&mut self, rule: &Rule, x: i32, z: i32, row: i32) {
        if row < 1 || row >= self.col_h - 1 || row >= rule.fill_level || !self.in_clip(rule, row) || !self.biome_ok(rule, x, z) {
            return;
        }
        let idx = ((x * 16 + z) * self.col_h + row) as usize;
        if self.blocks[idx] == block::AIR {
            self.blocks[idx] = rule.fill;
            self.note(rule, x, z, row, idx);
        }
    }

    /// Whether the carver's placement leaves it no column of this chunk (it is skipped).
    #[inline]
    fn masked_out(&self, idx: usize) -> bool {
        matches!(self.masks.get(idx), Some(Some(m)) if !m.any)
    }

    #[inline]
    fn in_clip(&self, rule: &Rule, row: i32) -> bool {
        match rule.clip {
            Some((a, b)) => row >= a && row <= b,
            None => true,
        }
    }
}

/// The extra carvers of `k` for the chunk, after the vanilla carvers.
#[cfg(test)]
pub(super) fn carve_extras(seed: i64, k: &CarverConfig, chunk: (i32, i32), blocks: &mut [u8], biomes: Option<&[i32]>, surface_at: SurfaceAt) -> Option<CellTags> {
    carve_extras_owned(seed, k, chunk, blocks, biomes, surface_at, &|_, _| k, 0, true, &[])
}

/// [`carve_extras`] with the regions near the chunk, for the volcano hollows (WG-VOLC).
pub(super) fn carve_extras_anchored(
    seed: i64,
    k: &CarverConfig,
    anchors: &[crate::overworld::RegionAnchor],
    chunk: (i32, i32),
    blocks: &mut [u8],
    biomes: Option<&[i32]>,
    surface_at: SurfaceAt,
) -> Option<CellTags> {
    carve_extras_owned(seed, k, chunk, blocks, biomes, surface_at, &|_, _| k, 0, true, anchors)
}

/// [`carve_extras`] for a caller that wants the band biome cells only (the blocks are thrown away): the surface rules, which cannot change which
/// cells the carvers make, are not applied.
pub(super) fn carve_extras_tags_only(seed: i64, k: &CarverConfig, chunk: (i32, i32), blocks: &mut [u8], biomes: Option<&[i32]>, surface_at: SurfaceAt) -> Option<CellTags> {
    carve_extras_owned(seed, k, chunk, blocks, biomes, surface_at, &|_, _| k, 0, false, &[])
}

/// [`carve_extras`] where the starts may belong to other configs (chunk blending, WG-C3): `owner(sx, sz)` is the config whose carvers the start
/// (sx, sz) runs, `foreign_reach` the widest reach (chunks) of the configs it may answer. The noise caves, which have no starts, are `k`'s.
#[allow(clippy::too_many_arguments)]
pub(super) fn carve_extras_owned<'k>(
    seed: i64,
    k: &'k CarverConfig,
    chunk: (i32, i32),
    blocks: &mut [u8],
    biomes: Option<&[i32]>,
    surface_at: SurfaceAt,
    owner: &dyn Fn(i32, i32) -> &'k CarverConfig,
    foreign_reach: i32,
    rules: bool,
    anchors: &[crate::overworld::RegionAnchor],
) -> Option<CellTags> {
    let col_h = (blocks.len() / 256) as i32;
    let want_tags = k.extra.iter().any(|e| e.enabled && e.band_biome.is_some());
    let mut sink = Sink {
        blocks,
        col_h,
        base_x: chunk.0.wrapping_mul(16),
        base_z: chunk.1.wrapping_mul(16),
        biomes,
        surface_at,
        carved: if rules { vec![Vec::new(); k.extra.len()] } else { Vec::new() },
        tags: want_tags.then(|| Tags::new(col_h)),
        foreign: false,
        masks: Vec::new(),
        anchors,
        hold: Vec::new(),
    };
    let seed = seed as u64;
    sink.masks = placement::build_masks(seed, &k.extra, sink.base_x, sink.base_z);
    let mut foreign_masks: Vec<(usize, Vec<Option<placement::ColMask>>)> = Vec::new();
    // the carvers that are a function of the position (and not of starts)
    for (idx, e) in k.extra.iter().enumerate() {
        if !e.enabled || sink.masked_out(idx) {
            continue;
        }
        match e.kind {
            ExtraKind::NoiseCaves => noise_caves(seed, idx, e, &mut sink),
            ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Sheets | ExtraKind::Recipe => fields::carve_field(seed, idx, e, &mut sink),
            ExtraKind::Tubes => worms::tubes(seed, idx, e, &mut sink),
            ExtraKind::Stamps => stamps::carve(seed, idx, e, &mut sink),
            ExtraKind::Cavity => cavity::carve(idx, e, &mut sink),
            _ => {}
        }
    }
    let widest = k.extra.iter().filter(|e| e.enabled).map(|e| e.reach_chunks()).max().unwrap_or(0).max(foreign_reach);
    if widest > 0 {
        for sx in chunk.0.wrapping_sub(widest)..=chunk.0.wrapping_add(widest) {
            for sz in chunk.1.wrapping_sub(widest)..=chunk.1.wrapping_add(widest) {
                let cfg = owner(sx, sz);
                sink.foreign = !std::ptr::eq(cfg, k);
                // (another config's carvers have their own list, so their own masks)
                let swapped = sink.foreign.then(|| {
                    let key = cfg as *const CarverConfig as usize;
                    let at = foreign_masks.iter().position(|f| f.0 == key).unwrap_or_else(|| {
                        foreign_masks.push((key, placement::build_masks(seed, &cfg.extra, sink.base_x, sink.base_z)));
                        foreign_masks.len() - 1
                    });
                    std::mem::swap(&mut sink.masks, &mut foreign_masks[at].1);
                    at
                });
                let (dx, dz) = (sx.wrapping_sub(chunk.0).abs(), sz.wrapping_sub(chunk.1).abs());
                for (idx, e) in cfg.extra.iter().enumerate() {
                    if !e.enabled || dx.max(dz) > e.reach_chunks() || sink.masked_out(idx) {
                        continue;
                    }
                    match e.kind {
                        ExtraKind::Caverns => caverns(seed, idx, e, (sx, sz), &mut sink),
                        ExtraKind::Shafts => shafts(seed, idx, e, (sx, sz), &mut sink),
                        ExtraKind::Rifts => worms::rifts(seed, idx, e, (sx, sz), &mut sink),
                        ExtraKind::Geode => geode::geodes(seed, idx, e, (sx, sz), &mut sink),
                        _ => {}
                    }
                }
                if let Some(at) = swapped {
                    std::mem::swap(&mut sink.masks, &mut foreign_masks[at].1);
                }
            }
        }
        sink.foreign = false;
    }
    // fluid zones fill the air the carvers before them left, then the surface rules
    for (idx, e) in k.extra.iter().enumerate() {
        if e.enabled && e.kind == ExtraKind::FluidZone && !sink.masked_out(idx) {
            fields::flood_zone(seed, idx, e, &mut sink);
        }
    }
    sink.hold_up();
    for (idx, e) in k.extra.iter().enumerate() {
        if rules && e.enabled && !e.rules.is_empty() {
            rules::apply(seed, idx, e, &mut sink);
        }
    }
    sink.tags.take().and_then(Tags::finish)
}

/// Large caverns started in chunk `start`, clipped to the sink's chunk.
fn caverns(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_CAVERN, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e, idx);
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
        let y = e.min_y + r.next_int_bounded((e.max_y - e.min_y + 1).max(1));
        let rx = e.size * (0.75 + 0.5 * r.next_double());
        let rz = e.size * (0.75 + 0.5 * r.next_double());
        let ry = (rx + rz) * 0.5 * (0.3 + 0.25 * r.next_double());
        let shape = hash(r.next_long() as u64, SALT_SHAPE, idx as i32, 0, 0);
        carve_blob(&rule, sink, shape, (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5), (rx, ry, rz));
    }
}

/// One cavern: an ellipsoid with a flatter floor whose wall is pushed in and out by noise.
fn carve_blob(rule: &Rule, sink: &mut Sink, shape: u64, (cx, cy, cz): (f64, f64, f64), (rx, ry, rz): (f64, f64, f64)) {
    // (a cell is inside where d2 < 0.7 ..= 1.3, so no cell lies further than sqrt(1.3) radii from the centre)
    const EDGE: f64 = 1.15;
    let x0 = (floor_d(cx - rx * EDGE).wrapping_sub(sink.base_x)).max(0);
    let x1 = (floor_d(cx + rx * EDGE).wrapping_sub(sink.base_x)).min(15);
    let z0 = (floor_d(cz - rz * EDGE).wrapping_sub(sink.base_z)).max(0);
    let z1 = (floor_d(cz + rz * EDGE).wrapping_sub(sink.base_z)).min(15);
    let y0 = floor_d(cy - ry * EDGE).max(1);
    let y1 = floor_d(cy + ry * EDGE).min(sink.col_h - 2);
    if x0 > x1 || z0 > z1 || y0 > y1 {
        return;
    }
    // the wall noise: smooth value noise on a lattice of 6 blocks, its nodes hashed once for the box, interpolated per cell
    const SCALE: f64 = 6.0;
    let axis = |from: i32, to: i32, world: &dyn Fn(i32) -> i32| -> (i32, Vec<(usize, f64)>) {
        let first = floor_d(world(from) as f64 / SCALE);
        let v = (from..=to)
            .map(|c| {
                let f = world(c) as f64 / SCALE;
                let i = floor_d(f);
                ((i - first) as usize, smooth(f - i as f64))
            })
            .collect();
        (first, v)
    };
    let (bx, bz) = (sink.base_x, sink.base_z);
    let (fx, ax) = axis(x0, x1, &|x| x.wrapping_add(bx));
    let (fz, az) = axis(z0, z1, &|z| z.wrapping_add(bz));
    let (fy, ay) = axis(y0, y1, &|y| y);
    let (nx, nz, ny) = (ax.last().map_or(0, |p| p.0) + 2, az.last().map_or(0, |p| p.0) + 2, ay.last().map_or(0, |p| p.0) + 2);
    let mut nodes = vec![0f64; nx * ny * nz];
    for i in 0..nx {
        for j in 0..ny {
            for k in 0..nz {
                nodes[(i * nz + k) * ny + j] = unit(hash(shape, SALT_SHAPE, fx + i as i32, fy + j as i32, fz + k as i32));
            }
        }
    }
    let node = |i: usize, j: usize, k: usize| nodes[(i * nz + k) * ny + j];
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    for x in x0..=x1 {
        let dx = ((x.wrapping_add(bx)) as f64 + 0.5 - cx) / rx;
        if dx * dx >= 1.3 {
            continue;
        }
        let (ix, sx) = ax[(x - x0) as usize];
        for z in z0..=z1 {
            let dz = ((z.wrapping_add(bz)) as f64 + 0.5 - cz) / rz;
            let dxz = dx * dx + dz * dz;
            if dxz >= 1.3 {
                continue;
            }
            let (iz, sz) = az[(z - z0) as usize];
            for row in y0..=y1 {
                let mut dy = (row as f64 + 0.5 - cy) / ry;
                if dy < 0.0 {
                    dy *= 1.5;
                }
                let d2 = dxz + dy * dy;
                if d2 >= 1.3 {
                    continue;
                }
                // (the wall: noise moves the threshold between 0.7 and 1.3 of the ellipsoid)
                let (iy, sy) = ay[(row - y0) as usize];
                let c00 = l(node(ix, iy, iz), node(ix + 1, iy, iz), sx);
                let c10 = l(node(ix, iy + 1, iz), node(ix + 1, iy + 1, iz), sx);
                let c01 = l(node(ix, iy, iz + 1), node(ix + 1, iy, iz + 1), sx);
                let c11 = l(node(ix, iy + 1, iz + 1), node(ix + 1, iy + 1, iz + 1), sx);
                let n = l(l(c00, c10, sy), l(c01, c11, sy), sz);
                if d2 < 1.0 + 0.6 * (n - 0.5) {
                    sink.carve(rule, x, z, row);
                }
            }
        }
    }
}

/// Vertical shafts started in chunk `start`, clipped to the sink's chunk.
fn shafts(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_SHAFT, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e, idx);
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let span = e.max_y - e.min_y + 1;
        let y_lo = e.min_y + r.next_int_bounded((span / 3).max(1));
        let y_hi = (y_lo + 24 + r.next_int_bounded(48)).min(e.max_y);
        let radius = e.size * (0.8 + 0.4 * r.next_double());
        let (tx, tz) = ((r.next_double() - 0.5) * 0.24, (r.next_double() - 0.5) * 0.24);
        let shape = hash(r.next_long() as u64, SALT_SHAPE, idx as i32, 1, 0);
        for row in y_lo.max(1)..=y_hi.min(sink.col_h - 2) {
            let t = (row - y_lo) as f64;
            // a wobble of up to one block, a width that breathes by a third, rounded ends
            let wob = |salt: i32| (value3(shape, salt as f64 * 31.0, row as f64, 0.0, 9.0) - 0.5) * 2.0;
            let (px, pz) = (x + tx * t + wob(1), z + tz * t + wob(2));
            let end = ((row - y_lo + 1).min(y_hi - row + 1) as f64 / radius.max(2.0)).min(1.0);
            let rad = radius * (1.0 + 0.66 * (value3(shape, 77.0, row as f64, 5.0, 7.0) - 0.5)) * end.sqrt();
            let x0 = (floor_d(px - rad).wrapping_sub(sink.base_x)).max(0);
            let x1 = (floor_d(px + rad).wrapping_sub(sink.base_x)).min(15);
            let z0 = (floor_d(pz - rad).wrapping_sub(sink.base_z)).max(0);
            let z1 = (floor_d(pz + rad).wrapping_sub(sink.base_z)).min(15);
            for bx in x0..=x1 {
                let dx = (bx.wrapping_add(sink.base_x)) as f64 + 0.5 - px;
                for bz in z0..=z1 {
                    let dz = (bz.wrapping_add(sink.base_z)) as f64 + 0.5 - pz;
                    if dx * dx + dz * dz < rad * rad {
                        sink.carve(&rule, bx, bz, row);
                    }
                }
            }
        }
    }
}

/// Noise caves: cells where two smooth 3D noise fields are both within `t` of zero (the crossing of two noise "sheets" is a winding tunnel).
/// The fields are sampled every second block (from a cache of lattice values) and interpolated; a 2x2x2 cell whose corners cannot reach the
/// threshold is skipped whole.
fn noise_caves(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let lo = e.min_y.max(1);
    let hi = e.max_y.min(sink.col_h - 2);
    if lo > hi {
        return;
    }
    let rule = Rule::of(e, idx);
    let sp = (48.0 / e.frequency).clamp(12.0, 200.0);
    let spy = sp * 0.7;
    let t = (1.2 * e.size / sp).min(0.45);
    let y0 = lo & !1;
    let ny = ((hi - y0) / 2 + 2) as usize;
    let fa = Field::sample(hash(seed, SALT_NOISE, idx as i32, 0, 0), sink.base_x, sink.base_z, y0, ny, sp, spy);
    let fb = Field::sample(hash(seed, SALT_NOISE, idx as i32, 1, 0), sink.base_x, sink.base_z, y0, ny, sp, spy);
    let at = |gx: usize, gz: usize, gy: usize| (gx * 9 + gz) * ny + gy;
    const U: [f32; 2] = [0.25, 0.75];
    let t = t as f32;
    for gx in 0..8 {
        for gz in 0..8 {
            for gy in 0..ny - 1 {
                // the eight corners of the 2x2x2 cell
                let corner = |f: &Field, i: usize| f.v[at(gx + (i & 1), gz + ((i >> 1) & 1), gy + (i >> 2))];
                let (mut amin, mut amax, mut bmin, mut bmax) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                let (mut ac, mut bc) = ([0f32; 8], [0f32; 8]);
                for i in 0..8 {
                    ac[i] = corner(&fa, i);
                    bc[i] = corner(&fb, i);
                    amin = amin.min(ac[i]);
                    amax = amax.max(ac[i]);
                    bmin = bmin.min(bc[i]);
                    bmax = bmax.max(bc[i]);
                }
                if amin >= t || amax <= -t || bmin >= t || bmax <= -t {
                    continue;
                }
                for (k, &w) in U.iter().enumerate() {
                    for (m, &u) in U.iter().enumerate() {
                        for (j, &v) in U.iter().enumerate() {
                            // (x offset k, z offset m, y offset j)
                            let tri = |c: &[f32; 8]| {
                                let l = |a: f32, b: f32, s: f32| a + (b - a) * s;
                                let x00 = l(c[0], c[1], w);
                                let x10 = l(c[2], c[3], w);
                                let x01 = l(c[4], c[5], w);
                                let x11 = l(c[6], c[7], w);
                                // (corner bit 0 = x, bit 1 = z, bit 2 = y)
                                l(l(x00, x10, u), l(x01, x11, u), v)
                            };
                            if tri(&ac).abs() < t && tri(&bc).abs() < t {
                                let row = y0 + 2 * gy as i32 + j as i32;
                                if row >= lo && row <= hi {
                                    sink.carve(&rule, 2 * gx as i32 + k as i32, 2 * gz as i32 + m as i32, row);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A noise field sampled on a 9 x 9 x `ny` grid of points two blocks apart (index `(gx * 9 + gz) * ny + gy`), values in -1..1.
struct Field {
    v: Vec<f32>,
}

impl Field {
    fn sample(seed: u64, base_x: i32, base_z: i32, y0: i32, ny: usize, sp: f64, spy: f64) -> Field {
        // the lattice nodes the grid points lie between
        let axis = |origin: i32, n: usize, step: f64, spacing: f64| -> (i32, Vec<(usize, f32)>) {
            let first = floor_d(origin as f64 / spacing);
            let pts: Vec<(usize, f32)> = (0..n)
                .map(|g| {
                    let f = (origin as f64 + g as f64 * step) / spacing;
                    let i = floor_d(f);
                    ((i - first) as usize, smooth(f - i as f64) as f32)
                })
                .collect();
            (first, pts)
        };
        let (fx, ax) = axis(base_x, 9, 2.0, sp);
        let (fz, az) = axis(base_z, 9, 2.0, sp);
        let (fy, ay) = axis(y0, ny, 2.0, spy);
        let nx = ax.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let nz = az.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let nyl = ay.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let mut nodes = vec![0f32; nx * nz * nyl];
        for i in 0..nx {
            for k in 0..nz {
                for j in 0..nyl {
                    nodes[(i * nz + k) * nyl + j] = (unit(hash(seed, SALT_NOISE, fx + i as i32, fy + j as i32, fz + k as i32)) * 2.0 - 1.0) as f32;
                }
            }
        }
        let node = |i: usize, k: usize, j: usize| nodes[(i * nz + k) * nyl + j];
        let mut v = vec![0f32; 9 * 9 * ny];
        let l = |a: f32, b: f32, s: f32| a + (b - a) * s;
        for (gx, &(ix, sx)) in ax.iter().enumerate() {
            for (gz, &(iz, sz)) in az.iter().enumerate() {
                for (gy, &(iy, sy)) in ay.iter().enumerate() {
                    let x00 = l(node(ix, iz, iy), node(ix + 1, iz, iy), sx);
                    let x10 = l(node(ix, iz, iy + 1), node(ix + 1, iz, iy + 1), sx);
                    let x01 = l(node(ix, iz + 1, iy), node(ix + 1, iz + 1, iy), sx);
                    let x11 = l(node(ix, iz + 1, iy + 1), node(ix + 1, iz + 1, iy + 1), sx);
                    v[(gx * 9 + gz) * ny + gy] = l(l(x00, x10, sy), l(x01, x11, sy), sz);
                }
            }
        }
        Field { v }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stone_chunk(h: usize) -> Vec<u8> {
        vec![block::STONE; 256 * h]
    }

    fn run(k: &CarverConfig, chunk: (i32, i32), h: usize) -> Vec<u8> {
        let mut b = stone_chunk(h);
        carve_extras(12345, k, chunk, &mut b, None, &|_, _| block::GRASS);
        b
    }

    fn cfg(e: ExtraCarver) -> CarverConfig {
        CarverConfig { extra: vec![e], ..CarverConfig::default() }
    }

    /// Audit 2026-11-17 #15: sand and gravel over a cell an extra carver emptied become sandstone and stone once the carvers ran; sand the
    /// carver removed itself, or sand over a cell that is solid again, stays as it is.
    #[test]
    fn sand_and_gravel_over_a_carved_cell_are_held_up() {
        let h = 64usize;
        let mut blocks = stone_chunk(h);
        let at = |x: i32, z: i32, row: i32| ((x * 16 + z) * h as i32 + row) as usize;
        // column (1, 1): sand over row 20; column (2, 2): gravel over row 20; column (3, 3): two sand blocks over row 20, the lower one carved too
        blocks[at(1, 1, 21)] = block::SAND;
        blocks[at(2, 2, 21)] = GRAVEL;
        blocks[at(3, 3, 21)] = block::SAND;
        blocks[at(3, 3, 22)] = block::SAND;
        // column (4, 4): sand over a cell that a later step fills again
        blocks[at(4, 4, 21)] = block::SAND;
        let mut e = ExtraCarver::new(ExtraKind::NoiseCaves, false);
        e.carves = vec![12];
        {
            let mut sink = Sink {
                blocks: &mut blocks,
                col_h: h as i32,
                base_x: 0,
                base_z: 0,
                biomes: None,
                surface_at: &|_, _| block::GRASS,
                carved: Vec::new(),
                tags: None,
                foreign: false,
                masks: Vec::new(),
                anchors: &[],
                hold: Vec::new(),
            };
            let rule = Rule::of(&e, 0);
            for (x, z) in [(1, 1), (2, 2), (3, 3), (4, 4)] {
                sink.carve(&rule, x, z, 20);
            }
            sink.carve(&rule, 3, 3, 21);
            sink.blocks[at(4, 4, 20)] = block::STONE;
            sink.hold_up();
        }
        assert_eq!(blocks[at(1, 1, 20)], block::AIR);
        assert_eq!(blocks[at(1, 1, 21)], block::SANDSTONE, "sand over the hole");
        assert_eq!(blocks[at(2, 2, 21)], block::STONE, "gravel over the hole");
        assert_eq!(blocks[at(3, 3, 21)], block::AIR, "the carver took the lower sand");
        assert_eq!(blocks[at(3, 3, 22)], block::SANDSTONE, "the upper sand is held");
        assert_eq!(blocks[at(4, 4, 21)], block::SAND, "a filled cell holds its sand");
    }

    #[test]
    fn a_noise_cave_carves_a_few_percent_and_is_deterministic() {
        let k = cfg(ExtraCarver::new(ExtraKind::NoiseCaves, false));
        let mut air = 0usize;
        for cx in -2..2 {
            for cz in -2..2 {
                let a = run(&k, (cx, cz), 128);
                assert_eq!(a, run(&k, (cx, cz), 128));
                air += a.iter().filter(|&&b| b == block::AIR).count();
            }
        }
        let share = air as f64 / (16.0 * 256.0 * 128.0);
        assert!((0.003..0.08).contains(&share), "noise caves carve {share}");
    }

    // ------------------------------------------------------------------------------------------------------------------------ WG-CAVES2

    use crate::gen_config::{CaveFace, CaveRule, NoiseLayer, RiftShape};

    const NEW_KINDS: [ExtraKind; 7] = [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe];

    fn idx3(x: usize, z: usize, row: usize) -> usize {
        (x * 16 + z) * 128 + row
    }

    #[test]
    fn the_new_kinds_change_blocks_only_inside_their_rows() {
        let mut list = Vec::new();
        for kind in NEW_KINDS {
            let mut e = ExtraCarver::new(kind, false);
            e.min_y = 20;
            e.max_y = 44;
            match kind {
                ExtraKind::Rifts => e.frequency = 1.0,
                ExtraKind::Geode => e.frequency = 0.5,
                // (sheets come in patches a hundred blocks wide: all of the area, so that a few chunks hold some)
                ExtraKind::Sheets => e.frequency = 1.0,
                _ => {}
            }
            if kind == ExtraKind::Rifts {
                for v in RiftShape::ALL {
                    list.push(ExtraCarver { variant: v, ..e.clone() });
                }
            } else {
                list.push(e);
            }
        }
        for e in list {
            let name = format!("{:?}/{:?}", e.kind, e.variant);
            let k = cfg(e);
            let mut changed = 0usize;
            for cx in -2..2 {
                for cz in -2..2 {
                    let a = run(&k, (cx, cz), 128);
                    for (i, &b) in a.iter().enumerate() {
                        if b != block::STONE {
                            let row = i % 128;
                            assert!((20..=44).contains(&row), "{name} changed row {row}");
                            changed += 1;
                        }
                    }
                    assert_eq!(a, run(&k, (cx, cz), 128), "{name} is deterministic");
                }
            }
            assert!(changed > 200, "{name} changed only {changed} blocks");
        }
    }

    #[test]
    fn the_built_in_kinds_carve_a_sensible_share_of_their_rows() {
        for kind in [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Recipe] {
            let e = ExtraCarver::new(kind, false);
            let (lo, hi) = (e.min_y as usize, e.max_y as usize);
            let reach = if kind == ExtraKind::Sheets { 6 } else { 2 };
            let k = cfg(e);
            let (mut air, mut total) = (0usize, 0usize);
            for cx in -reach..reach {
                for cz in -reach..reach {
                    let a = run(&k, (cx, cz), 128);
                    for col in 0..256 {
                        air += a[col * 128 + lo..=col * 128 + hi].iter().filter(|&&b| b == block::AIR).count();
                        total += hi - lo + 1;
                    }
                }
            }
            let share = air as f64 / total as f64;
            eprintln!("{kind:?}: {:.1} % of rows {lo}..={hi} hollow", share * 100.0);
            assert!((0.002..0.5).contains(&share), "{kind:?} carves {share}");
        }
    }

    #[test]
    fn sheets_are_wide_and_low() {
        let k = cfg(ExtraCarver { frequency: 1.0, ..ExtraCarver::new(ExtraKind::Sheets, false) });
        // the average vertical run of hollow cells in a column against the average horizontal run along x
        let (mut vsum, mut vruns, mut hsum, mut hruns) = (0usize, 0usize, 0usize, 0usize);
        for cx in -3..3 {
            for cz in -3..3 {
                let a = run(&k, (cx, cz), 128);
                for x in 0..16 {
                    for z in 0..16 {
                        let mut run_v = 0;
                        for row in 0..128 {
                            if a[idx3(x, z, row)] == block::AIR {
                                run_v += 1;
                            } else if run_v > 0 {
                                vsum += run_v;
                                vruns += 1;
                                run_v = 0;
                            }
                        }
                    }
                }
                for row in 8..56 {
                    for z in 0..16 {
                        let mut run_h = 0;
                        for x in 0..16 {
                            if a[idx3(x, z, row)] == block::AIR {
                                run_h += 1;
                            } else if run_h > 0 {
                                hsum += run_h;
                                hruns += 1;
                                run_h = 0;
                            }
                        }
                    }
                }
            }
        }
        assert!(vruns > 20 && hruns > 20, "{vruns} {hruns}");
        let (v, h) = (vsum as f64 / vruns as f64, hsum as f64 / hruns as f64);
        eprintln!("sheets: vertical runs {v:.1}, horizontal runs {h:.1}");
        assert!(v < h, "low (vertical {v}) and wide (horizontal {h})");
        assert!(v < 10.0, "low: {v}");
    }

    /// The cells a field carver hollows in an all-stone chunk are exactly the ones its layers say (the field at the grid points, interpolated).
    #[test]
    fn a_field_carver_hollows_exactly_the_cells_its_layers_say() {
        let single = ExtraCarver { recipe: vec![NoiseLayer::blobs(14.0, 0.58)], ..ExtraCarver::new(ExtraKind::Recipe, false) };
        let mut list = vec![ExtraCarver::new(ExtraKind::Cheese, false), ExtraCarver::new(ExtraKind::Noodles, false), ExtraCarver::new(ExtraKind::Sheets, false), ExtraCarver::new(ExtraKind::Recipe, false), single];
        let mut warped = ExtraCarver::new(ExtraKind::Recipe, false);
        warped.recipe[0].warp = 8.0;
        warped.recipe[0].fade_in = Some(crate::gen_config::YFade { from: 6, to: 30 });
        list.push(warped);
        for e in list {
            let layers = e.compiled_layers();
            let (lo, hi) = (e.min_y.max(1), e.max_y.min(126));
            let k = cfg(e.clone());
            let mut hollow_cells = 0;
            for chunk in [(0, 0), (-3, 2), (5, 5), (1, -4)] {
                let a = run(&k, chunk, 128);
                let base = (chunk.0 * 16, chunk.1 * 16);
                for x in 0..16 {
                    for z in 0..16 {
                        for row in 0..128 {
                            let want = row >= lo && row <= hi && fields::reference::hollow(12345, 0, &layers, base, lo & !3, x, z, row);
                            let got = a[idx3(x as usize, z as usize, row as usize)] == block::AIR;
                            assert_eq!(got, want, "{:?} chunk {chunk:?} cell {x},{row},{z}", e.kind);
                            hollow_cells += usize::from(got);
                        }
                    }
                }
            }
            assert!(hollow_cells > 0 || e.kind == ExtraKind::Sheets, "{:?} hollowed nothing in four chunks", e.kind);
        }
    }

    #[test]
    fn a_recipe_of_a_built_in_kinds_layers_is_that_kind() {
        for kind in [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets] {
            let built = ExtraCarver::new(kind, false);
            let recipe = ExtraCarver { kind: ExtraKind::Recipe, recipe: built.compiled_layers(), ..built.clone() };
            let (ka, kb) = (cfg(built), cfg(recipe));
            for chunk in [(0, 0), (1, -2)] {
                assert_eq!(run(&ka, chunk, 128), run(&kb, chunk, 128), "{kind:?}");
            }
        }
    }

    #[test]
    fn tubes_and_rifts_agree_over_chunk_borders() {
        for (name, e) in [
            ("tubes", ExtraCarver::new(ExtraKind::Tubes, false)),
            ("wide rift", ExtraCarver { variant: RiftShape::Wide, frequency: 1.0, size: 3.0, ..ExtraCarver::new(ExtraKind::Rifts, false) }),
            ("narrow rift", ExtraCarver { frequency: 1.0, size: 3.0, ..ExtraCarver::new(ExtraKind::Rifts, false) }),
        ] {
            let k = cfg(e);
            let (mut both, mut one) = (0, 0);
            for cx in -2..2 {
                let (a, b) = (run(&k, (cx, 0), 128), run(&k, (cx + 1, 0), 128));
                for z in 0..16 {
                    for row in 1..127 {
                        match (a[idx3(15, z, row)] == block::AIR, b[idx3(0, z, row)] == block::AIR) {
                            (true, true) => both += 1,
                            (true, false) | (false, true) => one += 1,
                            _ => {}
                        }
                    }
                }
            }
            eprintln!("{name}: border cells hollow on both sides {both}, on one {one}");
            assert!(both > 50 && both > one * 2, "{name} continues over the border: {both} vs {one}");
        }
    }

    #[test]
    fn a_crystal_room_has_a_hollow_a_shell_and_a_lining() {
        let e = ExtraCarver { frequency: 0.6, crystal_chance: 1.0, ..ExtraCarver::new(ExtraKind::Geode, false) };
        let k = cfg(e);
        let (mut shell, mut lining, mut hollow) = (0, 0, 0);
        for cx in -2..2 {
            for cz in -2..2 {
                for &b in &run(&k, (cx, cz), 128) {
                    match b {
                        49 => shell += 1,
                        89 => lining += 1,
                        block::AIR => hollow += 1,
                        _ => {}
                    }
                }
            }
        }
        eprintln!("geodes: shell {shell}, lining {lining}, hollow {hollow}");
        assert!(shell > 500 && lining > 100 && hollow > 1000);
    }

    #[test]
    fn a_fluid_zone_floods_only_air_below_its_level_inside_its_rows() {
        let mut base = stone_chunk(128);
        for col in 0..256 {
            for row in 1..64 {
                base[col * 128 + row] = block::AIR;
            }
        }
        let e = ExtraCarver { frequency: 0.5, min_y: 10, max_y: 50, fill_level: 30, ..ExtraCarver::new(ExtraKind::FluidZone, false) };
        let k = cfg(e);
        let (mut wet, mut dry) = (0, 0);
        for cx in -3..3 {
            let mut b = base.clone();
            carve_extras(12345, &k, (cx, 0), &mut b, None, &|_, _| block::GRASS);
            for (i, (&after, &before)) in b.iter().zip(base.iter()).enumerate() {
                let row = i % 128;
                if after != before {
                    assert_eq!((before, after), (block::AIR, block::WATER));
                    assert!((10..30).contains(&row), "flooded row {row}");
                    wet += 1;
                } else if before == block::AIR && (10..30).contains(&row) {
                    dry += 1;
                }
            }
        }
        eprintln!("fluid zone: {wet} flooded, {dry} dry");
        assert!(wet > 100 && dry > 100, "zones, not everything: {wet} / {dry}");
    }

    fn with_rules(kind: ExtraKind, rules: Vec<CaveRule>) -> (CarverConfig, CarverConfig) {
        let e = ExtraCarver { frequency: 0.3, ..ExtraCarver::new(kind, false) };
        let plain = cfg(e.clone());
        (cfg(ExtraCarver { rules, ..e }), plain)
    }

    #[test]
    fn floor_rules_replace_the_floor_blocks_only() {
        let (ruled, plain) = with_rules(ExtraKind::Cheese, vec![CaveRule::new(13, CaveFace::Floor, 1.0, 1, 126)]);
        let (a, b) = (run(&ruled, (0, 0), 128), run(&plain, (0, 0), 128));
        let mut gravel = 0;
        for x in 0..16 {
            for z in 0..16 {
                for row in 1..127 {
                    let i = idx3(x, z, row);
                    if a[i] != b[i] {
                        assert_eq!((b[i], a[i]), (block::STONE, 13));
                        assert_eq!(b[i + 1], block::AIR, "a floor has cave air over it");
                        gravel += 1;
                    }
                    // every floor was replaced (chance 1)
                    if b[i] == block::STONE && b[i + 1] == block::AIR {
                        assert_eq!(a[i], 13, "floor at {x},{row},{z}");
                    }
                }
            }
        }
        assert!(gravel > 100, "{gravel} floor blocks");
    }

    #[test]
    fn ceiling_wall_and_inside_rules_each_touch_their_own_face() {
        // ceilings: blocks with cave air under them; walls: with cave air beside them; cobwebs inside, under a ceiling
        let (ruled, plain) = with_rules(ExtraKind::Cheese, vec![CaveRule::new(48, CaveFace::Ceiling, 1.0, 1, 126), CaveRule::new(4, CaveFace::Wall, 1.0, 1, 126)]);
        let (a, b) = (run(&ruled, (0, 0), 128), run(&plain, (0, 0), 128));
        let (mut ceilings, mut walls) = (0, 0);
        for x in 0..16usize {
            for z in 0..16usize {
                for row in 1..127usize {
                    let i = idx3(x, z, row);
                    if a[i] == b[i] {
                        continue;
                    }
                    let air_below = b[i - 1] == block::AIR;
                    let air_side = [(x as i32 - 1, z as i32), (x as i32 + 1, z as i32), (x as i32, z as i32 - 1), (x as i32, z as i32 + 1)]
                        .iter()
                        .any(|&(sx, sz)| (0..16).contains(&sx) && (0..16).contains(&sz) && b[idx3(sx as usize, sz as usize, row)] == block::AIR);
                    match a[i] {
                        48 => {
                            assert!(air_below, "a ceiling has air under it");
                            ceilings += 1;
                        }
                        4 => {
                            assert!(air_side, "a wall has air beside it");
                            assert!(!air_below, "(a block with air under it is a ceiling, which the first rule took)");
                            walls += 1;
                        }
                        other => panic!("unexpected block {other}"),
                    }
                }
            }
        }
        assert!(ceilings > 50 && walls > 50, "{ceilings} ceilings, {walls} walls");
        // the inside rule: a cobweb in the air under the ceiling
        let mut cobweb = CaveRule::new(30, CaveFace::Ceiling, 1.0, 1, 126);
        cobweb.inside = true;
        let (ruled, plain) = with_rules(ExtraKind::Cheese, vec![cobweb]);
        let (a, b) = (run(&ruled, (0, 0), 128), run(&plain, (0, 0), 128));
        let mut webs = 0;
        for i in 1..a.len() - 1 {
            if a[i] != b[i] {
                assert_eq!((b[i], a[i]), (block::AIR, 30));
                assert_ne!(b[i + 1], block::AIR, "something solid over a cobweb");
                webs += 1;
            }
        }
        assert!(webs > 50, "{webs} cobwebs");
    }

    #[test]
    fn rules_obey_their_row_range_chance_and_patch_noise() {
        let mut ranged = CaveRule::new(13, CaveFace::Floor, 1.0, 30, 34);
        ranged.threshold = 0.0;
        let (ruled, plain) = with_rules(ExtraKind::Cheese, vec![ranged]);
        let (a, b) = (run(&ruled, (0, 0), 128), run(&plain, (0, 0), 128));
        let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).map(|i| i % 128).collect();
        assert!(!changed.is_empty() && changed.iter().all(|r| (30..=34).contains(r)), "{changed:?}");
        // a chance of one half places about half of the floors
        let (half, _) = with_rules(ExtraKind::Cheese, vec![CaveRule::new(13, CaveFace::Floor, 0.5, 1, 126)]);
        let (full, _) = with_rules(ExtraKind::Cheese, vec![CaveRule::new(13, CaveFace::Floor, 1.0, 1, 126)]);
        let n = |k: &CarverConfig| run(k, (0, 0), 128).iter().filter(|&&x| x == 13).count();
        let (nh, nf) = (n(&half), n(&full));
        assert!(nh as f64 > nf as f64 * 0.35 && (nh as f64) < nf as f64 * 0.65, "{nh} of {nf}");
        // patches: a threshold keeps the rule to patches
        let mut patchy = CaveRule::new(13, CaveFace::Floor, 1.0, 1, 126);
        patchy.threshold = 0.6;
        patchy.scale = 6.0;
        let (patch, _) = with_rules(ExtraKind::Cheese, vec![patchy]);
        let np = n(&patch);
        assert!(np > 0 && (np as f64) < nf as f64 * 0.6, "{np} of {nf}");
    }

    #[test]
    fn a_carver_that_names_a_band_biome_tags_the_cells_it_hollows() {
        let mut e = ExtraCarver::new(ExtraKind::Cheese, false);
        e.band_biome = Some(41);
        let mut b = stone_chunk(128);
        let t = carve_extras(12345, &cfg(e.clone()), (0, 0), &mut b, None, &|_, _| block::GRASS).expect("tags");
        assert!(t.count() > 20, "{} cells", t.count());
        // every tagged cell holds at least 4 blocks of the carver's air, and an untagged one holds fewer than 4 or other carvers' air
        for cy in 0..32 {
            for cz in 0..4 {
                for cx in 0..4 {
                    let mut air = 0;
                    for dy in 0..4 {
                        for dz in 0..4 {
                            for dx in 0..4 {
                                air += usize::from(b[idx3(cx * 4 + dx, cz * 4 + dz, cy * 4 + dy)] == block::AIR);
                            }
                        }
                    }
                    let tag = t.get(cx as i32 * 4, cy as i32 * 4, cz as i32 * 4);
                    assert_eq!(tag.is_some(), air >= 4, "cell {cx},{cy},{cz}: {air} air blocks");
                    assert!(tag.is_none() || tag == Some(41));
                }
            }
        }
        // the tags go into a chunk's biome cells (surface: row = world y; deep: from y -128)
        let mut cells = BiomeCells::new();
        t.apply(&mut cells);
        assert_eq!(cells.cell_count(), t.count());
        let mut deep = BiomeCells::new();
        t.clone().at_y0(-128).apply(&mut deep);
        assert_eq!(deep.cell_count(), t.count());
        assert!(deep.sections().all(|(sy, _)| sy < 0));
        // a carver without a band biome tags nothing
        e.band_biome = None;
        let mut b = stone_chunk(128);
        assert!(carve_extras(12345, &cfg(e), (0, 0), &mut b, None, &|_, _| block::GRASS).is_none());
    }
}

/// `ExtraCarver::carves` (WG-PRESETS-E): the extra blocks a carver may cut.
#[cfg(test)]
mod carves_tests {
    use super::*;

    const SAND: u8 = 12;

    fn run(e: ExtraCarver, filled: u8) -> Vec<Vec<u8>> {
        let k = CarverConfig { extra: vec![e], ..CarverConfig::default() };
        [(0, 0), (0, 1), (1, 0), (1, 1)]
            .iter()
            .map(|&chunk| {
                let mut b = vec![filled; 256 * 128];
                carve_extras(12345, &k, chunk, &mut b, None, &|_, _| block::GRASS);
                b
            })
            .collect()
    }

    fn cheese(carves: Vec<i32>) -> ExtraCarver {
        let mut e = ExtraCarver::new(ExtraKind::Cheese, false);
        e.frequency = 0.5;
        e.carves = carves;
        e
    }

    #[test]
    fn a_carver_cuts_only_stone_dirt_and_grass_unless_it_lists_more() {
        // sand stays whole for a carver without the list (as ever)
        assert!(run(cheese(Vec::new()), SAND).iter().all(|b| b.iter().all(|&c| c == SAND)));
        // with sand in the list the same carver hollows it, and makes nothing but air
        let cut = run(cheese(vec![SAND as i32]), SAND);
        let air: usize = cut.iter().map(|b| b.iter().filter(|&&c| c == block::AIR).count()).sum();
        assert!(air > 200, "{air} cells cut");
        // (sand left over a cut cell is held up as sandstone, see `hold_up`)
        assert!(cut.iter().all(|b| b.iter().all(|&c| c == SAND || c == block::AIR || c == block::SANDSTONE)));
        // the cells are the ones the carver cuts in stone
        let stone = run(cheese(Vec::new()), block::STONE);
        for (a, b) in cut.iter().zip(&stone) {
            assert!(a.iter().zip(b).all(|(x, y)| (*x == block::AIR) == (*y == block::AIR)));
        }
        // deterministic
        assert_eq!(cut, run(cheese(vec![SAND as i32]), SAND));
    }

    #[test]
    fn bedrock_and_fluids_are_never_cut_even_when_listed() {
        for id in [block::BEDROCK, block::WATER, block::FLOWING_WATER, block::LAVA, block::FLOWING_LAVA] {
            let out = run(cheese(vec![id as i32]), id);
            assert!(out.iter().all(|b| b.iter().all(|&c| c == id)), "block {id}");
        }
    }
}
