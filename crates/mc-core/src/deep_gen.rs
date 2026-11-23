//! The deep band's generator (WG-D8, `docs/extensions/worldgen/PLAN.md` section 3, "Below bedrock"): what lies under the vanilla bedrock layer of a
//! world whose bottom is below y 0 (down to -128).
//!
//! **A pure function.** [`DeepGenerator::sections`] depends on the world seed, the chunk position, the config's `deep` section and the bottom of
//! the world, nothing else: no `World`, no neighbouring chunk, no earlier call. That is what lets a section nobody touched go unsaved and be made
//! again on load (`chunk_bands.rs`, "pristine"). Every feature is order-independent: the carvers are vanilla's (a start chunk's tunnels are a
//! function of the start alone, clipped to the chunk asked for), and lava lakes and ore veins are drawn per chunk from a seed of (world seed,
//! chunk) and applied to each of the nine chunks around, so a lake or vein that crosses a border agrees on both sides. Changing any of this changes
//! old worlds' untouched deep sections: such a change must bump `ENGINE_VERSION`, and the frozen hashes in `tests/data/worldgen_frozen.txt` say so.
//!
//! The column is generated as 128 rows (index = y + 128) in the block array layout of the overworld's raw chunks (`(x * 16 + z) * 128 + row`), then
//! cut into the sections of the world's bounds. The stages, in order:
//!
//! 1. stone from the world's bottom up to y -1;
//! 2. the **floor** bedrock at the world's bottom (vanilla's rule upside down: `row - bottom <= nextInt(floor_thickness)`);
//! 3. the **underside of the vanilla bedrock layer**: bedrock reaches down 0 to `ceiling_depth` blocks from y -1, irregularly (smooth value noise mixed
//!    with a per-column hash). The layer at y 0..4 itself belongs to the core band and is never touched;
//! 4. caves and ravines: the overworld's carvers (`overworld::carve_chunk`) with the config's deep carver numbers and their own seed; they carve
//!    stone only, so the bedrock above cannot be breached; cells below the lava level fill with lava;
//! 5. the **stone mix** (WG-F6, `stone_mix`): soft 3D-noise blotches of other blocks in the stone (gravel, dirt, obsidian ...);
//! 6. lava lakes (flat pools with a small dome of air over them) near the bottom;
//! 7. ores, replacing stone.
//!
//! The cave builder (WG-F6) adds to stage 4: the config's extra carvers (large caverns, noise caves, shafts, `overworld::extra_carvers`) run
//! after the caves and ravines, with the deep carvers' liquid; a config that lists none, and has no stone mix, makes the blocks it always made.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use crate::biome::block;
use crate::chunk::Section;
use crate::math_helper::{cos, floor_d, sin};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{DeepConfig, OreDist};

/// Rows of the deep column (8 sections).
pub const ROWS: usize = 128;
/// The y of row 0.
pub const BOTTOM: i32 = -128;

const SALT_FLOOR: u64 = 0x6a09_e667_f3bc_c908;
const SALT_CEIL: u64 = 0xbb67_ae85_84ca_a73b;
const SALT_CEIL_WHITE: u64 = 0x3c6e_f372_fe94_f82b;
const SALT_CARVE: i64 = 0x51ed_270b_a54f_f53a;

/// The seed the deep carvers run with for a world seed (what the Studio's carver map needs to show where a carver's regions lie).
pub fn carve_seed(world_seed: i64) -> i64 {
    world_seed ^ SALT_CARVE
}
const SALT_LAKE: i64 = 0x1f83_d9ab_fb41_bd6b;
const SALT_ORE: i64 = 0x5be0_cd19_137e_2179;
const SALT_MIX: u64 = 0x9b05_688c_2b3e_6c1f;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;

/// splitmix64.
#[inline]
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A hash of (seed, salt, x, z).
#[inline]
fn hash(seed: i64, salt: u64, x: i32, z: i32) -> u64 {
    mix64(mix64(mix64(seed as u64 ^ salt).wrapping_add(x as u32 as u64)).wrapping_add((z as u32 as u64) << 1 | 1))
}

/// 0..1 from a hash.
#[inline]
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth value noise in 0..1 with features about `scale` blocks wide.
fn value_noise(seed: i64, salt: u64, x: i32, z: i32, scale: f64) -> f64 {
    let fx = (x as f64 + 0.5) / scale;
    let fz = (z as f64 + 0.5) / scale;
    let (ix, iz) = (floor_d(fx), floor_d(fz));
    let (tx, tz) = (fx - ix as f64, fz - iz as f64);
    let (sx, sz) = (tx * tx * (3.0 - 2.0 * tx), tz * tz * (3.0 - 2.0 * tz));
    let c = |dx: i32, dz: i32| unit(hash(seed, salt, ix.wrapping_add(dx), iz.wrapping_add(dz)));
    let a = c(0, 0) + (c(1, 0) - c(0, 0)) * sx;
    let b = c(0, 1) + (c(1, 1) - c(0, 1)) * sx;
    a + (b - a) * sz
}

#[inline]
fn at(x: i32, z: i32, row: i32) -> usize {
    ((x * 16 + z) as usize) * ROWS + row as usize
}

/// The generator of one config's deep band for one world.
#[derive(Clone, Debug)]
pub struct DeepGenerator {
    seed: i64,
    cfg: DeepConfig,
    /// The bottom of the world (`WorldBounds::min_y`, -128..=-16): the floor lies here and nothing below is made.
    bottom: i32,
    /// A hash of (seed, bottom, config): what the carve memo is keyed by.
    fingerprint: u64,
    /// Whether the carve of a chunk is shared between [`column`](Self::column) and [`cell_tags`](Self::cell_tags) (only a config with a band
    /// biome carver asks for both).
    memo: bool,
}

/// What a chunk's carve left behind for the other of `column` / `cell_tags`.
enum Kept {
    /// The column after stage 4 (base column and carvers), and the cells: `column` takes it and goes on with stage 5.
    Carved(Vec<u8>, Option<crate::overworld::CellTags>),
    /// The cells only (`column` ran first).
    Tags(Option<crate::overworld::CellTags>),
}

/// The newest carves, oldest first, in [`SHARDS`] lists (by the chunk, so the gen threads working on different chunks rarely share a lock).
/// Output never depends on it: an entry is exactly what the carve would make again.
static MEMO: [std::sync::Mutex<MemoList>; SHARDS] = [const { std::sync::Mutex::new(std::collections::VecDeque::new()) }; SHARDS];
/// The memo's entries, oldest first, by (config fingerprint, cx, cz).
type MemoList = std::collections::VecDeque<((u64, i32, i32), Kept)>;
const SHARDS: usize = 16;
/// The most chunks one shard holds (a `Carved` entry is 32 KiB): 96 in all.
const MEMO_CAP: usize = 96 / SHARDS;

fn memo_lock(key: &(u64, i32, i32)) -> std::sync::MutexGuard<'static, MemoList> {
    let h = (key.1 as u32).wrapping_mul(0x9E37_79B1) ^ (key.2 as u32).wrapping_mul(0x85EB_CA6B);
    MEMO[(h >> 28) as usize % SHARDS].lock().unwrap_or_else(|e| e.into_inner())
}

fn memo_put(key: (u64, i32, i32), kept: Kept) {
    let mut m = memo_lock(&key);
    m.retain(|(k, _)| *k != key);
    m.push_back((key, kept));
    while m.len() > MEMO_CAP {
        m.pop_front();
    }
}

/// How many carves the memo holds now (tests).
#[doc(hidden)]
pub fn memo_entries() -> usize {
    MEMO.iter().map(|m| m.lock().unwrap_or_else(|e| e.into_inner()).len()).sum()
}

impl DeepGenerator {
    pub fn new(seed: i64, cfg: &DeepConfig, bottom: i32) -> Self {
        let bottom = bottom.clamp(BOTTOM, -16);
        let memo = cfg.enabled && cfg.carvers.extra.iter().any(|e| e.enabled && e.band_biome.is_some());
        let fingerprint = if memo {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for b in format!("{seed}|{bottom}|{cfg:?}").bytes() {
                h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
            }
            h
        } else {
            0
        };
        Self { seed, cfg: cfg.clone(), bottom, fingerprint, memo }
    }

    /// The same generator with the carve memo on or off (off: every call works from scratch; the output is the same either way).
    pub fn with_memo(mut self, on: bool) -> Self {
        self.memo = on && self.cfg.enabled && self.cfg.carvers.extra.iter().any(|e| e.enabled && e.band_biome.is_some());
        self
    }

    fn memo_key(&self, cx: i32, cz: i32) -> (u64, i32, i32) {
        (self.fingerprint, cx, cz)
    }

    pub fn config(&self) -> &DeepConfig {
        &self.cfg
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    pub fn bottom(&self) -> i32 {
        self.bottom
    }

    /// Whether this generator makes anything (`deep.enabled`).
    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    /// How far the underside of the bedrock layer reaches below y -1 at a block column (0..=`ceiling_depth`).
    pub fn ceiling_reach(&self, wx: i32, wz: i32) -> i32 {
        let max = self.cfg.ceiling_depth;
        if max <= 0 {
            return 0;
        }
        let s = self.cfg.ceiling_scale;
        let smooth = 0.65 * value_noise(self.seed, SALT_CEIL, wx, wz, s) + 0.35 * value_noise(self.seed, SALT_CEIL, wx.wrapping_add(7919), wz.wrapping_add(104_729), s * 0.5);
        let n = 0.8 * smooth + 0.2 * unit(hash(self.seed, SALT_CEIL_WHITE, wx, wz));
        // (smooth noise hugs 0.5: stretch it so every depth shows up)
        let n = ((n - 0.5) * 2.0 + 0.5).clamp(0.0, 0.999_999);
        (n * (max + 1) as f64) as i32
    }

    /// The 128 rows of the chunk's column of blocks (index `(x * 16 + z) * 128 + (y + 128)`), rows below the world's bottom left as air.
    pub fn column(&self, cx: i32, cz: i32) -> Vec<u8> {
        let ov = self.ruins_overlay(cx, cz);
        self.column_with(cx, cz, ov.as_ref())
    }

    /// STRUCTURES-1: the deep ruins of the chunk (`DeepConfig::ruins`), `None` when the config has none. A pure function of the seed and the chunk.
    fn ruins_overlay(&self, cx: i32, cz: i32) -> Option<crate::structure::ruins::DeepOverlay> {
        (self.cfg.enabled && self.cfg.ruins).then(|| crate::structure::ruins::deep_overlay(self.seed, cx, cz))
    }

    /// Stage 8: the ruins' cells replace what the column holds, except bedrock (the floor and the ceiling are never breached).
    fn apply_ruins(a: &mut [u8], ov: &crate::structure::ruins::DeepOverlay) {
        for &(x, row, z, id, _) in &ov.cells {
            let i = at(x as i32, z as i32, row as i32);
            if a[i] != block::BEDROCK && id <= 255 {
                a[i] = id as u8;
            }
        }
    }

    /// The block entities of the chunk's deep ruins (chests to fill from their loot table, spawners), in world coordinates; empty without ruins.
    pub fn ruin_tiles(&self, cx: i32, cz: i32) -> Vec<crate::structure::ruins::DeepTile> {
        self.ruins_overlay(cx, cz).map(|o| o.tiles).unwrap_or_default()
    }

    fn column_with(&self, cx: i32, cz: i32, ov: Option<&crate::structure::ruins::DeepOverlay>) -> Vec<u8> {
        if !self.cfg.enabled {
            return self.base_column(cx, cz);
        }
        // 1. to 4. (stone, floor, ceiling, then the overworld's carvers; stone only)
        let kept = if self.memo {
            let key = self.memo_key(cx, cz);
            let mut m = memo_lock(&key);
            m.iter().position(|(k, v)| *k == key && matches!(v, Kept::Carved(..))).and_then(|i| m.remove(i)).map(|(_, v)| v)
        } else {
            None
        };
        let mut a = match kept {
            Some(Kept::Carved(a, _)) => a,
            _ => {
                let mut a = self.base_column(cx, cz);
                let tags = self.carve(cx, cz, &mut a, false);
                if self.memo {
                    memo_put(self.memo_key(cx, cz), Kept::Tags(tags));
                }
                a
            }
        };
        // 5. the stone mix, 6. lava lakes, 7. ores
        self.stone_mix(cx, cz, &mut a);
        self.lava_lakes(cx, cz, &mut a);
        self.ores(cx, cz, &mut a);
        // 8. the deep ruins (STRUCTURES-1)
        if let Some(ov) = ov {
            Self::apply_ruins(&mut a, ov);
        }
        a
    }

    /// The band biome cells the deep carvers' extra carvers make in the chunk (WG-CAVES2, `ExtraCarver::band_biome`), for world y -128 up. `None`
    /// when the generator is off or no enabled deep carver names a band biome. The carvers run on the base column (stone, floor, ceiling), as in
    /// [`column`](Self::column), so the cells are the ones that column hollows.
    pub fn cell_tags(&self, cx: i32, cz: i32) -> Option<crate::overworld::CellTags> {
        if !self.cfg.enabled || !self.cfg.carvers.extra.iter().any(|e| e.enabled && e.band_biome.is_some()) {
            return None;
        }
        if self.memo {
            let key = self.memo_key(cx, cz);
            let hit = memo_lock(&key).iter().find(|(k, _)| *k == key).map(|(_, v)| match v {
                Kept::Carved(_, t) | Kept::Tags(t) => t.clone(),
            });
            if let Some(t) = hit {
                return t;
            }
            // (`column` follows for a chunk that is made: keep the whole carve for it)
            let mut a = self.base_column(cx, cz);
            let tags = self.carve(cx, cz, &mut a, false);
            memo_put(key, Kept::Carved(a, tags.clone()));
            return tags;
        }
        let mut a = self.base_column(cx, cz);
        self.carve(cx, cz, &mut a, true)
    }

    /// Stages 1 to 3 of [`column`](Self::column): stone, the floor and the underside of the bedrock layer.
    fn base_column(&self, cx: i32, cz: i32) -> Vec<u8> {
        let mut a = vec![0u8; 16 * 16 * ROWS];
        if !self.cfg.enabled {
            return a;
        }
        let floor_row = self.bottom - BOTTOM;
        // 1. stone
        for x in 0..16 {
            for z in 0..16 {
                let i = at(x, z, floor_row);
                a[i..i + ROWS - floor_row as usize].fill(block::STONE);
            }
        }
        // 2. floor, 3. the underside of the bedrock layer
        let thick = self.cfg.floor_thickness.max(1) as u64;
        for x in 0..16 {
            for z in 0..16 {
                let (wx, wz) = (cx.wrapping_mul(16).wrapping_add(x), cz.wrapping_mul(16).wrapping_add(z));
                let r = (hash(self.seed, SALT_FLOOR, wx, wz) % thick) as i32;
                for k in 0..=r {
                    let row = floor_row + k;
                    if (row as usize) < ROWS {
                        a[at(x, z, row)] = block::BEDROCK;
                    }
                }
                for k in 0..self.ceiling_reach(wx, wz) {
                    let row = ROWS as i32 - 1 - k;
                    if row > floor_row + r {
                        a[at(x, z, row)] = block::BEDROCK;
                    }
                }
            }
        }
        a
    }

    /// Stage 4. `tags_only`: the caller keeps only the band biome cells (the surface rules are skipped).
    fn carve(&self, cx: i32, cz: i32, a: &mut [u8], tags_only: bool) -> Option<crate::overworld::CellTags> {
        let k = &self.cfg.carvers;
        if !k.caves.enabled && !k.ravines.enabled && !k.extra.iter().any(|e| e.enabled) {
            return None;
        }
        if tags_only {
            crate::overworld::carve_chunk_deep_tags_only(self.seed ^ SALT_CARVE, k, cx, cz, a)
        } else {
            crate::overworld::carve_chunk_deep_tagged(self.seed ^ SALT_CARVE, k, cx, cz, a)
        }
    }

    /// Blotches of other blocks in the stone: where a smooth 3D noise (sampled every 4 blocks, interpolated) is above the threshold that makes
    /// `fraction` of the cells, the stone is the entry's block. Entries apply in list order, each only to stone.
    fn stone_mix(&self, cx: i32, cz: i32, a: &mut [u8]) {
        for (i, m) in self.cfg.stone_mix.iter().enumerate() {
            if m.fraction <= 0.0 || !(0..=255).contains(&m.block) {
                continue;
            }
            let (lo, hi) = ((m.min_y - BOTTOM).max(1), (m.max_y - BOTTOM).min(ROWS as i32 - 2));
            if lo > hi {
                continue;
            }
            let t = mix_threshold(m.fraction);
            let g0 = lo >> 2;
            let ny = ((hi >> 2) - g0 + 2) as usize;
            let seed = mix64(hash(self.seed, SALT_MIX, i as i32, 0) ^ SALT_MIX);
            let field = grid3(seed, (cx.wrapping_mul(16), g0 * 4, cz.wrapping_mul(16)), (5, ny, 5), m.scale);
            let id = m.block as u8;
            for x in 0..16usize {
                let (gx, fx) = (x >> 2, ((x & 3) as f32 + 0.5) / 4.0);
                for z in 0..16usize {
                    let (gz, fz) = (z >> 2, ((z & 3) as f32 + 0.5) / 4.0);
                    for row in lo..=hi {
                        let cell = &mut a[at(x as i32, z as i32, row)];
                        if *cell != block::STONE {
                            continue;
                        }
                        let (gy, fy) = (((row >> 2) - g0) as usize, ((row & 3) as f32 + 0.5) / 4.0);
                        let v = |dx: usize, dz: usize, dy: usize| field[((gx + dx) * 5 + gz + dz) * ny + gy + dy];
                        let l = |p: f32, q: f32, s: f32| p + (q - p) * s;
                        let c00 = l(v(0, 0, 0), v(1, 0, 0), fx);
                        let c10 = l(v(0, 0, 1), v(1, 0, 1), fx);
                        let c01 = l(v(0, 1, 0), v(1, 1, 0), fx);
                        let c11 = l(v(0, 1, 1), v(1, 1, 1), fx);
                        if l(l(c00, c10, fy), l(c01, c11, fy), fz) > t {
                            *cell = id;
                        }
                    }
                }
            }
        }
    }

    fn lava_lakes(&self, cx: i32, cz: i32, a: &mut [u8]) {
        let c = &self.cfg;
        if c.lava_lake_chance <= 0.0 {
            return;
        }
        let floor_row = self.bottom - BOTTOM;
        let top_row = c.lava_lake_max_y - BOTTOM;
        let lo = floor_row + 6 + c.floor_thickness;
        for ncx in cx - 1..=cx + 1 {
            for ncz in cz - 1..=cz + 1 {
                let r = JavaRandom::new(mix64(hash(self.seed, SALT_LAKE as u64, ncx, ncz)) as i64);
                if !crate::gen_draw::one_in(&r, c.lava_lake_chance) {
                    continue;
                }
                let lx = ncx.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
                let lz = ncz.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
                let radius = (2 + r.next_int_bounded(c.lava_lake_radius - 1)) as f64;
                let rz = radius * (0.6 + 0.4 * r.next_float() as f64);
                let depth = 2 + r.next_int_bounded(3);
                let span = top_row - lo + 1;
                let cy = lo + if span > 0 { r.next_int_bounded(span) } else { 0 };
                if span <= 0 {
                    continue;
                }
                let up = 3.0;
                let h = depth as f64;
                for x in 0..16 {
                    let wx = cx.wrapping_mul(16).wrapping_add(x);
                    let dx = (wx as f64 + 0.5 - lx as f64) / radius;
                    if dx * dx >= 1.0 {
                        continue;
                    }
                    for z in 0..16 {
                        let wz = cz.wrapping_mul(16).wrapping_add(z);
                        let dz = (wz as f64 + 0.5 - lz as f64) / rz;
                        let dxz = dx * dx + dz * dz;
                        if dxz >= 1.0 {
                            continue;
                        }
                        for row in (cy - depth).max(1)..=(cy + 3).min(ROWS as i32 - 2) {
                            let dy = if row <= cy { (row as f64 + 0.5 - cy as f64) / h } else { (row as f64 + 0.5 - cy as f64) / up };
                            if dxz + dy * dy >= 1.0 {
                                continue;
                            }
                            let cell = &mut a[at(x, z, row)];
                            if row <= cy {
                                if *cell == block::STONE || *cell == block::AIR {
                                    *cell = block::LAVA;
                                }
                            } else if *cell == block::STONE {
                                *cell = block::AIR;
                            }
                        }
                    }
                }
            }
        }
    }

    fn ores(&self, cx: i32, cz: i32, a: &mut [u8]) {
        if self.cfg.ores.is_empty() {
            return;
        }
        for ncx in cx - 1..=cx + 1 {
            for ncz in cz - 1..=cz + 1 {
                let r = JavaRandom::new(mix64(hash(self.seed, SALT_ORE as u64, ncx, ncz)) as i64);
                let (bx, bz) = (ncx.wrapping_mul(16), ncz.wrapping_mul(16));
                for ore in &self.cfg.ores {
                    if ore.is_extended() {
                        self.ore_g1(cx, cz, (bx, bz), &r, ore, a);
                        continue;
                    }
                    for _ in 0..crate::gen_draw::count(&r, ore.count) {
                        let vx = bx.wrapping_add(r.next_int_bounded(16));
                        let vy = match ore.dist {
                            OreDist::Linear => r.next_int_bounded(ore.max_y - ore.min_y) + ore.min_y,
                            OreDist::Triangular => r.next_int_bounded(ore.max_y) + r.next_int_bounded(ore.max_y) + (ore.min_y - ore.max_y),
                        };
                        let vz = bz.wrapping_add(r.next_int_bounded(16));
                        vein(a, &r, (cx, cz), (vx, vy - BOTTOM, vz), ore.size, ore.block as u8);
                    }
                }
            }
        }
    }

    /// WG-G1: the veins of one ore with a height curve and / or exposure multipliers, drawn for the neighbour chunk whose corner is `(bx, bz)` and applied to
    /// the chunk `(cx, cz)`. Attempts are `count * max(exposed, hidden)`, the height comes from the curve (one `nextDouble`) or the `dist`.
    fn ore_g1(&self, cx: i32, cz: i32, (bx, bz): (i32, i32), r: &JavaRandom, ore: &mc_worldgen_config::OreSpec, a: &mut [u8]) {
        let table = ore.curve_table();
        for _ in 0..crate::gen_draw::count(r, ore.attempts()) {
            let vx = bx.wrapping_add(r.next_int_bounded(16));
            let vy = match &table {
                Some(t) => t.draw(r.next_double()),
                None => match ore.dist {
                    OreDist::Linear => r.next_int_bounded(ore.max_y - ore.min_y) + ore.min_y,
                    OreDist::Triangular => r.next_int_bounded(ore.max_y) + r.next_int_bounded(ore.max_y) + (ore.min_y - ore.max_y),
                },
            };
            let vz = bz.wrapping_add(r.next_int_bounded(16));
            match &ore.exposure {
                Some(e) => vein_exposed(a, r, (cx, cz), (vx, vy - BOTTOM, vz), ore.size, ore.block as u8, e),
                None => vein(a, r, (cx, cz), (vx, vy - BOTTOM, vz), ore.size, ore.block as u8),
            }
        }
    }

    /// The sections of the chunk's deep band inside the world's bounds, bottom to top, as `(signed section index, section)`. Sky light is zero,
    /// block light zero (the band's light is computed when it loads). Empty when the generator is off.
    pub fn sections(&self, cx: i32, cz: i32, has_sky_light: bool) -> Vec<(i32, Section)> {
        if !self.cfg.enabled {
            return Vec::new();
        }
        let ov = self.ruins_overlay(cx, cz);
        let col = self.column_with(cx, cz, ov.as_ref());
        let first = self.bottom >> 4;
        (first..0)
            .map(|sy| {
                let row0 = (sy << 4) - BOTTOM;
                let mut blocks = vec![0u8; 4096];
                for x in 0..16 {
                    for z in 0..16 {
                        let src = &col[at(x, z, row0)..at(x, z, row0) + 16];
                        for (y, &b) in src.iter().enumerate() {
                            blocks[y << 8 | (z as usize) << 4 | x as usize] = b;
                        }
                    }
                }
                let mut s = Section::from_blocks(sy << 4, has_sky_light, blocks);
                // (the ruins' metadata: mossy bricks, facing chests and stairs; only where the block was placed)
                if let Some(ov) = &ov {
                    for &(x, row, z, id, meta) in &ov.cells {
                        let row = row as i32;
                        if meta != 0 && row >= row0 && row < row0 + 16 && col[at(x as i32, z as i32, row)] as u16 == id {
                            s.set_metadata(x as i32, row - row0, z as i32, meta as i32);
                        }
                    }
                }
                (sy, s)
            })
            .collect()
    }
}

/// Whether no block of a vein can lie in the chunk whose corner is `base`: the vein's ellipsoids sit on the line from `(x0, z0)` to `(x1, z1)` and are at
/// most `size / 16 + 0.5` blocks (plus a block of margin) wide on either side of it.
fn vein_misses((x0, x1): (f64, f64), (z0, z1): (f64, f64), size: i32, (base_x, base_z): (i32, i32)) -> bool {
    let reach = size.max(0) as f64 / 16.0 + 1.5;
    let (bx, bz) = (base_x as f64, base_z as f64);
    x0.max(x1) + reach < bx || x0.min(x1) - reach > bx + 15.0 || z0.max(z1) + reach < bz || z0.min(z1) - reach > bz + 15.0
}

/// One ore vein (`WorldGenMinable`'s shape: a chain of ellipsoids along a line), starting at (x, row, z), replacing stone inside the chunk (cx, cz) only.
/// The draws do not depend on the chunk asked for.
fn vein(a: &mut [u8], r: &JavaRandom, (cx, cz): (i32, i32), (x, row, z): (i32, i32, i32), size: i32, id: u8) {
    let angle = r.next_float() * PI_F;
    let x0 = (x as f32 + sin(angle) * size as f32 / 8.0f32) as f64;
    let x1 = (x as f32 - sin(angle) * size as f32 / 8.0f32) as f64;
    let z0 = (z as f32 + cos(angle) * size as f32 / 8.0f32) as f64;
    let z1 = (z as f32 - cos(angle) * size as f32 / 8.0f32) as f64;
    let y0 = (row + r.next_int_bounded(3) - 2) as f64;
    let y1 = (row + r.next_int_bounded(3) - 2) as f64;
    let (base_x, base_z) = (cx.wrapping_mul(16), cz.wrapping_mul(16));
    if vein_misses((x0, x1), (z0, z1), size, (base_x, base_z)) {
        // (no ellipsoid of the vein reaches the chunk: only the draws it makes are needed)
        for _ in 0..=size {
            r.next_double();
        }
        return;
    }
    for i in 0..=size {
        let t = i as f64 / size as f64;
        let (px, py, pz) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, z0 + (z1 - z0) * t);
        let rad = r.next_double() * size as f64 / 16.0;
        let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;
        let w = s as f64 * rad + 1.0;
        let (half, min_x, max_x) = (w / 2.0, floor_d(px - w / 2.0), floor_d(px + w / 2.0));
        let (min_y, max_y) = (floor_d(py - half), floor_d(py + half));
        let (min_z, max_z) = (floor_d(pz - half), floor_d(pz + half));
        for bx in min_x.max(base_x)..=max_x.min(base_x + 15) {
            let dx = (bx as f64 + 0.5 - px) / half;
            if dx * dx >= 1.0 {
                continue;
            }
            for by in min_y.max(1)..=max_y.min(ROWS as i32 - 2) {
                let dy = (by as f64 + 0.5 - py) / half;
                if dx * dx + dy * dy >= 1.0 {
                    continue;
                }
                for bz in min_z.max(base_z)..=max_z.min(base_z + 15) {
                    let dz = (bz as f64 + 0.5 - pz) / half;
                    if dx * dx + dy * dy + dz * dz < 1.0 {
                        let cell = &mut a[at(bx - base_x, bz - base_z, by)];
                        if *cell == block::STONE {
                            *cell = id;
                        }
                    }
                }
            }
        }
    }
}

/// [`vein`] with exposure multipliers (WG-G1). A cell is exposed when a neighbour inside this chunk's column is air (or, with `liquids_count`, a liquid);
/// a neighbour in another chunk is not looked at (the column is made without its neighbours) and counts as solid. A block is kept with probability
/// `multiplier / max`, decided by a hash of the cell and one `nextLong` the vein draws first (when the multipliers differ), so the nine chunks around a
/// vein's start draw the same stream and agree on every cell, and a block that the overlapping ellipsoids visit twice is decided once.
fn vein_exposed(a: &mut [u8], r: &JavaRandom, (cx, cz): (i32, i32), (x, row, z): (i32, i32, i32), size: i32, id: u8, ex: &mc_worldgen_config::OreExposure) {
    let salt = if ex.needs_draw() { r.next_long() as u64 } else { 0 };
    let angle = r.next_float() * PI_F;
    let x0 = (x as f32 + sin(angle) * size as f32 / 8.0f32) as f64;
    let x1 = (x as f32 - sin(angle) * size as f32 / 8.0f32) as f64;
    let z0 = (z as f32 + cos(angle) * size as f32 / 8.0f32) as f64;
    let z1 = (z as f32 - cos(angle) * size as f32 / 8.0f32) as f64;
    let y0 = (row + r.next_int_bounded(3) - 2) as f64;
    let y1 = (row + r.next_int_bounded(3) - 2) as f64;
    let (base_x, base_z) = (cx.wrapping_mul(16), cz.wrapping_mul(16));
    if vein_misses((x0, x1), (z0, z1), size, (base_x, base_z)) {
        // (no ellipsoid of the vein reaches the chunk: only the draws it makes are needed)
        for _ in 0..=size {
            r.next_double();
        }
        return;
    }
    let air_at = |a: &[u8], lx: i32, lz: i32, row: i32| -> bool {
        (0..16).contains(&lx) && (0..16).contains(&lz) && (0..ROWS as i32).contains(&row) && ex.exposes(i32::from(a[at(lx, lz, row)]))
    };
    for i in 0..=size {
        let t = i as f64 / size as f64;
        let (px, py, pz) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, z0 + (z1 - z0) * t);
        let rad = r.next_double() * size as f64 / 16.0;
        let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;
        let w = s as f64 * rad + 1.0;
        let (half, min_x, max_x) = (w / 2.0, floor_d(px - w / 2.0), floor_d(px + w / 2.0));
        let (min_y, max_y) = (floor_d(py - half), floor_d(py + half));
        let (min_z, max_z) = (floor_d(pz - half), floor_d(pz + half));
        for bx in min_x.max(base_x)..=max_x.min(base_x + 15) {
            let dx = (bx as f64 + 0.5 - px) / half;
            if dx * dx >= 1.0 {
                continue;
            }
            for by in min_y.max(1)..=max_y.min(ROWS as i32 - 2) {
                let dy = (by as f64 + 0.5 - py) / half;
                if dx * dx + dy * dy >= 1.0 {
                    continue;
                }
                for bz in min_z.max(base_z)..=max_z.min(base_z + 15) {
                    let dz = (bz as f64 + 0.5 - pz) / half;
                    if dx * dx + dy * dy + dz * dz >= 1.0 {
                        continue;
                    }
                    let (lx, lz) = (bx - base_x, bz - base_z);
                    if a[at(lx, lz, by)] != block::STONE {
                        continue;
                    }
                    let exposed = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|&(ox, oy, oz)| air_at(a, lx + ox, lz + oz, by + oy));
                    let keep = ex.keep_probability(exposed);
                    if keep >= 1.0 || mc_worldgen_config::cell_unit(salt, bx, by, bz) < keep {
                        a[at(lx, lz, by)] = id;
                    }
                }
            }
        }
    }
}

/// The noise value above which a share `fraction` of the cells lie (the smooth noise of [`grid3`] is close to normal around 0.5).
fn mix_threshold(fraction: f64) -> f32 {
    const SIGMA: f64 = 0.135;
    if fraction >= 0.999 {
        return -1.0;
    }
    let f = fraction.clamp(0.001, 0.999);
    (0.5 - SIGMA * 0.5513 * mc_jvm::det_math::ln(f / (1.0 - f))) as f32
}

/// Smooth 3D value noise (0..1, blotches about `scale` blocks wide) at the points of a grid 4 blocks apart: `n` points from the world position
/// `origin`, index `(gx * n.0... ` as `(ix * n.2 + iz) * n.1 + iy` (x outermost, y innermost).
fn grid3(seed: u64, origin: (i32, i32, i32), n: (usize, usize, usize), scale: f64) -> Vec<f32> {
    let axis = |o: i32, count: usize| -> (i32, Vec<(usize, f32)>) {
        let first = floor_d(o as f64 / scale);
        let pts = (0..count)
            .map(|g| {
                let f = (o as f64 + 4.0 * g as f64) / scale;
                let i = floor_d(f);
                let t = f - i as f64;
                ((i - first) as usize, (t * t * (3.0 - 2.0 * t)) as f32)
            })
            .collect();
        (first, pts)
    };
    let (fx, ax) = axis(origin.0, n.0);
    let (fy, ay) = axis(origin.1, n.1);
    let (fz, az) = axis(origin.2, n.2);
    let (nx, ny, nz) = (ax.iter().map(|p| p.0).max().unwrap_or(0) + 2, ay.iter().map(|p| p.0).max().unwrap_or(0) + 2, az.iter().map(|p| p.0).max().unwrap_or(0) + 2);
    let mut nodes = vec![0f32; nx * ny * nz];
    for i in 0..nx {
        for j in 0..ny {
            for k in 0..nz {
                let h = mix64(mix64(mix64(seed ^ (fx + i as i32) as u32 as u64).wrapping_add((fy + j as i32) as u32 as u64)).wrapping_add((fz + k as i32) as u32 as u64));
                nodes[(i * nz + k) * ny + j] = unit(h) as f32;
            }
        }
    }
    let node = |i: usize, j: usize, k: usize| nodes[(i * nz + k) * ny + j];
    let l = |p: f32, q: f32, s: f32| p + (q - p) * s;
    let mut out = vec![0f32; n.0 * n.1 * n.2];
    for (gx, &(ix, sx)) in ax.iter().enumerate() {
        for (gz, &(iz, sz)) in az.iter().enumerate() {
            for (gy, &(iy, sy)) in ay.iter().enumerate() {
                let x00 = l(node(ix, iy, iz), node(ix + 1, iy, iz), sx);
                let x10 = l(node(ix, iy + 1, iz), node(ix + 1, iy + 1, iz), sx);
                let x01 = l(node(ix, iy, iz + 1), node(ix + 1, iy, iz + 1), sx);
                let x11 = l(node(ix, iy + 1, iz + 1), node(ix + 1, iy + 1, iz + 1), sx);
                out[(gx * n.2 + gz) * n.1 + gy] = l(l(x00, x10, sy), l(x01, x11, sy), sz);
            }
        }
    }
    out
}

/// FNV-1a over the blocks of the sections (the frozen hash of the deep band, `tests/data/worldgen_frozen.txt`).
pub fn sections_hash(sections: &[(i32, Section)], mut h: u64) -> u64 {
    for (sy, s) in sections {
        for b in sy.to_le_bytes().iter().chain(s.blocks.iter()) {
            h = (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// The FNV offset basis.
pub const FNV_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

#[cfg(test)]
mod tests {
    use super::*;

    fn gen() -> DeepGenerator {
        DeepGenerator::new(12345, &DeepConfig::default(), -128)
    }

    #[test]
    fn same_inputs_same_sections() {
        let (a, b) = (gen(), gen());
        let h = |g: &DeepGenerator, cx, cz| sections_hash(&g.sections(cx, cz, true), FNV_BASIS);
        for (cx, cz) in [(0, 0), (-3, 5), (100, -77)] {
            assert_eq!(h(&a, cx, cz), h(&b, cx, cz));
            assert_eq!(h(&a, cx, cz), h(&a, cx, cz), "a second call gives the same sections");
        }
        assert_ne!(h(&a, 0, 0), h(&a, 1, 0));
        assert_ne!(h(&a, 0, 0), sections_hash(&DeepGenerator::new(999, &DeepConfig::default(), -128).sections(0, 0, true), FNV_BASIS));
    }

    #[test]
    fn disabled_makes_nothing() {
        let c = DeepConfig { enabled: false, ..DeepConfig::default() };
        let g = DeepGenerator::new(1, &c, -128);
        assert!(g.sections(0, 0, true).is_empty());
        assert!(g.column(0, 0).iter().all(|&b| b == 0));
    }

    #[test]
    fn floor_at_the_bottom_and_stone_between() {
        let g = gen();
        let col = g.column(2, -4);
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(col[at(x, z, 0)], block::BEDROCK, "the lowest layer is always bedrock");
                let up = (0..ROWS as i32).find(|&r| col[at(x, z, r)] != block::BEDROCK).unwrap();
                assert!((1..=5).contains(&up), "the floor is 1 to {} thick, got {up}", 5);
            }
        }
        let stone = col.iter().filter(|&&b| b == block::STONE).count();
        assert!(stone > col.len() / 2, "mostly stone: {stone}");
    }

    #[test]
    fn the_underside_of_the_bedrock_layer_is_irregular_and_at_most_the_configured_depth() {
        let g = gen();
        let mut seen = [0usize; 4];
        for cx in -2..2 {
            for cz in -2..2 {
                let col = g.column(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        let reach = g.ceiling_reach(cx * 16 + x, cz * 16 + z);
                        assert!((0..=2).contains(&reach));
                        seen[reach as usize] += 1;
                        // bedrock rows exactly where the reach says (nothing else is bedrock up there)
                        for k in 0..3 {
                            let b = col[at(x, z, 127 - k)];
                            assert_eq!(b == block::BEDROCK, k < reach, "row -{} of a column with reach {reach}", k + 1);
                        }
                    }
                }
            }
        }
        assert!(seen[0] > 100 && seen[1] > 100 && seen[2] > 100, "every depth shows up: {seen:?}");
        let flat = DeepGenerator::new(12345, &DeepConfig { ceiling_depth: 0, ..DeepConfig::default() }, -128);
        assert_eq!(flat.ceiling_reach(5, 5), 0);
    }

    #[test]
    fn caves_ores_and_lava_are_there() {
        let g = gen();
        let (mut air, mut lava, mut ore) = (0usize, 0usize, 0usize);
        for cx in -3..3 {
            for cz in -3..3 {
                for b in g.column(cx, cz) {
                    match b {
                        0 => air += 1,
                        10 | 11 => lava += 1,
                        14 | 15 | 16 | 21 | 56 | 73 | 13 => ore += 1,
                        _ => {}
                    }
                }
            }
        }
        // (rows below the floor of the array are not here: the bottom is -128)
        let total = 36.0 * (16 * 16 * ROWS) as f64;
        eprintln!("deep band over 36 chunks: air {:.2} %, lava {:.3} %, ore {:.2} %", air as f64 / total * 100.0, lava as f64 / total * 100.0, ore as f64 / total * 100.0);
        assert!(air > 5000, "caves: {air} air cells");
        assert!(lava > 50, "lava: {lava}");
        assert!(ore > 500, "ores: {ore}");
    }

    #[test]
    fn a_higher_bottom_puts_the_floor_there_and_makes_fewer_sections() {
        let g = DeepGenerator::new(5, &DeepConfig::default(), -64);
        let s = g.sections(0, 0, true);
        assert_eq!(s.iter().map(|(sy, _)| *sy).collect::<Vec<_>>(), vec![-4, -3, -2, -1]);
        assert_eq!(s[0].1.get_block(3, 0, 3), block::BEDROCK as i32);
    }

    #[test]
    fn veins_and_lakes_agree_across_a_chunk_border() {
        // a lake or vein that crosses the border is the same blocks seen from both chunks (drawn per chunk, applied to the nine around)
        let g = gen();
        let a = g.column(0, 0);
        let b = g.column(1, 0);
        let mut both = 0;
        for z in 0..16 {
            for row in 1..127 {
                let (l, r) = (a[at(15, z, row)], b[at(0, z, row)]);
                if l == block::LAVA && r == block::LAVA || (l == 16 && r == 16) {
                    both += 1;
                }
            }
        }
        assert!(both > 0, "liquid and ore continue over the border");
    }
}
