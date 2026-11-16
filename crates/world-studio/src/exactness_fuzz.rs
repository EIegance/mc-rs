//! WG-B7: exactness fuzz. For random but valid `GenConfig`s (every editable field drawn inside its `mc-worldgen-config`
//! validation range, see `random_config`) at random seeds and areas, the World Studio pipeline must equal the server generator:
//! (a) the 2D map samples (`MapEngine`: biome ids and the terrain columns), (b) the raw chunks (`Gen3d` Raw = `generate()`),
//! (c) the populated chunks (`Gen3d` Full = the server's `load_chunk` in the preview's load order).
//!
//! Cases: 25 by default (a fixed stream; a few seconds in release). `WG_FUZZ_CASES=500` runs 500 cases of the same stream,
//! `WG_FUZZ_SEED=<n>` starts another stream. A config the generator refuses ("Already decorating", the vanilla quirk of WG-B4)
//! is skipped for (c) and counted; (a) and (b) are still compared for it. A mismatch prints the config JSON and the first
//! differing block, and fails the test at the end (after every case ran, so the count is complete).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::types::biome;
use mc_worldgen_config::{
    BandBiome, BaseKind, BiomePlacement, BiomeStructures, DecorationExt, FeatureKind, FeatureRule, Placement, TreeKind, TreeWeight, BiomeShaping, Climate, Cliffs, CurveInput, CurvePoint, GenConfig, HeightCurve, NoiseTerm, OreDist, RuleNoise, SurfaceRule,
    Terraces, WorldgenConfig, YRange, Easing, InteriorRise, SummitNoise,
};

use crate::gen3d::{load_order, Gen3d, Msg3, Request};
use crate::map::{columns_of, ChunkRect, Columns, MapEngine};
use crate::voxel::{ChunkBlocks, Kind, CHUNK_BLOCKS};

const DEFAULT_CASES: usize = 25;
const DEFAULT_STREAM: u64 = 0x0B7_F022_5EED;
/// The area of every case: 2 x 2 chunks (the populated ring around it is loaded too, as in the preview).
const AREA: i32 = 2;
/// The generator's own refusal (`populate.rs`, `biome_decorate`): an `assert!` in the server path.
const REFUSED: &str = "Already decorating";

/// splitmix64: a small deterministic stream of test numbers.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % (hi - lo + 1) as u64) as i64
    }

    fn i32(&mut self, lo: i32, hi: i32) -> i32 {
        self.int(lo as i64, hi as i64) as i32
    }

    /// Uniform in `[lo, hi)`.
    fn f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 * (hi - lo)
    }

    /// Log-uniform in `[lo, hi]`: scales that span decades.
    fn log(&mut self, lo: f64, hi: f64) -> f64 {
        (lo.ln() + self.f64(0.0, 1.0) * (hi.ln() - lo.ln())).exp()
    }

    fn chance(&mut self, p: f64) -> bool {
        self.f64(0.0, 1.0) < p
    }

    /// Mostly `lo..=small`, now and then the whole `lo..=hi`: the edges get hit while the per-chunk costs stay small.
    fn skewed(&mut self, lo: i32, small: i32, hi: i32) -> i32 {
        if self.chance(0.8) {
            self.i32(lo, small)
        } else {
            self.i32(lo, hi)
        }
    }

    fn skewed_f64(&mut self, lo: f64, small: f64, hi: f64) -> f64 {
        if self.chance(0.8) {
            self.f64(lo, small)
        } else {
            self.f64(lo, hi)
        }
    }

    /// WG-DEC: a decimal setting. A third of the values get a fraction in steps of 0.05 (`2` -> `2.35`); the rest stay whole, so the
    /// whole-number draw sequence of vanilla is exercised as before. `cap` keeps `v + fraction` inside the validator's upper bound.
    fn dec(&mut self, v: i32, cap: i32) -> f64 {
        if v < cap && self.chance(0.33) {
            v as f64 + self.i32(1, 19) as f64 * 0.05
        } else {
            v as f64
        }
    }

    fn y_range(&mut self) -> YRange {
        let min = self.i32(0, 255);
        YRange::new(min, self.i32(min + 1, 256))
    }

    /// A decorator attempt count: a share of "none" (negative, as vanilla's -999), mostly small, rarely up to 200.
    fn attempts(&mut self) -> f64 {
        let v = match self.int(0, 9) {
            0 => self.i32(-999, -1),
            1..=7 => self.i32(0, 6),
            8 => self.i32(0, 40),
            _ => self.i32(0, 200),
        };
        self.dec(v, 10_000)
    }
}

/// A block id the validator accepts (`is_generatable_block`: 1..=159, 170..=173; WG-B7b).
fn placeable_block(r: &mut Rng) -> i32 {
    loop {
        let id = r.i32(1, 4095);
        if mc_worldgen_config::is_generatable_block(id) {
            return id;
        }
    }
}

/// A random config: every field drawn inside its range in `mc-worldgen-config/src/validate.rs`, then checked with the validator.
/// Kept as they are: a decorator's `biome` and `kind` (the biome class is not an editable value in the app).
/// Every field spans the validator's whole range (WG-B7b closed the gaps the first fuzz found), except decorator attempts, which
/// stop at 200 (10000 is slow per chunk). Sand / clay / gravel patch sizes above 9 only where no biome places that patch (the
/// validator refuses the rest: "Already decorating").
fn random_config(r: &mut Rng) -> GenConfig {
    let mut c = GenConfig::vanilla(match r.int(0, 2) {
        0 => BaseKind::VanillaDefault,
        1 => BaseKind::VanillaLargeBiomes,
        _ => BaseKind::Vanilla11,
    });

    let t = &mut c.terrain;
    t.sea_level = r.i32(0, 255);
    t.octaves = t.octaves.map(|_| r.skewed(1, 8, 32) as usize);
    t.horizontal_scale = r.log(10.0, 5000.0);
    t.vertical_scale = r.log(10.0, 5000.0);
    t.main_xz_div = r.log(1.0, 1000.0);
    t.main_y_div = r.log(1.0, 1000.0);
    t.depth_scale = r.log(10.0, 2000.0);
    t.depth_div = r.log(100.0, 20000.0);
    t.limit_div = r.log(16.0, 2048.0);
    t.main_div = r.log(1.0, 100.0);
    t.kernel_base = r.log(1.0, 100.0) as f32;
    t.kernel_eps = r.log(0.01, 2.0) as f32;
    t.height_weight_offset = r.f64(-4.0, 4.0) as f32;
    t.variation_mul = r.f64(-2.0, 2.0) as f32;
    t.variation_add = r.f64(-2.0, 2.0) as f32;
    t.height_mul = r.f64(-8.0, 8.0) as f32;
    t.height_sub = r.f64(-4.0, 4.0) as f32;
    t.height_div = r.log(0.5, 32.0) as f32;
    t.depth_influence = r.f64(-1.0, 1.0);
    t.falloff = r.skewed_f64(0.0, 40.0, 1000.0);
    t.falloff_below_mult = r.skewed_f64(0.0, 40.0, 1000.0);
    t.top_blend = r.i32(0, 32);
    t.top_value = r.f64(-40.0, 40.0);

    let s = &mut c.surface;
    s.noise_scale = r.log(0.001, 1.0);
    s.depth_div = r.log(0.1, 20.0);
    s.depth_base = r.f64(-10.0, 10.0);
    s.depth_rand = r.f64(0.0, 5.0);
    s.bedrock_thickness = r.skewed(1, 8, 64);
    s.ice_temperature = r.f64(-2.0, 2.0) as f32;
    s.shore_below = r.skewed(0, 8, 64);
    s.shore_above = r.skewed(0, 8, 64);

    let l = &mut c.layers;
    let mut table: Vec<(i32, f64)> = Vec::new();
    for id in 0..=biome::LAST_VANILLA {
        if r.chance(0.5) {
            {
                let w = r.skewed(0, 6, 100);
                table.push((id, r.dec(w, 100_000)));
            }
        }
    }
    if table.is_empty() {
        table.push((biome::PLAINS, 1.0));
    }
    if table.iter().all(|e| e.1 == 0.0) {
        table[0].1 = 1.0;
    }
    l.biome_table = table;
    l.cold_keep = r.i32(0, biome::LAST_VANILLA);
    l.cold_fallback = r.i32(0, biome::LAST_VANILLA);
    l.biome_zooms = r.skewed(0, 3, 8);
    l.zoom_count = r.skewed(0, 6, 10);
    l.river_zoom_extra = r.skewed(0, 3, 8);
    l.island_chance = {
        let v = r.skewed(1, 30, 1_000_000);
        r.dec(v, 1000000)
    };
    l.snowy_chance = {
        let v = r.skewed(1, 8, 1_000_000);
        r.dec(v, 1000000)
    };
    l.mushroom_chance = {
        let v = r.skewed(1, 100, 1_000_000);
        r.dec(v, 1000000)
    };
    l.hills_chance = {
        let v = r.skewed(1, 10, 1_000_000);
        r.dec(v, 1000000)
    };

    let k = &mut c.carvers;
    k.range = r.skewed(2, 3, 16);
    k.lava_level = r.i32(0, 255);
    k.max_y = r.i32(1, 255);
    k.caves.enabled = r.chance(0.8);
    k.caves.count_max = r.skewed(1, 40, 200);
    k.caves.rarity = {
        let v = r.skewed(1, 15, 100_000);
        r.dec(v, 100000000)
    };
    k.caves.y_span = r.i32(1, 256);
    k.caves.y_off = r.i32(1, 256);
    k.caves.room_chance = {
        let v = r.skewed(1, 4, 100_000);
        r.dec(v, 100000000)
    };
    k.caves.extra_tunnels = r.skewed(1, 4, 100);
    k.ravines.enabled = r.chance(0.8);
    k.ravines.rarity = {
        let v = r.skewed(1, 50, 100_000);
        r.dec(v, 100000000)
    };
    k.ravines.y_span = r.i32(1, 256);
    k.ravines.y_off = r.i32(1, 256);
    k.ravines.y_min = r.i32(0, 255);
    k.ravines.height_ratio = r.log(0.2, 10.0);

    for d in c.decorators.iter_mut() {
        d.lily_pad_attempts = r.attempts();
        d.tree_attempts = r.attempts();
        d.flower_attempts = r.attempts();
        d.grass_attempts = r.attempts();
        d.dead_bush_attempts = r.attempts();
        d.mushroom_attempts = r.attempts();
        d.sugarcane_attempts = r.attempts();
        d.cactus_attempts = r.attempts();
        d.gravel_patch_attempts = r.attempts();
        d.sand_patch_attempts = r.attempts();
        d.clay_patch_attempts = r.attempts();
        d.huge_mushroom_attempts = r.attempts();
        d.place_lakes = r.chance(0.5);
    }

    let d = &mut c.decoration;
    d.sand_size = r.skewed(3, 12, 128);
    d.clay_size = r.skewed(3, 12, 128);
    d.gravel_block = placeable_block(r);
    d.gravel_size = r.skewed(3, 12, 128);
    // a patch some biome places must stay inside the loaded chunks (validator: "Already decorating")
    let uses = |f: fn(&mc_worldgen_config::types::BiomeDecorator) -> f64| c.decorators.iter().any(|x| f(x) > 0.0);
    let (us, uc, ug) = (uses(|x| x.sand_patch_attempts), uses(|x| x.clay_patch_attempts), uses(|x| x.gravel_patch_attempts));
    let d = &mut c.decoration;
    if us {
        d.sand_size = r.i32(3, 9);
    }
    if uc {
        d.clay_size = r.i32(3, 9);
    }
    if ug {
        d.gravel_size = r.i32(3, if mc_worldgen_config::placing_reads_neighbours(d.gravel_block) { 7 } else { 9 });
    }
    d.extra_tree_chance = {
        let v = r.skewed(1, 10, 1_000_000);
        r.dec(v, 1000000)
    };
    d.second_flower_chance = {
        let v = r.skewed(1, 4, 1_000_000);
        r.dec(v, 1000000)
    };
    d.flower_y = r.y_range();
    d.grass_y = r.y_range();
    d.dead_bush_y = r.y_range();
    d.lily_pad_y = r.y_range();
    d.mushroom_y = r.y_range();
    d.sugarcane_y = r.y_range();
    d.cactus_y = r.y_range();
    d.pumpkin_y = r.y_range();
    d.extra_sugarcane_attempts = {
        let v = r.skewed(0, 10, 200);
        r.dec(v, 10000)
    };
    d.pumpkin_chance = {
        let v = r.skewed(1, 32, 1_000_000);
        r.dec(v, 1000000)
    };
    d.brown_mushroom_chance = {
        let v = r.skewed(1, 4, 1_000_000);
        r.dec(v, 1000000)
    };
    d.red_mushroom_chance = {
        let v = r.skewed(1, 8, 1_000_000);
        r.dec(v, 1000000)
    };

    for o in c.ores.iter_mut() {
        o.block = placeable_block(r);
        o.size = r.skewed(1, 8, 32);
        o.count = {
            let v = r.skewed(0, 20, 60);
            r.dec(v, 10000)
        };
        // mostly the vanilla distribution, now and then the other one (its own valid range below)
        if r.chance(0.2) {
            o.dist = if o.dist == OreDist::Linear { OreDist::Triangular } else { OreDist::Linear };
        }
        match o.dist {
            OreDist::Linear => {
                o.min_y = r.i32(0, 255);
                o.max_y = r.i32(o.min_y + 1, 256);
            }
            OreDist::Triangular => {
                o.min_y = r.i32(0, 256);
                o.max_y = r.i32(1, 256);
            }
        }
    }

    let e = &mut c.biome_extras;
    e.desert_well_chance = {
        let v = r.skewed(1, 50, 1_000_000);
        r.dec(v, 1000000)
    };
    e.emerald_base = {
        let v = r.skewed(0, 10, 100);
        r.dec(v, 10000)
    };
    e.emerald_extra = r.skewed(1, 10, 100);
    e.emerald_y_span = r.i32(1, 256);
    e.emerald_y_min = r.i32(0, 255);
    e.silverfish_count = {
        let v = r.skewed(0, 10, 100);
        r.dec(v, 10000)
    };
    e.silverfish_size = r.skewed(1, 8, 32);
    e.silverfish_max_y = r.i32(1, 256);
    e.jungle_vines = {
        let v = r.skewed(0, 20, 200);
        r.dec(v, 10000)
    };

    let f = &mut c.features;
    f.water_lake_chance = {
        let v = r.skewed(1, 20, 1_000_000);
        r.dec(v, 1000000)
    };
    f.water_lake_y = r.i32(1, 256);
    f.lava_lake_chance = {
        let v = r.skewed(1, 20, 1_000_000);
        r.dec(v, 1000000)
    };
    f.lava_lake_span = r.i32(1, 256);
    f.lava_lake_off = r.i32(1, 256);
    f.lava_lake_surface = r.i32(0, 255);
    f.lava_lake_surface_chance = {
        let v = r.skewed(1, 10, 1_000_000);
        r.dec(v, 1000000)
    };
    f.dungeon_attempts = {
        let v = r.skewed(0, 20, 100);
        r.dec(v, 1000)
    };
    f.dungeon_y = r.i32(1, 256);
    f.water_spring.count = {
        let v = r.skewed(0, 50, 200);
        r.dec(v, 10000)
    };
    f.water_spring.span = r.i32(1, 256);
    f.water_spring.off = r.i32(1, 256);
    f.lava_spring.count = {
        let v = r.skewed(0, 20, 100);
        r.dec(v, 10000)
    };
    f.lava_spring.span = r.i32(1, 256);
    f.lava_spring.off = r.i32(1, 256);
    f.lava_spring.off2 = r.i32(1, 256);

    let s = &mut c.structures;
    s.mineshaft = r.chance(0.8);
    s.mineshaft_chance = r.skewed_f64(0.0, 0.05, 1.0);
    s.village = r.chance(0.8);
    s.village_gap = r.skewed(0, 8, 1000);
    // the distance must be above the gap and at most 10000 (validate.rs)
    s.village_distance = if r.chance(0.8) { s.village_gap + r.i32(1, 64) } else { r.i32(s.village_gap + 1, 10_000) };
    s.village_size = r.i32(0, 3);
    s.stronghold = r.chance(0.8);
    s.stronghold_count = r.skewed(1, 3, 128) as usize;
    s.stronghold_distance = r.log(1.0, 1000.0);
    s.stronghold_spread = r.skewed(1, 3, 1000);
    s.temple = r.chance(0.8);
    s.surface_ruins = r.chance(0.3);
    s.temple_gap = r.skewed(0, 8, 1000);
    s.temple_distance = if r.chance(0.8) { s.temple_gap + r.i32(1, 64) } else { r.i32(s.temple_gap + 1, 10_000) };
    c
}

/// WG-T2: a random terrain graph (a few noises joined by random nodes, any output mode). It may be invalid; the caller checks the validator.
fn random_terrain_graph(r: &mut Rng) -> mc_worldgen_config::Graph {
    use mc_worldgen_config::{Graph, GraphNode, NodeKind};
    let mut g = Graph::new(Vec::new());
    let add = |g: &mut Graph, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]| -> u16 {
        let id = g.next_id();
        let mut n = GraphNode::new(id, kind);
        n.p = p.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        n.inputs = inputs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        g.nodes.push(n);
        id
    };
    let mut pool = Vec::new();
    for _ in 0..r.i32(1, 3) {
        let p = [("shape", r.i32(0, 2) as f64), ("scale", r.log(16.0, 4096.0)), ("octaves", r.i32(1, 6) as f64), ("amplitude", r.f64(-120.0, 120.0))];
        pool.push(add(&mut g, NodeKind::Noise, &p, &[]));
    }
    pool.push(add(&mut g, NodeKind::BiomeHeight, &[], &[]));
    pool.push(add(&mut g, NodeKind::BiomeRoughness, &[], &[]));
    let k = r.f64(-50.0, 50.0);
    pool.push(add(&mut g, NodeKind::Constant, &[("value", k)], &[]));
    if r.chance(0.3) {
        pool.push(add(&mut g, NodeKind::Cells, &[("scale", r.log(16.0, 4096.0))], &[]));
    }
    for _ in 0..r.i32(2, 12) {
        let pick = |r: &mut Rng, pool: &[u16]| pool[r.i32(0, pool.len() as i32 - 1) as usize];
        let (a, b, c) = (pick(r, &pool), pick(r, &pool), pick(r, &pool));
        let id = match r.i32(0, 11) {
            0 => add(&mut g, NodeKind::Add, &[], &[("a", a), ("b", b)]),
            1 => add(&mut g, NodeKind::Subtract, &[], &[("a", a), ("b", b)]),
            2 => add(&mut g, NodeKind::Multiply, &[], &[("a", a), ("b", b)]),
            3 => add(&mut g, NodeKind::Min, &[], &[("a", a), ("b", b)]),
            4 => add(&mut g, NodeKind::Max, &[], &[("a", a), ("b", b)]),
            5 => add(&mut g, NodeKind::Mix, &[], &[("a", a), ("b", b), ("mask", c)]),
            6 => add(&mut g, NodeKind::Abs, &[], &[("in", a)]),
            7 => add(&mut g, NodeKind::Terrace, &[("step", r.log(2.0, 64.0)), ("smoothness", r.f64(0.0, 1.0)), ("world", r.i32(0, 1) as f64)], &[("in", a)]),
            8 => add(&mut g, NodeKind::HeightMask, &[("lo", r.f64(-50.0, 50.0)), ("hi", r.f64(50.0, 150.0)), ("falloff", r.f64(0.0, 60.0))], &[("in", a)]),
            9 => add(&mut g, NodeKind::NoiseMask, &[("threshold", r.f64(-1.0, 1.0)), ("softness", r.f64(0.05, 1.0))], &[("in", a)]),
            10 => add(&mut g, NodeKind::SlopeMask, &[("lo", r.f64(0.0, 2.0)), ("hi", r.f64(2.0, 10.0)), ("softness", r.f64(0.0, 2.0))], &[("in", pool[0])]),
            _ => add(&mut g, NodeKind::Remap, &[("in_lo", -1.0), ("in_hi", 1.0), ("out_lo", r.f64(-40.0, 0.0)), ("out_hi", r.f64(0.0, 80.0)), ("clamp", r.i32(0, 1) as f64)], &[("in", a)]),
        };
        pool.push(id);
    }
    let last = *pool.last().expect("a pool");
    let mut inputs = vec![("height", last)];
    if r.chance(0.3) {
        let d = add(&mut g, NodeKind::Constant, &[("value", r.f64(0.0, 1.0))], &[]);
        inputs.push(("damp", d));
    }
    if r.chance(0.3) {
        let o = add(&mut g, NodeKind::Constant, &[("value", r.f64(0.0, 2.0))], &[]);
        inputs.push(("overhang", o));
    }
    add(&mut g, NodeKind::OutGround, &[("mode", r.i32(0, 1) as f64)], &inputs);
    g
}

/// WG-T2: a random cave graph (noise nodes joined by random operations).
fn random_cave_graph(r: &mut Rng) -> mc_worldgen_config::Graph {
    use mc_worldgen_config::{Graph, GraphNode, NodeKind};
    let mut g = Graph::new(Vec::new());
    let add = |g: &mut Graph, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]| -> u16 {
        let id = g.next_id();
        let mut n = GraphNode::new(id, kind);
        n.p = p.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        n.inputs = inputs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        g.nodes.push(n);
        id
    };
    let mut pool = Vec::new();
    for _ in 0..r.i32(1, 3) {
        let p = [("scale_x", r.log(4.0, 512.0)), ("scale_y", r.log(4.0, 512.0)), ("scale_z", r.log(4.0, 512.0)), ("octaves", r.i32(1, 4) as f64), ("warp", r.f64(0.0, 64.0))];
        pool.push(add(&mut g, NodeKind::Noise3, &p, &[]));
    }
    pool.push(add(&mut g, NodeKind::Position, &[("axis", 1.0)], &[]));
    for _ in 0..r.i32(2, 10) {
        let pick = |r: &mut Rng, pool: &[u16]| pool[r.i32(0, pool.len() as i32 - 1) as usize];
        let (a, b, c) = (pick(r, &pool), pick(r, &pool), pick(r, &pool));
        let id = match r.i32(0, 8) {
            0 => add(&mut g, NodeKind::Add, &[], &[("a", a), ("b", b)]),
            1 => add(&mut g, NodeKind::Subtract, &[], &[("a", a), ("b", b)]),
            2 => add(&mut g, NodeKind::Multiply, &[], &[("a", a), ("b", b)]),
            3 => add(&mut g, NodeKind::Min, &[], &[("a", a), ("b", b)]),
            4 => add(&mut g, NodeKind::Max, &[], &[("a", a), ("b", b)]),
            5 => add(&mut g, NodeKind::Mix, &[], &[("a", a), ("b", b), ("mask", c)]),
            6 => add(&mut g, NodeKind::Ridge, &[], &[("in", a)]),
            7 => add(&mut g, NodeKind::HeightMask, &[("lo", r.f64(0.0, 1.0)), ("hi", r.f64(1.0, 2.0)), ("falloff", r.f64(0.0, 1.0))], &[("in", a)]),
            _ => add(&mut g, NodeKind::NoiseMask, &[("threshold", r.f64(0.0, 1.0)), ("softness", r.f64(0.05, 0.6))], &[("in", a)]),
        };
        pool.push(id);
    }
    let last = *pool.last().expect("a pool");
    add(&mut g, NodeKind::OutAir, &[], &[("field", last)]);
    g
}

/// WG-F6: the cave builder's fields drawn over their validator ranges: the width factors, the liquid, 1-3 extra carvers (any kind, any fill,
/// sometimes a biome list) on the surface and in the deep band, and a stone mix. Left alone when the draw is not valid together with the config.
fn add_cave_builder(c: &mut GenConfig, r: &mut Rng) -> bool {
    use mc_worldgen_config::{CaveFace, CaveRule, Combine, ExtraCarver, ExtraKind, Fill, NoiseLayer, RiftShape, StoneMix, YFade};
    let fills = [Fill::Air, Fill::Water, Fill::Lava];
    let before = c.clone();
    let extras = |r: &mut Rng, rows: i32, deep: bool| -> Vec<ExtraCarver> {
        (0..r.i32(1, 3))
            .map(|_| {
                // (the volcano hollow, the last kind, needs a region and a tall world: it has its own tests)
                let kind = ExtraKind::ALL[r.i32(0, ExtraKind::ALL.len() as i32 - 2) as usize];
                let (fl, fh) = kind.frequency_range();
                let (sl, sh) = kind.size_range();
                let (a, b) = (r.i32(1, rows - 2), r.i32(1, rows - 2));
                let mut e = ExtraCarver::new(kind, deep);
                e.enabled = r.chance(0.9);
                e.frequency = (r.skewed_f64(fl, (fl + fh) / 4.0, fh) * 100.0).round() / 100.0;
                e.frequency = e.frequency.clamp(fl, fh);
                e.size = (r.f64(sl, sh) * 10.0).round() / 10.0;
                e.size = e.size.clamp(sl, sh);
                e.min_y = a.min(b);
                e.max_y = a.max(b);
                e.fill = fills[r.i32(0, 2) as usize];
                e.fill_level = r.i32(0, rows - 1);
                if !deep && r.chance(0.3) {
                    e.biomes = (0..r.i32(1, 4)).map(|_| r.i32(0, 22)).collect();
                    e.biomes.sort_unstable();
                    e.biomes.dedup();
                }
                // WG-CAVES2: the options of the new kinds, recipes and surface rules over their validator ranges
                let two = |v: f64| (v * 100.0).round() / 100.0;
                if kind == ExtraKind::FluidZone && e.fill == Fill::Air {
                    e.fill = Fill::Water;
                }
                e.pillars = two(r.f64(0.0, 1.0));
                e.scale = if r.chance(0.5) { 0.0 } else { two(r.f64(8.0, 512.0)) };
                e.spacing = if r.chance(0.5) { 0.0 } else { two(r.f64(4.0, 64.0)) };
                e.variant = RiftShape::ALL[r.i32(0, 2) as usize];
                if kind == ExtraKind::Geode {
                    e.shell_block = placeable_block(r);
                    e.shell_thickness = two(r.f64(1.0, 4.0));
                }
                if r.chance(0.5) {
                    e.crystal_block = placeable_block(r);
                    e.crystal_chance = two(r.f64(0.0, 1.0));
                }
                if kind == ExtraKind::Recipe {
                    e.recipe = (0..r.i32(1, 4))
                        .map(|_| {
                            let ramp = |r: &mut Rng| {
                                let a = r.i32(0, rows - 20);
                                YFade { from: a, to: a + r.i32(1, 20) }
                            };
                            NoiseLayer {
                                scale: [two(r.f64(4.0, 200.0)), two(r.f64(4.0, 200.0)), two(r.f64(4.0, 200.0))],
                                octaves: r.i32(1, 4),
                                threshold: two(r.f64(-0.2, 1.2)),
                                gain: two(r.f64(0.1, 10.0)),
                                ridge: r.chance(0.4),
                                warp: two(r.f64(0.0, 30.0)),
                                op: Combine::ALL[r.i32(0, 3) as usize],
                                fade_in: r.chance(0.3).then(|| ramp(r)),
                                fade_out: r.chance(0.3).then(|| ramp(r)),
                            }
                        })
                        .collect();
                }
                e.rules = (0..r.i32(0, 3))
                    .map(|_| {
                        let (a, b) = (r.i32(0, rows - 1), r.i32(0, rows - 1));
                        let mut rule = CaveRule::new(placeable_block(r), CaveFace::ALL[r.i32(0, 3) as usize], two(r.f64(0.0, 1.0)), a.min(b), a.max(b));
                        rule.threshold = if r.chance(0.5) { 0.0 } else { two(r.f64(0.0, 1.0)) };
                        rule.scale = two(r.f64(2.0, 64.0));
                        rule.inside = r.chance(0.2);
                        rule
                    })
                    .collect();
                // (WG-T2) a recipe carver is sometimes the same recipe as a converted node graph, sometimes a random graph
                if e.kind == ExtraKind::Recipe && r.chance(0.6) {
                    let g = if r.chance(0.5) { mc_worldgen_config::Graph::from_layers(&e.recipe) } else { random_cave_graph(r) };
                    if g.problems(mc_worldgen_config::GraphDomain::Cave).is_empty() {
                        e.graph = Some(g);
                        e.recipe.clear();
                    }
                }
                e
            })
            .collect()
    };
    if r.chance(0.7) {
        c.carvers.extra = extras(r, 128, false);
    }
    c.carvers.liquid = fills[r.i32(0, 2) as usize];
    c.carvers.caves.size = (r.f64(0.25, 3.0) * 100.0).round() / 100.0;
    c.carvers.ravines.size = (r.f64(0.25, 3.0) * 100.0).round() / 100.0;
    c.deep.carvers.liquid = fills[r.i32(0, 2) as usize];
    c.deep.carvers.caves.size = (r.f64(0.25, 3.0) * 100.0).round() / 100.0;
    c.deep.carvers.extra = extras(r, 128, true);
    c.deep.stone_mix = (0..r.i32(0, 3))
        .map(|_| {
            let (a, b) = (r.i32(-128, -1), r.i32(-128, -1));
            StoneMix::new(placeable_block(r), (r.f64(0.0, 1.0) * 100.0).round() / 100.0, (r.f64(8.0, 128.0) * 10.0).round() / 10.0, a.min(b), a.max(b))
        })
        .collect();
    if !validity(c).is_empty() {
        *c = before;
        return false;
    }
    true
}

/// WG-F2: puts a custom surface biome with a random shaping toolkit (every part drawn over the validator's whole range) and random surface rules
/// into the config, placed with a weight that makes it most of the land. The config is left alone when the draw is not valid together with it.
fn add_shaped_biome(c: &mut GenConfig, r: &mut Rng) -> bool {
    add_shaped_biome_with(c, r, false)
}

/// [`add_shaped_biome`]; `force_graph` (WG-T2) always gives the biome a node graph (converted from its shaping or random).
fn add_shaped_biome_with(c: &mut GenConfig, r: &mut Rng, force_graph: bool) -> bool {
    // (blocks the rules may name: stone, grass, dirt, sand, gravel, sandstone, clay, ice, snow, netherrack)
    const BLOCKS: [i32; 10] = [1, 2, 3, 12, 13, 24, 82, 79, 80, 87];
    let mut b = BandBiome::frozen_peaks();
    b.name = "fuzz_shaped".into();
    b.id = 40;
    b.decorator.biome = 40;
    b.base_height = Some(r.f64(-1.9, 3.0) as f32);
    b.height_variation = Some(r.f64(0.0, 4.0) as f32);
    let term = |r: &mut Rng| NoiseTerm::new(r.log(16.0, 4096.0) as f32, r.f64(-512.0, 512.0) as f32, r.i32(1, 6));
    let mut s = BiomeShaping::default();
    if r.chance(0.5) {
        s.ridged = Some(term(r));
    }
    if r.chance(0.5) {
        s.billow = Some(term(r));
    }
    if r.chance(0.5) {
        let noise = r.chance(0.5);
        let n = r.i32(1, 6);
        let mut at = if noise { -1.0 } else { r.f64(-100.0, 100.0) };
        let mut offset = r.f64(-100.0, 100.0);
        let mut points = Vec::new();
        for _ in 0..n {
            points.push(CurvePoint { at: at as f32, offset: offset as f32 });
            // (noise points rise through -1..1; a y curve rises by at most 0.9 blocks per block)
            let dx = if noise { 2.0 / (n as f64 + 1.0) } else { r.f64(1.0, 80.0) };
            at += dx;
            offset = if noise { r.f64(-300.0, 300.0) } else { offset + dx * r.f64(-3.0, 0.9) };
        }
        let mut curve = HeightCurve { input: if noise { CurveInput::Noise } else { CurveInput::Y }, scale: r.log(16.0, 4096.0) as f32, octaves: r.i32(1, 6), points, smooth: r.chance(0.5) };
        // (a smooth y curve may be steeper than its segments' slopes: keep it inside the validator's limit)
        if curve.smooth && !noise && (0..curve.points.len().saturating_sub(1)).any(|i| curve.segment_max_slope(i) > 0.94) {
            curve.smooth = false;
        }
        s.height_curve = Some(curve);
    }
    if r.chance(0.5) {
        s.terraces = Some(Terraces { step: r.log(2.0, 64.0) as f32, smoothness: r.f64(0.0, 1.0) as f32 });
    }
    if r.chance(0.5) {
        s.cliffs = Some(Cliffs { scale: r.log(16.0, 4096.0) as f32, height: r.f64(-256.0, 256.0) as f32, threshold: r.f64(0.0, 1.0) as f32, sharpness: r.f64(0.0, 1.0) as f32 });
    }
    if r.chance(0.5) {
        s.overhang = Some(r.f64(0.0, 2.0) as f32);
    }
    let (lo, hi) = (c.terrain.sea_level + 8, c.terrain.max_height.max(128));
    if lo <= hi && r.chance(0.4) {
        s.peak_height = Some(r.i32(lo, hi));
    }
    if r.chance(0.6) {
        s.blend_radius = Some(r.i32(0, 64));
    }
    if r.chance(0.4) {
        // (WG-INTERIOR) a rise over the validator's range: easing, a custom curve, crags, sharpness
        let start = r.f64(0.0, 200.0) as f32;
        let mut rise = InteriorRise::new(start, start + r.f64(4.0, 300.0) as f32, r.f64(-300.0, 300.0) as f32);
        rise.easing = Easing::ALL[r.i32(0, 6) as usize];
        if rise.easing == Easing::Custom {
            rise.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: r.f64(0.1, 0.9) as f32, offset: r.f64(0.0, 1.0) as f32 }, CurvePoint { at: 1.0, offset: 1.0 }];
        }
        if r.chance(0.5) {
            rise.summit = Some(SummitNoise { ridged: r.chance(0.5), scale: r.log(16.0, 4096.0) as f32, amplitude: r.f64(-100.0, 100.0) as f32, octaves: r.i32(1, 6) });
        }
        rise.sharpness = r.chance(0.5).then(|| r.f64(0.0, 1.0) as f32);
        s.interior_rise = Some(rise);
    }
    b.shaping = r.chance(0.9).then_some(s);
    // (WG-T2) a third of the shaped biomes carry their shaping as the converted node graph, some a random graph of their own
    let convert = if force_graph { r.chance(0.5) && b.shaping.is_some() } else { r.chance(0.35) };
    if convert {
        if let Some(sh) = b.shaping.take() {
            b.graph = Some(mc_worldgen_config::Graph::from_shaping(&sh));
            b.shaping = sh.blend_radius.map(|br| BiomeShaping { blend_radius: Some(br), ..Default::default() });
        }
    } else if force_graph || r.chance(0.2) {
        b.shaping = b.shaping.take().map(|sh| BiomeShaping { blend_radius: sh.blend_radius, ..Default::default() });
        b.graph = Some(random_terrain_graph(r));
    }
    for _ in 0..r.i32(0, 3) {
        let mut rule = SurfaceRule::new(BLOCKS[r.i32(0, 9) as usize], BLOCKS[r.i32(0, 9) as usize]);
        if r.chance(0.5) {
            let a = r.i32(-100, 300);
            rule.min_y = Some(a);
            rule.max_y = r.chance(0.5).then(|| a + r.i32(0, 100));
        }
        if r.chance(0.4) {
            let a = r.f64(0.0, 8.0);
            rule.min_slope = Some(a as f32);
            rule.max_slope = r.chance(0.5).then(|| (a + r.f64(0.0, 8.0)) as f32);
        }
        if r.chance(0.3) {
            let a = r.i32(0, 40);
            rule.min_depth = Some(a);
            rule.max_depth = r.chance(0.5).then(|| a + r.i32(0, 40));
        }
        if r.chance(0.4) {
            rule.noise = Some(RuleNoise { scale: r.log(4.0, 4096.0) as f32, octaves: r.i32(1, 6), threshold: r.f64(-1.0, 1.0) as f32, above: r.chance(0.5) });
        }
        b.surface_rules.push(rule);
    }
    // (WG-F4) the decoration toolkit: a tree mix, feature rules over every kind with random heights and ground, and the structure switches
    b.decorator.tree_attempts = r.i32(0, 8) as f64;
    b.decorator.grass_attempts = r.i32(0, 6) as f64;
    if r.chance(0.7) {
        let mut ext = DecorationExt::default();
        if r.chance(0.6) {
            let mut pool: Vec<TreeKind> = TreeKind::ALL.to_vec();
            for _ in 0..r.i32(1, 4) {
                let k = pool.remove(r.i32(0, pool.len() as i32 - 1) as usize);
                ext.trees.push(TreeWeight { tree: k, weight: r.i32(1, 30) as u32 });
            }
        }
        for _ in 0..r.i32(0, 5) {
            let kind = FeatureKind::ALL[r.i32(0, FeatureKind::ALL.len() as i32 - 1) as usize];
            let mut rule = FeatureRule::new(kind, r.f64(0.0, 12.0));
            if r.chance(0.4) {
                let a = r.i32(0, 200);
                rule.y = Some(YRange::new(a, a + r.i32(1, 56)));
            }
            rule.place = [Placement::Anywhere, Placement::Surface, Placement::Underwater][r.i32(0, 2) as usize];
            if kind.takes_block() {
                rule.block = Some(BLOCKS[r.i32(0, 9) as usize]);
            }
            if kind.takes_size() && r.chance(0.6) {
                // (a patch needs 3 or more: its radius is `nextInt(size - 2)`, see the validator)
            rule.size = Some(if kind == FeatureKind::Ore { r.i32(1, 24) } else { r.i32(3, 9) });
            }
            ext.features.push(rule);
        }
        b.decoration = Some(ext);
    }
    b.structures = BiomeStructures { villages: r.chance(0.3), desert_temple: r.chance(0.3), jungle_temple: r.chance(0.3), witch_hut: r.chance(0.3), strongholds: r.chance(0.3) };
    b.colors.fog = r.chance(0.3).then_some(0x112233);
    let mut t = c.clone();
    t.band_biomes.push(b);
    t.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 400.0 });
    let ok = validity(&t).is_empty();
    if ok {
        *c = t;
    }
    ok
}

/// WG-BF1: a band biome (id 41) with a tree mix and 1-5 feature rules over every kind (random heights, ground, blocks, sizes), in the cells of one
/// random band rule (rows above / below, sometimes a minimum terrain surface). Left alone when the draw is not valid together with the config.
fn add_band_features(c: &mut GenConfig, r: &mut Rng) -> bool {
    use mc_worldgen_config::BandRule;
    const BLOCKS: [i32; 6] = [1, 12, 13, 24, 82, 129];
    let mut b = BandBiome::frozen_peaks();
    b.name = "fuzz_band".into();
    b.id = 41;
    b.decorator.biome = 41;
    b.decorator.tree_attempts = r.i32(0, 4) as f64;
    let mut ext = DecorationExt::default();
    if r.chance(0.5) {
        ext.trees.push(TreeWeight { tree: TreeKind::ALL[r.i32(0, TreeKind::ALL.len() as i32 - 1) as usize], weight: r.i32(1, 30) as u32 });
    }
    for _ in 0..r.i32(1, 5) {
        let kind = FeatureKind::ALL[r.i32(0, FeatureKind::ALL.len() as i32 - 1) as usize];
        let mut rule = FeatureRule::new(kind, r.f64(0.0, 12.0));
        if r.chance(0.5) {
            let a = r.i32(0, 200);
            rule.y = Some(YRange::new(a, a + r.i32(1, 56)));
        }
        rule.place = [Placement::Anywhere, Placement::Surface, Placement::Underwater][r.i32(0, 2) as usize];
        if kind.takes_block() {
            rule.block = Some(BLOCKS[r.i32(0, 5) as usize]);
        }
        if kind.takes_size() && r.chance(0.6) {
            // (a patch needs 3 or more: its radius is `nextInt(size - 2)`, see the validator)
            rule.size = Some(if kind == FeatureKind::Ore { r.i32(1, 24) } else { r.i32(3, 9) });
        }
        ext.features.push(rule);
    }
    b.decoration = Some(ext);
    let above = r.i32(0, 120);
    let band = BandRule {
        biome: b.name.clone(),
        below: r.chance(0.5).then(|| above + r.i32(8, 140)),
        above: Some(above),
        where_surface_above: r.chance(0.3).then(|| r.i32(40, 90)),
        parents: Vec::new(),
    };
    let mut t = c.clone();
    t.band_biomes.push(b);
    t.bands.push(band);
    let ok = validity(&t).is_empty();
    if ok {
        *c = t;
    }
    ok
}

/// The config's problems, if any (the fuzz only runs valid configs).
fn validity(cfg: &GenConfig) -> Vec<String> {
    WorldgenConfig::new("wg-b7", BaseKind::VanillaDefault, cfg.clone()).validate().iter().map(|i| i.to_string()).collect()
}

fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into())
}

fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|e| panic_text(&*e))
}

/// The refusal is the vanilla quirk, not a bug: keep its panic message off the test output (other panics still print).
fn quiet_refusals() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !panic_text(info.payload()).contains(REFUSED) {
                prev(info);
            }
        }));
    });
}

/// The first differing block of two chunk arrays, decoded from the layout `x << 11 | z << 7 | y`.
fn first_diff_block(got: &[u8], want: &[u8]) -> String {
    if got.len() != want.len() {
        return format!("length {} vs {}", got.len(), want.len());
    }
    match got.iter().zip(want).position(|(a, b)| a != b) {
        Some(i) => format!("first differing block x={} y={} z={}: got {} want {}", i >> 11, i & 127, (i >> 7) & 15, got[i], want[i]),
        None => "no differing block".into(),
    }
}

/// The first differing column of two biome arrays (`x | z << 4`).
fn first_diff_column(got: &[u8], want: &[u8]) -> String {
    match got.iter().zip(want).position(|(a, b)| a != b) {
        Some(i) => format!("first differing column x={} z={}: got biome {} want {}", i & 15, i >> 4, got[i], want[i]),
        None => "no differing column".into(),
    }
}

/// The server's answer for a chunk: terrain, caves and biomes (`generate`), and the terrain stage's column tops.
struct RawRef {
    raw: RawChunk,
    ground: [u16; 256],
    surface: [u16; 256],
}

/// The server's populated chunks of the area (its own load path, the preview's order, no cache).
fn server_populated(seed: i64, cfg: &Arc<GenConfig>, rect: ChunkRect) -> HashMap<(i32, i32), ChunkBlocks> {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, cfg.clone())));
    world.seed_unpinned(seed);
    for (cx, cz) in load_order(rect) {
        world.load_chunk(cx, cz);
    }
    let mut out = HashMap::new();
    for cz in rect.z0..=rect.z1 {
        for cx in rect.x0..=rect.x1 {
            out.insert((cx, cz), ChunkBlocks::from_chunk(world.chunk(cx, cz).expect("the server loaded the area"), Kind::Full));
        }
    }
    out
}

/// The map's samples of the area through the real `MapEngine` (worker pool, the same inputs as the app gives it).
struct MapSample {
    biomes: [u8; 256],
    ground: [u16; 256],
    surface: [u16; 256],
}

fn map_samples(seed: i64, cfg: &GenConfig, rect: ChunkRect) -> Result<HashMap<(i32, i32), MapSample>, String> {
    let mut e = MapEngine::new(4);
    e.set_inputs(seed, cfg);
    e.want(rect);
    let t = Instant::now();
    while e.pending() > 0 {
        assert!(t.elapsed() < Duration::from_secs(120), "the map did not finish");
        e.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    e.poll();
    if let Some(f) = e.failure.clone() {
        return Err(f);
    }
    let mut out = HashMap::new();
    for cz in rect.z0..=rect.z1 {
        for cx in rect.x0..=rect.x1 {
            let d = e.chunk(cx, cz).ok_or_else(|| format!("the map has no chunk {cx},{cz}"))?;
            let biomes = *d.biomes.as_deref().ok_or_else(|| format!("the map has no biomes for {cx},{cz}"))?;
            let cols: &Columns = d.heights.as_deref().ok_or_else(|| format!("the map has no heights for {cx},{cz}"))?;
            out.insert((cx, cz), MapSample { biomes, ground: cols.ground, surface: cols.surface });
        }
    }
    Ok(out)
}

/// What the preview sent: its raw chunks, its full chunks, and the failure if the job ended in one.
struct Preview {
    raw: HashMap<(i32, i32), Arc<ChunkBlocks>>,
    full: HashMap<(i32, i32), Arc<ChunkBlocks>>,
    failure: Option<String>,
}

fn run_gen3d(req: &Request) -> Preview {
    let mut g = Gen3d::new(4);
    g.update(req);
    let mut p = Preview { raw: HashMap::new(), full: HashMap::new(), failure: None };
    let t = Instant::now();
    while g.running {
        assert!(t.elapsed() < Duration::from_secs(120), "the preview job did not finish");
        for m in g.poll() {
            if let Msg3::Chunk { data, .. } = m {
                let key = (data.cx, data.cz);
                match data.kind {
                    Kind::Raw => {
                        p.raw.insert(key, data);
                    }
                    Kind::Full => {
                        p.full.insert(key, data);
                    }
                    Kind::Far => {}
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    p.failure = g.failure.clone();
    p
}

#[derive(Default)]
struct Tally {
    cases: usize,
    /// Chunk comparisons made (map samples, raw chunks, populated chunks).
    compared: usize,
    refused: usize,
    mismatches: usize,
    /// Cases that carried a shaped custom biome (WG-F2).
    shaped: usize,
    /// Cases that carried cave builder fields (WG-F6).
    caves: usize,
    /// Cases that carried a band biome with feature rules (WG-BF1).
    banded: usize,
}

/// One case: returns the problems found (empty = the pipeline equals the server).
fn check_case(seed: i64, cfg: &GenConfig, cx0: i32, cz0: i32, tally: &mut Tally) -> Vec<String> {
    let mut problems = Vec::new();
    let rect = ChunkRect { x0: cx0, z0: cz0, x1: cx0 + AREA - 1, z1: cz0 + AREA - 1 };
    let cells: Vec<(i32, i32)> = (rect.z0..=rect.z1).flat_map(|cz| (rect.x0..=rect.x1).map(move |cx| (cx, cz))).collect();
    let cfg_arc = Arc::new(cfg.clone());

    // (a) and (b), the server side: the generator's own output for the area
    let server: HashMap<(i32, i32), RawRef> = match guard(|| -> HashMap<(i32, i32), RawRef> {
        let mut g = OverworldGenerator::with_config(seed, cfg_arc.clone());
        cells
            .iter()
            .map(|&(cx, cz)| {
                let raw = g.generate(cx, cz);
                let mut stage0 = vec![0u8; CHUNK_BLOCKS];
                let mut cols = None;
                g.generate_stages(cx, cz, &mut stage0, &mut |s, b| {
                    if s == 0 {
                        cols = Some(columns_of(b));
                    }
                });
                let cols = cols.expect("the terrain stage ran");
                ((cx, cz), RawRef { raw, ground: cols.ground, surface: cols.surface })
            })
            .collect()
    }) {
        Ok(s) => s,
        Err(e) => {
            problems.push(format!("the server generator crashed on a valid config: {e}"));
            return problems;
        }
    };

    // (a) the 2D map samples
    match map_samples(seed, cfg, rect) {
        Err(e) => problems.push(format!("the map engine failed: {e}")),
        Ok(map) => {
            for &c in &cells {
                let (m, s) = (&map[&c], &server[&c]);
                tally.compared += 1;
                if m.biomes != s.raw.biomes {
                    problems.push(format!("map biomes of chunk {},{} differ from the generator: {}", c.0, c.1, first_diff_column(&m.biomes, &s.raw.biomes)));
                }
                if m.ground != s.ground || m.surface != s.surface {
                    problems.push(format!("map heights of chunk {},{} differ from the terrain stage", c.0, c.1));
                }
            }
        }
    }

    // (b) and (c) the preview
    let preview = run_gen3d(&Request { seed, gen: cfg_arc.clone(), cx0, cz0, n: AREA, deep: false, custom: None, detail: crate::dock::Detail::FULL, focus: None });
    for &c in &cells {
        match preview.raw.get(&c) {
            None => problems.push(format!("the preview sent no raw chunk {},{}", c.0, c.1)),
            Some(r) => {
                tally.compared += 1;
                let s = &server[&c].raw;
                if r.ids != s.blocks {
                    problems.push(format!("raw chunk {},{} differs from generate(): {}", c.0, c.1, first_diff_block(&r.ids, &s.blocks)));
                } else if r.biomes != s.biomes {
                    problems.push(format!("raw chunk {},{} biomes differ from generate(): {}", c.0, c.1, first_diff_column(&r.biomes, &s.biomes)));
                }
            }
        }
    }

    // (WG-F6) the deep band of a config with cave builder fields: the preview's deep rows are the deep generator's column
    if !cfg.carvers.extra.is_empty() || !cfg.deep.carvers.extra.is_empty() || !cfg.deep.stone_mix.is_empty() || cfg.carvers.liquid != mc_worldgen_config::Fill::Lava {
        let deep = run_gen3d(&Request { seed, gen: cfg_arc.clone(), cx0, cz0, n: AREA, deep: true, custom: None, detail: crate::dock::Detail::FULL, focus: None });
        let dg = mc_core::deep_gen::DeepGenerator::new(seed, &cfg.deep, mc_core::deep_gen::BOTTOM);
        for &c in &cells {
            match deep.raw.get(&c) {
                None => problems.push(format!("the deep preview sent no raw chunk {},{}", c.0, c.1)),
                Some(d) => {
                    tally.compared += 1;
                    let col = dg.column(c.0, c.1);
                    let nh = d.height();
                    if (0..256).any(|k| d.ids[k * nh..k * nh + 128] != col[k * 128..(k + 1) * 128]) {
                        problems.push(format!("the deep rows of chunk {},{} differ from the deep generator", c.0, c.1));
                    }
                    // and the rows above are the surface chunk
                    let s = &server[&c].raw;
                    if (0..256).any(|k| d.ids[k * nh + 128..(k + 1) * nh] != s.blocks[k * 128..(k + 1) * 128]) {
                        problems.push(format!("the world rows of the deep preview of chunk {},{} differ from generate()", c.0, c.1));
                    }
                }
            }
        }
    }

    match (guard(|| server_populated(seed, &cfg_arc, rect)), &preview.failure) {
        (Err(se), Some(pf)) if se.contains(REFUSED) && pf.contains(REFUSED) => tally.refused += 1,
        (Err(se), pf) if se.contains(REFUSED) => problems.push(format!("the server refused the config ({se}) but the preview did not: {pf:?}")),
        (Err(se), _) => problems.push(format!("the server generator crashed on a valid config: {se}")),
        (Ok(_), Some(pf)) => problems.push(format!("the preview failed where the server did not: {pf}")),
        (Ok(want), None) => {
            for &c in &cells {
                match (preview.full.get(&c), want.get(&c)) {
                    (None, _) => problems.push(format!("the preview sent no populated chunk {},{}", c.0, c.1)),
                    (Some(got), Some(w)) => {
                        tally.compared += 1;
                        if got.ids != w.ids {
                            let diffs: Vec<String> = got
                                .ids
                                .iter()
                                .zip(&w.ids)
                                .enumerate()
                                .filter(|(_, (a, b))| a != b)
                                .take(8)
                                .map(|(i, (a, b))| format!("({},{},{}) {a}/{b}", i >> 11, i & 127, (i >> 7) & 15))
                                .collect();
                            problems.push(format!("populated chunk {},{} differs from the server, first blocks (x,y,z) preview/server: {}", c.0, c.1, diffs.join(" ")));
                        } else if got.meta != w.meta {
                            let at = got.meta.iter().zip(&w.meta).position(|(a, b)| a != b).unwrap_or(0);
                            problems.push(format!("populated chunk {},{} metadata differs from the server at byte {at} (blocks {} and {})", c.0, c.1, 2 * at, 2 * at + 1));
                        }
                    }
                    (Some(_), None) => {}
                }
            }
        }
    }
    problems
}

/// `WG_FUZZ_CASES` / `WG_FUZZ_SEED` from the environment (defaults: 25 cases of the fixed stream).
fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| {
        let v = v.trim();
        match v.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        }
    })
}

#[test]
fn random_configs_match_the_server() {
    quiet_refusals();
    let cases = env_u64("WG_FUZZ_CASES").map(|n| n as usize).unwrap_or(DEFAULT_CASES);
    let stream = env_u64("WG_FUZZ_SEED").unwrap_or(DEFAULT_STREAM);
    // replays one case of the stream (the earlier configs are drawn and skipped, so the case is the same one)
    let only = env_u64("WG_FUZZ_CASE").map(|n| n as usize);
    let mut r = Rng(stream);
    // (the shaped biomes of WG-F2 come from their own stream, so the configs of the stream above are the ones they always were)
    let mut r2 = Rng(stream ^ 0xF2F2_F2F2_F2F2);
    // (and the cave builder of WG-F6 from a third)
    let mut r3 = Rng(stream ^ 0xF6F6_F6F6_F6F6);
    // (and the band biomes with feature rules of WG-BF1 from a fourth)
    let mut r4 = Rng(stream ^ 0xBF1B_F1BF_1BF1);
    let mut tally = Tally::default();
    let t0 = Instant::now();
    for case in 0..cases {
        let mut cfg = random_config(&mut r);
        let shaped = case % 3 == 1 && add_shaped_biome(&mut cfg, &mut r2);
        let caves = case % 3 != 1 && case % 2 == 0 && add_cave_builder(&mut cfg, &mut r3);
        let banded = case % 5 == 2 && add_band_features(&mut cfg, &mut r4);
        let seed = r.next_u64() as i64;
        let cx0 = r.i32(-512, 512);
        let cz0 = r.i32(-512, 512);
        let issues = validity(&cfg);
        assert!(issues.is_empty(), "case {case}: the fuzz made an invalid config: {issues:?}");
        if only.is_some_and(|o| o != case) {
            continue;
        }
        tally.cases += 1;
        tally.shaped += shaped as usize;
        tally.caves += caves as usize;
        tally.banded += banded as usize;
        let problems = check_case(seed, &cfg, cx0, cz0, &mut tally);
        if !problems.is_empty() {
            tally.mismatches += problems.len();
            eprintln!("WG-B7 MISMATCH case {case} (stream {stream:#x}) seed {seed} area {cx0},{cz0} n {AREA}:");
            for p in &problems {
                eprintln!("  {p}");
            }
            eprintln!("  config: {}", serde_json::to_string(&cfg).unwrap_or_default());
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    eprintln!(
        "WG-B7 exactness fuzz: {} cases, {} chunk comparisons (map, raw, populated, deep), {} refused by the generator (population check skipped), {} mismatches, {} cases with a shaped biome (WG-F2), {} with cave builder fields (WG-F6), {} with band feature rules (WG-BF1), {secs:.1} s (stream {stream:#x})",
        tally.cases, tally.compared, tally.refused, tally.mismatches, tally.shaped, tally.caves, tally.banded
    );
    assert!(tally.shaped * 8 >= tally.cases.saturating_sub(2) / 3, "the shaped-biome cases are being skipped");
    assert!(tally.caves * 8 >= tally.cases.saturating_sub(2) / 3, "the cave builder cases are being skipped");
    assert!(tally.banded * 8 >= tally.cases.saturating_sub(2) / 5, "the band feature cases are being skipped");
    assert_eq!(tally.mismatches, 0, "the World Studio pipeline differs from the server generator (see the MISMATCH lines above)");
}

/// WG-T2: configs whose only novelty is node graphs (a surface biome whose ground a converted or a random terrain graph makes, recipe carvers
/// on the surface and in the deep band made by converted or random cave graphs): the Studio's pipeline must equal the server's.
#[test]
fn graph_configs_match_the_server() {
    use mc_worldgen_config::{ExtraCarver, ExtraKind, Fill, Graph, GraphDomain};
    quiet_refusals();
    let cases = env_u64("WG_FUZZ_GRAPH_CASES").map(|n| n as usize).unwrap_or(24);
    let mut r = Rng(0x72A9_5EED);
    let mut tally = Tally::default();
    let (mut terrain_graphs, mut cave_graphs) = (0, 0);
    for case in 0..cases {
        // (the vanilla 128 rows: a taller config needs the tall generator the checks below do not build)
        let mut cfg = GenConfig::vanilla(BaseKind::VanillaDefault);
        if case % 2 == 0 {
            terrain_graphs += usize::from(add_shaped_biome_with(&mut cfg, &mut r, true) && cfg.band_biomes.last().is_some_and(|b| b.graph.is_some()));
        }
        if case % 2 == 1 || case % 4 == 0 {
            let carvers = |deep: bool, r: &mut Rng| -> Vec<ExtraCarver> {
                (0..r.i32(1, 2))
                    .filter_map(|_| {
                        let kind = [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Recipe][r.i32(0, 3) as usize];
                        let mut e = ExtraCarver::new(ExtraKind::Recipe, deep);
                        let g = if r.chance(0.5) { Graph::from_layers(&ExtraCarver::new(kind, deep).compiled_layers()) } else { random_cave_graph(r) };
                        if !g.problems(GraphDomain::Cave).is_empty() {
                            return None;
                        }
                        e.recipe.clear();
                        e.graph = Some(g);
                        e.fill = [Fill::Air, Fill::Water, Fill::Lava][r.i32(0, 2) as usize];
                        let (a, b) = (r.i32(1, 126), r.i32(1, 126));
                        e.min_y = a.min(b);
                        e.max_y = a.max(b);
                        Some(e)
                    })
                    .collect()
            };
            cfg.carvers.extra = carvers(false, &mut r);
            cfg.deep.carvers.extra = carvers(true, &mut r);
            cave_graphs += cfg.carvers.extra.len() + cfg.deep.carvers.extra.len();
        }
        let seed = r.next_u64() as i64;
        let (cx0, cz0) = (r.i32(-512, 512), r.i32(-512, 512));
        let issues = validity(&cfg);
        assert!(issues.is_empty(), "case {case}: the fuzz made an invalid config: {issues:?}");
        tally.cases += 1;
        let problems = check_case(seed, &cfg, cx0, cz0, &mut tally);
        if !problems.is_empty() {
            tally.mismatches += problems.len();
            eprintln!("WG-T2 MISMATCH case {case} seed {seed} area {cx0},{cz0}:");
            for p in &problems {
                eprintln!("  {p}");
            }
            eprintln!("  config: {}", serde_json::to_string(&cfg).unwrap_or_default());
        }
    }
    eprintln!("WG-T2 graph fuzz: {} cases, {} comparisons, {} terrain graphs, {} cave graphs, {} mismatches", tally.cases, tally.compared, terrain_graphs, cave_graphs, tally.mismatches);
    assert!(terrain_graphs > 0 && cave_graphs > 0, "the fuzz made no graphs");
    assert_eq!(tally.mismatches, 0, "the World Studio pipeline differs from the server generator (see the MISMATCH lines above)");
}

/// WG-B7b: case 184 of the long run (`WG_FUZZ_CASES=500`) differed in a few lily pads: the server generates the chunks a population
/// reads on demand, which leaves the generator's shared `Random` in another state than a cached raw chunk did. A cache hit now
/// puts the state back (`RawChunk::random_after`).
#[test]
fn a_cached_raw_chunk_leaves_the_generator_random_as_generating_does() {
    quiet_refusals();
    let mut r = Rng(DEFAULT_STREAM);
    let mut case = None;
    for n in 0..=184 {
        let cfg = random_config(&mut r);
        let seed = r.next_u64() as i64;
        let cx0 = r.i32(-512, 512);
        let cz0 = r.i32(-512, 512);
        if n == 184 {
            case = Some((cfg, seed, cx0, cz0));
        }
    }
    let (cfg, seed, cx0, cz0) = case.unwrap();
    let problems = check_case(seed, &cfg, cx0, cz0, &mut Tally::default());
    assert!(problems.is_empty(), "{problems:?}");
}

/// The validator keeps every value the fuzz found a crash for out of reach, and says why.
/// The "bound must be positive" crash: a patch feature of size 1 or 2 drew `nextInt(size - 2)`. The validator refuses it with the reason.
#[test]
fn a_patch_feature_of_size_1_or_2_is_refused() {
    use mc_worldgen_config::BandRule;
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "tiny_patch".into();
    b.id = 41;
    b.decorator.biome = 41;
    let mut rule = FeatureRule::new(FeatureKind::SandPatch, 1.0);
    rule.size = Some(2);
    b.decoration = Some(DecorationExt { features: vec![rule], ..DecorationExt::default() });
    c.band_biomes.push(b);
    c.bands.push(BandRule { biome: "tiny_patch".into(), below: None, above: Some(40), where_surface_above: None, parents: Vec::new() });
    let text = validity(&c).join("\n");
    assert!(text.contains("decoration.features[0].size") && text.contains("must be between 3 and 9 (got 2)"), "{text}");
}

#[test]
fn the_validator_names_the_values_that_stopped_the_generator() {
    let issue = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = GenConfig::default();
        edit(&mut c);
        validity(&c).join("\n")
    };
    assert!(issue(&|c| c.carvers.range = 1).contains("carvers.range: must be between 2 and 16"));
    assert!(issue(&|c| c.decoration.sand_size = 2).contains("decoration.sand_size: must be between 3 and 128"));
    assert!(issue(&|c| c.decoration.gravel_block = 160).contains("block id 160 cannot be placed"));
    let text = issue(&|c| c.decoration.clay_size = 10);
    assert!(text.contains("decoration.clay_size") && text.contains("Already decorating") && text.contains("clay_patch_attempts"), "{text}");
    // a block that looks at its neighbours when placed (a rail) gets a smaller disc than a plain one (sand)
    assert!(issue(&|c| {
        c.decoration.gravel_block = 66;
        c.decoration.gravel_size = 8;
    })
    .contains("use 7 or less"));
    assert!(issue(&|c| {
        c.decoration.gravel_block = 12;
        c.decoration.gravel_size = 9;
    })
    .is_empty());
    // the same size is fine where no biome places the patch, and carver max_y above the chunk height is accepted
    assert!(issue(&|c| {
        c.decoration.clay_size = 128;
        c.decorators.iter_mut().for_each(|d| d.clay_patch_attempts = 0.0);
        c.carvers.max_y = 255;
    })
    .is_empty());
}
