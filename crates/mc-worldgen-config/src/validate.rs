//! Validation of a [`GenConfig`]: ranges that would crash the generator (`nextInt(0)`, empty tables, NaN) or make no
//! sense, with the path of the offending key in every message.

use std::collections::BTreeSet;
use std::fmt;

use crate::types::{biome, BandBiome, CarverConfig, GenConfig, OreDist, YRange, POPULATION_ANIMALS, SPAWNABLE};

/// One problem: where (`terrain.sea_level`, `ores[3].max_y`) and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// What the validator knows about the world.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// Custom biome ids from the world's biome registry (vanilla `0..=22` is always known).
    pub custom_biomes: BTreeSet<i32>,
}

impl Context {
    fn knows(&self, id: i32) -> bool {
        (0..=biome::LAST_VANILLA).contains(&id) || self.custom_biomes.contains(&id)
    }
}

/// Every problem of the config (empty = valid). Vanilla biomes only.
pub fn validate(cfg: &GenConfig) -> Vec<Issue> {
    validate_with(cfg, &Context::default())
}

pub fn validate_with(cfg: &GenConfig, ctx: &Context) -> Vec<Issue> {
    let mut v = Validator { ctx, issues: Vec::new(), defined: cfg.band_biomes.iter().map(|b| b.id).collect() };
    v.run(cfg);
    v.issues
}

struct Validator<'a> {
    ctx: &'a Context,
    issues: Vec<Issue>,
    /// The ids the config's own `band_biomes` define (a surface biome may be named by the layers, WG-F1).
    defined: BTreeSet<i32>,
}

/// The backport ids (200..=231) that are registered blocks: `World::can_place_id` places them. A test in mc-core pins this list to the
/// registry (a new backport block joins it there).
pub const PLACEABLE_BACKPORT_IDS: [i32; 19] = [200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 214, 215, 216, 217, 218, 219];

/// The block ids world generation can place: `1..=159` and `170..=173` (the 1.6.4 blocks, hay bale, carpet, hardened clay, coal block; 0 is
/// air, the "none" of the fields that name a block) and [`PLACEABLE_BACKPORT_IDS`]. Any other id is refused by the validator with the list.
/// `World::can_place_id` (a test in mc-core pins this to it) places the same ids; the chunks keep the id as an unsigned byte (ids 128..=158 included).
pub fn is_generatable_block(id: i32) -> bool {
    (1..=159).contains(&id) || (170..=173).contains(&id) || PLACEABLE_BACKPORT_IDS.contains(&id)
}

const MAX_Y: i32 = 256;
/// The lowest row and one over the highest row of the tallest world (`WorldBounds::TALL`): the range of a feature rule's `y`.
const DEEPEST_Y: i32 = -128;
const TALLEST_Y: i32 = 512;
/// The largest sand / clay / gravel patch size that stays inside the chunks a population has loaded: the origin lies 8..=23 blocks into
/// the chunk's 32-block square and the disc radius is at most `size - 1`, so `size - 1 <= 8`.
pub const MAX_SAFE_PATCH: i32 = 9;
/// The gravel patch's block is any block (`gravel_block`): one whose `onAdded` looks at its neighbours (a torch, a rail, a fluid,
/// a chest) reads the blocks around the disc too (a rail up to 2 away), so the disc gets two blocks less.
pub const MAX_SAFE_GRAVEL_NEIGHBOURS: i32 = 7;

/// Whether placing this block runs an `onAdded` that reads the blocks around it (every block `World` gives an `onAdded` chain, except
/// the falling blocks sand and gravel, which only schedule a tick). A test in mc-core pins this to `World`'s list.
pub fn placing_reads_neighbours(id: i32) -> bool {
    matches!(
        id,
        145 | 122 | 8 | 9 | 10 | 11 | 54 | 146 | 119 | 50 | 75 | 76 | 66 | 27 | 28 | 157 | 55 | 132 | 29 | 33 | 93 | 94 | 149 | 150 | 23 | 158 | 61 | 62 | 46 | 51 | 123 | 124 | 154
    )
}
/// A block a tree's foot (`decor.base_block`) may not be: a fluid (it flows on its first update), a falling block (sand, gravel, the anvil and
/// the dragon egg fall), fire or a portal, a block that keeps a tile entity (a chest or a spawner placed by a tree has none), or one whose
/// placing reads its neighbours.
pub fn is_unsafe_ground_block(id: i32) -> bool {
    matches!(
        id,
        8..=11 | 12 | 13 | 122 | 145 | 51 | 90 | 119 | 23 | 25 | 52 | 54 | 61 | 62 | 63 | 68 | 84 | 116 | 117 | 130 | 137 | 138 | 140 | 144 | 146 | 149 | 150 | 151 | 154 | 158
    ) || placing_reads_neighbours(id)
}
const DISC_WHY: &str = "the patch radius is nextInt(size - 2) + 2, which needs a size of at least 3";
/// The top of the tallest world (`WorldBounds`); the carvers and the terrain may reach it.
const MAX_TALL_Y: i32 = 512;
const MAX_ATTEMPTS: i32 = 10_000;
/// The rows of the deep band (8 sections): the carvers of the deep generator work on a column this tall.
pub const DEEP_ROWS: i32 = 128;
/// The most extra carvers (WG-F6) one carver config holds.
pub const MAX_EXTRA_CARVERS: usize = 12;
/// The most stone mix entries (WG-F6) of the deep band.
pub const MAX_STONE_MIX: usize = 8;

impl Validator<'_> {
    fn err(&mut self, path: &str, message: String) {
        self.issues.push(Issue { path: path.to_string(), message });
    }

    fn int(&mut self, path: &str, v: i32, lo: i32, hi: i32) {
        if v < lo || v > hi {
            self.err(path, format!("must be between {lo} and {hi} (got {v})"));
        }
    }

    /// Like [`int`](Self::int), with the reason the lower bound exists.
    fn int_because(&mut self, path: &str, v: i32, lo: i32, hi: i32, why: &str) {
        if v < lo || v > hi {
            self.err(path, format!("must be between {lo} and {hi} (got {v}): {why}"));
        }
    }

    /// A "1 in N" chance (decimals allowed: 2.5 = 40 %): finite, `1 ..= hi`.
    fn chance_to(&mut self, path: &str, v: f64, hi: f64) {
        if !v.is_finite() {
            self.err(path, "must be a finite number".into());
        } else if !(1.0..=hi).contains(&v) {
            self.err(path, format!("must be between 1 and {hi} (got {v}); a decimal is a chance of 1 in that many"));
        }
    }

    fn chance(&mut self, path: &str, v: f64) {
        self.chance_to(path, v, 1_000_000.0);
    }

    /// A "1 in N" chance that 0 switches off (the lake chances).
    fn chance_or_off(&mut self, path: &str, v: f64) {
        if v != 0.0 {
            self.chance_to(path, v, 1_000_000.0);
        }
    }

    /// Studio audit C: a biome's cave and ravine amounts (0 = none, up to `MAX_CARVE_AMOUNT` times the world's).
    fn carve_amounts(&mut self, p: &str, d: &crate::types::BiomeDecorator) {
        for (n, v) in [("cave_amount", d.cave_amount), ("ravine_amount", d.ravine_amount)] {
            if let Some(v) = v {
                self.float(&format!("{p}.{n}"), v, 0.0, crate::types::MAX_CARVE_AMOUNT);
            }
        }
    }

    /// A count per chunk (decimals allowed: 2.5 = 2, plus one more half of the time): finite, `lo ..= hi`.
    fn count(&mut self, path: &str, v: f64, lo: f64, hi: f64) {
        if !v.is_finite() {
            self.err(path, "must be a finite number".into());
        } else if v < lo || v > hi {
            self.err(path, format!("must be between {lo} and {hi} (got {v}); a decimal is the integer part plus a chance of one more"));
        }
    }

    fn at_least(&mut self, path: &str, v: i32, lo: i32) {
        if v < lo {
            self.err(path, format!("must be at least {lo} (got {v})"));
        }
    }

    fn float(&mut self, path: &str, v: f64, lo: f64, hi: f64) {
        if !v.is_finite() {
            self.err(path, "must be a finite number".into());
        } else if v < lo || v > hi {
            self.err(path, format!("must be between {lo} and {hi} (got {v})"));
        }
    }

    /// WG-G2: the `mobs` block of a biome.
    fn biome_mobs(&mut self, p: &str, m: &crate::mobs::BiomeMobs) {
        use crate::mobs::{DAMAGE_RANGE, FOLLOW_RANGE, HEALTH_RANGE, SPAWN_WEIGHT_RANGE, SPEED_RANGE};
        let scale = |v: &mut Self, q: &str, s: &crate::mobs::MobScale| {
            v.float(&format!("{q}.health"), s.health, HEALTH_RANGE.0, HEALTH_RANGE.1);
            v.float(&format!("{q}.damage"), s.damage, DAMAGE_RANGE.0, DAMAGE_RANGE.1);
            v.float(&format!("{q}.speed"), s.speed, SPEED_RANGE.0, SPEED_RANGE.1);
            v.float(&format!("{q}.follow_range"), s.follow_range, FOLLOW_RANGE.0, FOLLOW_RANGE.1);
            v.float(&format!("{q}.knockback_resistance"), s.knockback_resistance, 0.0, 1.0);
        };
        scale(self, p, &m.scale());
        scale(self, &format!("{p}.elite"), &m.elite);
        self.float(&format!("{p}.spawn_weight"), m.spawn_weight, SPAWN_WEIGHT_RANGE.0, SPAWN_WEIGHT_RANGE.1);
        self.float(&format!("{p}.elite_chance"), m.elite_chance, 0.0, 1.0);
    }

    /// Finite and strictly positive.
    fn positive(&mut self, path: &str, v: f64) {
        if !v.is_finite() {
            self.err(path, "must be a finite number".into());
        } else if v <= 0.0 {
            self.err(path, format!("must be greater than 0 (got {v})"));
        }
    }

    fn finite(&mut self, path: &str, v: f64) {
        if !v.is_finite() {
            self.err(path, "must be a finite number".into());
        }
    }

    /// The ranges of one recipe layer (a `recipe` entry or the `layer` of a cave layer).
    fn noise_layer(&mut self, r: &str, l: &crate::cave_kinds::NoiseLayer, rows: i32) {
        for (a, v) in l.scale.iter().enumerate() {
            self.float(&format!("{r}.scale[{a}]"), *v, 4.0, 512.0);
        }
        self.int(&format!("{r}.octaves"), l.octaves, 1, 4);
        self.float(&format!("{r}.threshold"), l.threshold, -1.0, 2.0);
        self.float(&format!("{r}.gain"), l.gain, 0.01, 64.0);
        self.float(&format!("{r}.warp"), l.warp, 0.0, 64.0);
        for (name, f) in [("fade_in", l.fade_in), ("fade_out", l.fade_out)] {
            if let Some(f) = f {
                self.int(&format!("{r}.{name}.from"), f.from, -64, rows + 64);
                self.int(&format!("{r}.{name}.to"), f.to, -64, rows + 64);
                if f.from >= f.to {
                    self.err(&format!("{r}.{name}"), format!("from ({}) must be below to ({})", f.from, f.to));
                }
            }
        }
    }

    /// A block the generator places (an ore, the gravel patch block): one the server can set during generation.
    fn block(&mut self, path: &str, v: i32) {
        if !is_generatable_block(v) {
            self.err(path, format!("block id {v} cannot be placed by the generator (usable ids: 1..=159 and 170..=173, the blocks of Minecraft 1.6.4 whose placement is ported, and the backport blocks 200..=212 and 214..=219, packed ice being 219)"));
        }
    }

    fn biome_id(&mut self, path: &str, id: i32) {
        if !self.ctx.knows(id) && !self.defined.contains(&id) {
            self.err(path, format!("unknown biome id {id} (vanilla ids are 0..={}, custom ones come from the world's biome registry)", biome::LAST_VANILLA));
        }
    }

    fn y_range(&mut self, path: &str, r: YRange) {
        if r.min < 0 || r.max > MAX_Y || r.min >= r.max {
            self.err(path, format!("y range must satisfy 0 <= min < max <= {MAX_Y} (got {}..{})", r.min, r.max));
        }
    }

    fn run(&mut self, c: &GenConfig) {
        self.terrain(c);
        self.surface(c);
        self.layers(c);
        self.carvers(c);
        self.decorators(c);
        self.decoration(c);
        self.ores(c);
        self.extras_features_structures(c);
        self.deep(c);
        self.bands(c);
        self.formations(c);
        self.custom_features(c);
    }

    fn terrain(&mut self, c: &GenConfig) {
        let t = &c.terrain;
        self.int("terrain.sea_level", t.sea_level, 0, MAX_Y - 1);
        let names = ["min_limit", "max_limit", "main", "surface", "scale", "depth", "forest"];
        for (i, n) in names.iter().enumerate() {
            if !(1..=32).contains(&t.octaves[i]) {
                self.err(&format!("terrain.octaves[{i}]"), format!("octaves of the {n} noise must be between 1 and 32 (got {})", t.octaves[i]));
            }
        }
        for (p, v) in [
            ("horizontal_scale", t.horizontal_scale),
            ("vertical_scale", t.vertical_scale),
            ("main_xz_div", t.main_xz_div),
            ("main_y_div", t.main_y_div),
            ("depth_scale", t.depth_scale),
            ("depth_div", t.depth_div),
            ("limit_div", t.limit_div),
            ("main_div", t.main_div),
        ] {
            self.positive(&format!("terrain.{p}"), v);
        }
        self.positive("terrain.kernel_base", t.kernel_base as f64);
        // `1 / sqrt(i*i + j*j + eps)` at the centre cell needs eps > 0.
        self.positive("terrain.kernel_eps", t.kernel_eps as f64);
        for (p, v) in [
            ("height_weight_offset", t.height_weight_offset),
            ("variation_mul", t.variation_mul),
            ("variation_add", t.variation_add),
            ("height_mul", t.height_mul),
            ("height_sub", t.height_sub),
        ] {
            self.finite(&format!("terrain.{p}"), v as f64);
        }
        self.positive("terrain.height_div", t.height_div as f64);
        self.finite("terrain.depth_influence", t.depth_influence);
        self.float("terrain.falloff", t.falloff, 0.0, 1000.0);
        self.float("terrain.falloff_below_mult", t.falloff_below_mult, 0.0, 1000.0);
        self.int("terrain.top_blend", t.top_blend, 0, 32);
        self.finite("terrain.top_value", t.top_value);
        if t.max_height < 128 || t.max_height > MAX_TALL_Y || t.max_height % 16 != 0 {
            self.err("terrain.max_height", format!("must be a multiple of 16 between 128 and {MAX_TALL_Y} (got {})", t.max_height));
        }
        self.float("terrain.height_scale", t.height_scale, 0.25, 16.0);
    }

    fn surface(&mut self, c: &GenConfig) {
        let s = &c.surface;
        self.positive("surface.noise_scale", s.noise_scale);
        self.positive("surface.depth_div", s.depth_div);
        self.finite("surface.depth_base", s.depth_base);
        self.float("surface.depth_rand", s.depth_rand, 0.0, 100.0);
        // `nextInt(bedrock_thickness)`.
        self.int("surface.bedrock_thickness", s.bedrock_thickness, 1, 64);
        self.finite("surface.ice_temperature", s.ice_temperature as f64);
        self.int("surface.shore_below", s.shore_below, 0, 64);
        self.int("surface.shore_above", s.shore_above, 0, 64);
        self.int("surface.snow_line", s.snow_line, 0, MAX_TALL_Y - 1);
    }

    fn layers(&mut self, c: &GenConfig) {
        let l = &c.layers;
        if l.biome_table.is_empty() {
            self.err("layers.biome_table", "must list at least one biome".into());
        }
        let mut seen = BTreeSet::new();
        let mut total = 0.0f64;
        for (i, &(id, w)) in l.biome_table.iter().enumerate() {
            self.biome_id(&format!("layers.biome_table[{i}][0]"), id);
            if !seen.insert(id) {
                self.err(&format!("layers.biome_table[{i}][0]"), format!("biome {id} is listed twice (add the weights instead)"));
            }
            if !w.is_finite() || w < 0.0 {
                self.err(&format!("layers.biome_table[{i}][1]"), format!("weight must be a number of 0 or more (got {w})"));
            } else if w != 0.0 && w < crate::decimal::MIN_WEIGHT {
                self.err(&format!("layers.biome_table[{i}][1]"), format!("weight must be 0 or at least {} (got {w})", crate::decimal::MIN_WEIGHT));
            } else {
                total += w;
            }
        }
        if !l.biome_table.is_empty() && total == 0.0 {
            self.err("layers.biome_table", "all weights are 0: at least one biome needs a weight above 0".into());
        }
        if total > 100_000.0 {
            self.err("layers.biome_table", format!("the weights add up to {total}; keep the sum at or below 100000"));
        }
        self.biome_id("layers.cold_keep", l.cold_keep);
        self.biome_id("layers.cold_fallback", l.cold_fallback);
        self.int("layers.biome_zooms", l.biome_zooms, 0, 8);
        self.int("layers.zoom_count", l.zoom_count, 0, 10);
        self.int("layers.river_zoom_extra", l.river_zoom_extra, 0, 8);
        for (p, v) in [
            ("island_chance", l.island_chance),
            ("snowy_chance", l.snowy_chance),
            ("mushroom_chance", l.mushroom_chance),
            ("hills_chance", l.hills_chance),
        ] {
            self.chance(&format!("layers.{p}"), v);
        }
    }

    fn carvers(&mut self, c: &GenConfig) {
        let k = &c.carvers;
        self.int_because("carvers.range", k.range, 2, 16, "a range of 1 chunk leaves no room for a tunnel (its length is range * 16 - 16 blocks)");
        self.int("carvers.lava_level", k.lava_level, 0, MAX_Y - 1);
        self.int("carvers.max_y", k.max_y, 1, MAX_TALL_Y - 1);
        let ca = &k.caves;
        self.int("carvers.caves.count_max", ca.count_max, 1, 1000);
        self.chance_to("carvers.caves.rarity", ca.rarity, 100_000.0);
        self.int("carvers.caves.y_span", ca.y_span, 1, MAX_TALL_Y);
        // `nextInt(nextInt(y_span) + y_off)` can see 0 + y_off.
        self.int("carvers.caves.y_off", ca.y_off, 1, MAX_TALL_Y);
        self.chance_to("carvers.caves.room_chance", ca.room_chance, 100_000.0);
        self.int("carvers.caves.extra_tunnels", ca.extra_tunnels, 1, 100);
        let r = &k.ravines;
        self.chance_to("carvers.ravines.rarity", r.rarity, 100_000.0);
        self.int("carvers.ravines.y_span", r.y_span, 1, MAX_TALL_Y);
        self.int("carvers.ravines.y_off", r.y_off, 1, MAX_TALL_Y);
        self.int("carvers.ravines.y_min", r.y_min, 0, MAX_TALL_Y - 1);
        self.positive("carvers.ravines.height_ratio", r.height_ratio);
        self.cave_builder("carvers", k, MAX_TALL_Y);
        // (WG-VOLC) the hollows of volcanoes
        for (i, e) in k.extra.iter().enumerate() {
            let q = format!("carvers.extra[{i}]");
            match (&e.cavity, e.kind == crate::caves::ExtraKind::Cavity) {
                (Some(cav), true) => {
                    for (path, m) in cav.problems(&format!("{q}.cavity"), e.min_y, e.max_y, c.terrain.max_height) {
                        self.err(&path, m);
                    }
                    if cav.cone.region as usize > c.layers.regions.len() {
                        self.err(&format!("{q}.cavity.cone.region"), format!("region {} does not exist (layers.regions has {})", cav.cone.region, c.layers.regions.len()));
                    }
                }
                (None, true) => self.err(&format!("{q}.cavity"), "a volcano hollow needs its cavity settings".into()),
                (Some(_), false) => self.err(&format!("{q}.cavity"), "only a volcano hollow has cavity settings".into()),
                (None, false) => {}
            }
        }
    }

    /// The cave builder's keys of one carver config (WG-F6): the width factors, and the extra carvers. `rows` is the height of the carvers' block array.
    fn cave_builder(&mut self, p: &str, k: &CarverConfig, rows: i32) {
        self.float(&format!("{p}.caves.size"), k.caves.size, 0.25, 3.0);
        self.float(&format!("{p}.ravines.size"), k.ravines.size, 0.25, 3.0);
        if k.extra.len() > MAX_EXTRA_CARVERS {
            self.err(&format!("{p}.extra"), format!("at most {MAX_EXTRA_CARVERS} extra carvers (got {})", k.extra.len()));
        }
        for (i, e) in k.extra.iter().enumerate() {
            let q = format!("{p}.extra[{i}]");
            let (f_lo, f_hi) = e.kind.frequency_range();
            let (s_lo, s_hi) = e.kind.size_range();
            self.float(&format!("{q}.frequency"), e.frequency, f_lo, f_hi);
            self.float(&format!("{q}.size"), e.size, s_lo, s_hi);
            self.int(&format!("{q}.min_y"), e.min_y, 1, rows - 2);
            self.int(&format!("{q}.max_y"), e.max_y, 1, rows - 2);
            if e.min_y > e.max_y {
                self.err(&q, format!("min_y ({}) must not be above max_y ({})", e.min_y, e.max_y));
            }
            self.int(&format!("{q}.fill_level"), e.fill_level, 0, rows - 1);
            if e.biomes.len() > 64 {
                self.err(&format!("{q}.biomes"), "at most 64 biomes".into());
            }
            for (j, &b) in e.biomes.iter().enumerate() {
                self.biome_id(&format!("{q}.biomes[{j}]"), b);
            }
            self.cave_kinds(&q, e, rows);
        }
    }

    /// The WG-CAVES2 keys of one extra carver: the options of the new kinds, the recipe layers, the surface rules and the band biome.
    fn cave_kinds(&mut self, q: &str, e: &crate::caves::ExtraCarver, rows: i32) {
        use crate::caves::ExtraKind;
        self.float(&format!("{q}.pillars"), e.pillars, 0.0, 1.0);
        if e.carves.len() > crate::caves::MAX_CARVES {
            self.err(&format!("{q}.carves"), format!("at most {} blocks (got {})", crate::caves::MAX_CARVES, e.carves.len()));
        }
        for (j, &b) in e.carves.iter().enumerate() {
            // (bedrock and the fluids are never cut)
            if matches!(b, 7..=11) {
                self.err(&format!("{q}.carves[{j}]"), format!("block {b} is never carved (bedrock, water and lava stay)"));
            } else {
                self.block(&format!("{q}.carves[{j}]"), b);
            }
        }
        if e.scale != 0.0 {
            self.float(&format!("{q}.scale"), e.scale, 8.0, 512.0);
        }
        if e.spacing != 0.0 {
            self.float(&format!("{q}.spacing"), e.spacing, 4.0, 64.0);
        }
        match e.kind {
            ExtraKind::Geode => {
                self.block(&format!("{q}.shell_block"), e.shell_block);
                self.float(&format!("{q}.shell_thickness"), e.shell_thickness, 1.0, 4.0);
            }
            ExtraKind::Recipe if e.recipe.is_empty() && e.graph.is_none() && e.cave_layers.is_empty() => self.err(&format!("{q}.recipe"), "a recipe needs at least one layer (or a graph)".into()),
            ExtraKind::FluidZone if e.fill == crate::caves::Fill::Air => self.err(&format!("{q}.fill"), "a fluid zone needs water or lava".into()),
            _ => {}
        }
        if e.kind == ExtraKind::Stamps {
            for (path, message) in crate::stamps::list_problems(&format!("{q}.stamps"), &e.stamps) {
                self.err(&path, message);
            }
        } else if !e.stamps.is_empty() {
            self.err(&format!("{q}.stamps"), "only a stamps carver has stamp entries".into());
        }
        if let Some(g) = &e.graph {
            if e.kind != ExtraKind::Recipe {
                self.err(&format!("{q}.graph"), "only a recipe carver has a graph".into());
            } else if !e.recipe.is_empty() {
                self.err(&format!("{q}.graph"), "a recipe has layers or a graph, not both".into());
            }
            for (path, message) in g.problems(crate::graph::Domain::Cave) {
                self.err(&format!("{q}.graph.{path}"), message);
            }
        }
        if !e.cave_layers.is_empty() {
            if e.kind != ExtraKind::Recipe {
                self.err(&format!("{q}.cave_layers"), "only a recipe carver has cave layers".into());
            } else if !e.recipe.is_empty() || e.graph.is_some() {
                self.err(&format!("{q}.cave_layers"), "a recipe has layers, cave layers or a graph, only one of them".into());
            }
            for (path, message) in crate::layers::cave_problems(&e.cave_layers) {
                self.err(&format!("{q}.{path}"), message);
            }
            for (j, l) in e.cave_layers.iter().enumerate() {
                self.noise_layer(&format!("{q}.cave_layers[{j}].layer"), &l.layer, rows);
            }
            if e.cave_layers.iter().all(|l| !l.visible) {
                self.err(&format!("{q}.cave_layers"), "at least one cave layer must be visible".into());
            }
        }
        if e.crystal_block != 0 {
            self.block(&format!("{q}.crystal_block"), e.crystal_block);
        }
        self.float(&format!("{q}.crystal_chance"), e.crystal_chance, 0.0, 1.0);
        if e.recipe.len() > crate::cave_kinds::MAX_CAVE_LAYERS {
            self.err(&format!("{q}.recipe"), format!("at most {} layers (got {})", crate::cave_kinds::MAX_CAVE_LAYERS, e.recipe.len()));
        }
        for (j, l) in e.recipe.iter().enumerate() {
            self.noise_layer(&format!("{q}.recipe[{j}]"), l, rows);
        }
        if e.rules.len() > crate::cave_kinds::MAX_CAVE_RULES {
            self.err(&format!("{q}.rules"), format!("at most {} surface rules (got {})", crate::cave_kinds::MAX_CAVE_RULES, e.rules.len()));
        }
        for (j, r) in e.rules.iter().enumerate() {
            let p = format!("{q}.rules[{j}]");
            self.block(&format!("{p}.block"), r.block);
            self.float(&format!("{p}.chance"), r.chance, 0.0, 1.0);
            self.int(&format!("{p}.min_y"), r.min_y, 0, rows - 1);
            self.int(&format!("{p}.max_y"), r.max_y, 0, rows - 1);
            if r.min_y > r.max_y {
                self.err(&p, format!("min_y ({}) must not be above max_y ({})", r.min_y, r.max_y));
            }
            self.float(&format!("{p}.threshold"), r.threshold, 0.0, 1.0);
            self.float(&format!("{p}.scale"), r.scale, 2.0, 64.0);
        }
        if let Some(pl) = &e.placement {
            let p = format!("{q}.placement");
            self.float(&format!("{p}.one_in"), pl.one_in, 1.0, 1000.0);
            self.float(&format!("{p}.region_size"), pl.region_size, 32.0, 4096.0);
            self.float(&format!("{p}.edge"), pl.edge, 0.0, 512.0);
            self.float(&format!("{p}.weight"), pl.weight, 0.01, 100.0);
            if let Some([a, b]) = pl.y_range {
                self.int(&format!("{p}.y_range[0]"), a, 0, rows - 1);
                self.int(&format!("{p}.y_range[1]"), b, 0, rows - 1);
                if a > b {
                    self.err(&format!("{p}.y_range"), format!("the lower row ({a}) must not be above the upper ({b})"));
                }
            }
            if pl.group.len() > 32 {
                self.err(&format!("{p}.group"), "a group name has at most 32 characters".into());
            }
        }
        if let Some(b) = e.band_biome {
            if !self.defined.contains(&b) {
                self.err(&format!("{q}.band_biome"), format!("{b} is not a biome defined in band_biomes"));
            }
        }
    }

    fn decorators(&mut self, c: &GenConfig) {
        let mut seen = BTreeSet::new();
        for (i, d) in c.decorators.iter().enumerate() {
            let p = format!("decorators[{i}]");
            self.biome_id(&format!("{p}.biome"), d.biome);
            if !seen.insert(d.biome) {
                self.err(&format!("{p}.biome"), format!("biome {} has two decorator entries", d.biome));
            }
            for (n, v) in [
                ("lily_pad_attempts", d.lily_pad_attempts),
                ("tree_attempts", d.tree_attempts),
                ("flower_attempts", d.flower_attempts),
                ("grass_attempts", d.grass_attempts),
                ("dead_bush_attempts", d.dead_bush_attempts),
                ("mushroom_attempts", d.mushroom_attempts),
                ("sugarcane_attempts", d.sugarcane_attempts),
                ("cactus_attempts", d.cactus_attempts),
                ("gravel_patch_attempts", d.gravel_patch_attempts),
                ("sand_patch_attempts", d.sand_patch_attempts),
                ("clay_patch_attempts", d.clay_patch_attempts),
                ("huge_mushroom_attempts", d.huge_mushroom_attempts),
            ] {
                // Negative counts mean "none" in vanilla (-999 for biomes without trees).
                if !v.is_finite() {
                    self.err(&format!("{p}.{n}"), "must be a finite number".into());
                } else if v > MAX_ATTEMPTS as f64 {
                    self.err(&format!("{p}.{n}"), format!("must be at most {MAX_ATTEMPTS} (got {v})"));
                }
            }
            if let Some(v) = d.water_lake_chance {
                self.chance_or_off(&format!("{p}.water_lake_chance"), v);
            }
            if let Some(v) = d.lava_lake_chance {
                self.chance_or_off(&format!("{p}.lava_lake_chance"), v);
            }
            self.carve_amounts(&p, d);
        }
        // The generator looks every biome up; vanilla ids must all have an entry, and so must the table's biomes.
        for id in 0..=biome::LAST_VANILLA {
            if !seen.contains(&id) {
                self.err("decorators", format!("no entry for vanilla biome {id}"));
            }
        }
        for &(id, _) in &c.layers.biome_table {
            if !seen.contains(&id) && self.ctx.knows(id) && !self.defined.contains(&id) {
                self.err("decorators", format!("biome {id} is in layers.biome_table but has no decorator entry"));
            }
        }
    }

    /// A sand / clay / gravel patch bigger than [`MAX_SAFE_PATCH`] can reach a chunk that is not loaded yet during population; loading
    /// it populates it and the generator stops with "Already decorating!!" (the original's quirk, the server panics). Only a patch
    /// some decorator actually places counts (`attempts` of that biome above 0).
    fn patch_reach(&mut self, path: &str, key: &str, size: i32, max: i32, c: &GenConfig, attempts: impl Fn(&crate::types::BiomeDecorator) -> f64) {
        if size <= max {
            return;
        }
        if let Some((i, d)) = c.decorators.iter().enumerate().find(|(_, d)| attempts(d) > 0.0) {
            self.err(
                path,
                format!(
                    "a patch of {size} can reach a chunk that is not loaded yet while a chunk is populated, and the generator then stops with 'Already decorating' (a quirk of the original): use {max} or less, or set {key} to 0 in every biome (it is {} in decorators[{i}], biome {})",
                    attempts(d),
                    d.biome
                ),
            );
        }
    }

    fn decoration(&mut self, c: &GenConfig) {
        let d = &c.decoration;
        self.int_because("decoration.sand_size", d.sand_size, 3, 128, DISC_WHY);
        self.patch_reach("decoration.sand_size", "sand_patch_attempts", d.sand_size, MAX_SAFE_PATCH, c, |x| x.sand_patch_attempts);
        self.int_because("decoration.clay_size", d.clay_size, 3, 128, DISC_WHY);
        self.patch_reach("decoration.clay_size", "clay_patch_attempts", d.clay_size, MAX_SAFE_PATCH, c, |x| x.clay_patch_attempts);
        self.block("decoration.gravel_block", d.gravel_block);
        self.int_because("decoration.gravel_size", d.gravel_size, 3, 128, DISC_WHY);
        self.patch_reach("decoration.gravel_size", "gravel_patch_attempts", d.gravel_size, if placing_reads_neighbours(d.gravel_block) { MAX_SAFE_GRAVEL_NEIGHBOURS } else { MAX_SAFE_PATCH }, c, |x| x.gravel_patch_attempts);
        for (p, v) in [
            ("extra_tree_chance", d.extra_tree_chance),
            ("second_flower_chance", d.second_flower_chance),
            ("pumpkin_chance", d.pumpkin_chance),
            ("brown_mushroom_chance", d.brown_mushroom_chance),
            ("red_mushroom_chance", d.red_mushroom_chance),
        ] {
            self.chance(&format!("decoration.{p}"), v);
        }
        self.count("decoration.extra_sugarcane_attempts", d.extra_sugarcane_attempts, 0.0, MAX_ATTEMPTS as f64);
        for (p, r) in [
            ("flower_y", d.flower_y),
            ("grass_y", d.grass_y),
            ("dead_bush_y", d.dead_bush_y),
            ("lily_pad_y", d.lily_pad_y),
            ("mushroom_y", d.mushroom_y),
            ("sugarcane_y", d.sugarcane_y),
            ("cactus_y", d.cactus_y),
            ("pumpkin_y", d.pumpkin_y),
        ] {
            self.y_range(&format!("decoration.{p}"), r);
        }
    }

    /// WG-F4: the tree mix and the feature rules of a custom biome.
    fn decoration_ext(&mut self, p: &str, b: &BandBiome) {
        use crate::decoration::{FeatureKind, MAX_FEATURE_RULES, MAX_RULE_COUNT, MAX_TREE_MIX};
        let Some(d) = &b.decoration else { return };
        if d.trees.len() > MAX_TREE_MIX {
            self.err(&format!("{p}.decoration.trees"), format!("at most {MAX_TREE_MIX} trees (got {})", d.trees.len()));
        }
        let mut seen = BTreeSet::new();
        for (i, t) in d.trees.iter().enumerate() {
            let q = format!("{p}.decoration.trees[{i}]");
            if !seen.insert(t.tree.id()) {
                self.err(&format!("{q}.tree"), format!("\"{}\" is in the mix twice (merge the weights)", t.tree.id()));
            }
            self.int(&format!("{q}.weight"), t.weight.min(i32::MAX as u32) as i32, 1, 1000);
        }
        if d.features.len() > MAX_FEATURE_RULES {
            self.err(&format!("{p}.decoration.features"), format!("at most {MAX_FEATURE_RULES} rules (got {})", d.features.len()));
        }
        for (i, r) in d.features.iter().enumerate() {
            let q = format!("{p}.decoration.features[{i}]");
            self.count(&format!("{q}.count"), r.count, 0.0, MAX_RULE_COUNT);
            if let Some(y) = r.y {
                // (WG-BF1) a rule of a vertical biome reaches the deep and the high band: the rows of the tallest world
                if y.min < DEEPEST_Y || y.max > TALLEST_Y || y.min >= y.max {
                    self.err(&format!("{q}.y"), format!("y range must satisfy {DEEPEST_Y} <= min < max <= {TALLEST_Y} (got {}..{})", y.min, y.max));
                }
            }
            if r.block.is_some() && !r.feature.takes_block() {
                self.err(&format!("{q}.block"), format!("only an ore rule has a block ({} does not)", r.feature.id()));
            }
            if r.size.is_some() && !r.feature.takes_size() {
                self.err(&format!("{q}.size"), format!("only ores and patches have a size ({} does not)", r.feature.id()));
            }
            if let Some(blk) = r.block {
                self.block(&format!("{q}.block"), blk);
            }
            if let Some(sz) = r.size {
                match r.feature {
                    FeatureKind::Ore => self.int(&format!("{q}.size"), sz, 1, 64),
                    // (a patch of size 1 or 2 has no radius draw: `nextInt(size - 2)` needs a bound above 0, see DISC_WHY)
                    _ => self.int_because(&format!("{q}.size"), sz, 3, MAX_SAFE_PATCH, DISC_WHY),
                }
            }
            self.rule_gates(&q, r, d);
        }
        self.custom_trees(p, d);
    }

    /// WG-TREES: the conditions of one feature rule (`tree`, `min_y` ... `lava_gap`, `place: cave_floor`).
    fn rule_gates(&mut self, q: &str, r: &crate::decoration::FeatureRule, d: &crate::decoration::DecorationExt) {
        use crate::decoration::{FeatureKind, Placement};
        if let Some(name) = &r.tree {
            if r.feature != FeatureKind::Tree {
                self.err(&format!("{q}.tree"), format!("only a tree rule names a tree ({} does not)", r.feature.id()));
            } else if !d.custom_trees.iter().any(|t| &t.name == name) {
                self.err(&format!("{q}.tree"), format!("no custom tree is called \"{name}\" in this biome"));
            }
        }
        for (f, v) in [("min_y", r.min_y), ("max_y", r.max_y)] {
            if let Some(v) = v {
                self.int(&format!("{q}.{f}"), v, DEEPEST_Y, TALLEST_Y);
            }
        }
        if let (Some(lo), Some(hi)) = (r.min_y, r.max_y) {
            if lo >= hi {
                self.err(&format!("{q}.max_y"), format!("max_y must be above min_y (min_y {lo}, max_y {hi})"));
            }
        }
        self.float(&format!("{q}.y_blend"), f64::from(r.y_blend), 0.0, 64.0);
        if r.y_blend != 0.0 && r.min_y.is_none() && r.max_y.is_none() {
            self.err(&format!("{q}.y_blend"), "a blend band needs a min_y or a max_y".into());
        }
        if let Some(j) = &r.y_jitter {
            self.float(&format!("{q}.y_jitter.scale"), f64::from(j.scale), 16.0, 4096.0);
            self.float(&format!("{q}.y_jitter.amplitude"), f64::from(j.amplitude), 0.0, 64.0);
            self.int(&format!("{q}.y_jitter.octaves"), j.octaves, 1, 6);
            if r.min_y.is_none() && r.max_y.is_none() {
                self.err(&format!("{q}.y_jitter"), "the jitter shifts min_y / max_y: set one of them".into());
            }
        }
        if let Some(n) = &r.density {
            self.float(&format!("{q}.density.scale"), f64::from(n.scale), 16.0, 2048.0);
            self.int(&format!("{q}.density.octaves"), n.octaves, 1, 4);
            self.float(&format!("{q}.density.cutoff"), f64::from(n.cutoff), -1.0, 1.0);
            self.float(&format!("{q}.density.soft"), f64::from(n.soft), 0.0, 2.0);
        }
        if r.biomes.len() > 32 {
            self.err(&format!("{q}.biomes"), format!("at most 32 biomes (got {})", r.biomes.len()));
        }
        for (i, b) in r.biomes.iter().enumerate() {
            self.biome_id(&format!("{q}.biomes[{i}]"), *b);
        }
        if let Some(s) = r.slope_max {
            self.int(&format!("{q}.slope_max"), s, 0, 64);
        }
        if r.on.len() > 16 {
            self.err(&format!("{q}.on"), format!("at most 16 ground blocks (got {})", r.on.len()));
        }
        for (i, b) in r.on.iter().enumerate() {
            self.block(&format!("{q}.on[{i}]"), *b);
        }
        if r.place == Placement::CaveFloor && !r.feature.takes_cave_floor() {
            self.err(&format!("{q}.place"), format!("{} cannot be placed on a cave floor", r.feature.id()));
        }
        if let Some(g) = r.lava_gap {
            self.int(&format!("{q}.lava_gap"), g, 0, 16);
            if r.place != Placement::CaveFloor {
                self.err(&format!("{q}.lava_gap"), "the lava gap belongs to a cave floor rule (place: cave_floor)".into());
            }
        }
    }

    /// WG-TREES: the custom trees of a biome.
    fn custom_trees(&mut self, p: &str, d: &crate::decoration::DecorationExt) {
        use crate::custom_trees::MAX_CUSTOM_TREES;
        if d.custom_trees.len() > MAX_CUSTOM_TREES {
            self.err(&format!("{p}.decoration.custom_trees"), format!("at most {MAX_CUSTOM_TREES} custom trees (got {})", d.custom_trees.len()));
        }
        let mut names = BTreeSet::new();
        for (i, t) in d.custom_trees.iter().enumerate() {
            let q = format!("{p}.decoration.custom_trees[{i}]");
            if !names.insert(t.name.as_str()) {
                self.err(&format!("{q}.name"), format!("\"{}\" is used twice (the names must differ)", t.name));
            }
            for (f, m) in t.problems() {
                self.err(&format!("{q}.{f}"), m);
            }
            for (f, b) in [("log", t.log), ("leaves", t.leaves)] {
                if let Some(b) = b {
                    let at = format!("{q}.{f}.id");
                    self.block(&at, b.id);
                    // (sand or gravel leaves fall, water leaves flood, a chest log has no tile entity)
                    if is_unsafe_ground_block(b.id) {
                        self.err(&at, format!("block {} cannot be a tree's {f}: it flows, falls, burns or needs a tile entity (use a solid block)", b.id));
                    }
                }
            }
            for (j, b) in t.soil.iter().enumerate() {
                self.block(&format!("{q}.soil[{j}]"), *b);
            }
            if let Some(b) = t.decor.as_ref().and_then(|d| d.base_block) {
                let f = format!("{q}.decor.base_block.block.id");
                self.block(&f, b.block.id);
                if is_unsafe_ground_block(b.block.id) {
                    self.err(&f, format!("block {} cannot lie in the ground: it flows, falls, burns or needs a tile entity (use a solid block)", b.block.id));
                }
            }
        }
        if !d.custom_trees.is_empty() {
            let total: u64 = d.trees.iter().map(|t| u64::from(t.weight)).sum::<u64>() + d.custom_trees.iter().map(|t| u64::from(t.weight)).sum::<u64>();
            if total == 0 {
                self.err(&format!("{p}.decoration.custom_trees"), "the mix has no weight: give a tree a weight above 0".into());
            }
        }
    }

    fn ores(&mut self, c: &GenConfig) {
        for (i, o) in c.ores.iter().enumerate() {
            let p = format!("ores[{i}]");
            self.block(&format!("{p}.block"), o.block);
            self.int(&format!("{p}.size"), o.size, 1, 128);
            self.count(&format!("{p}.count"), o.count, 0.0, MAX_ATTEMPTS as f64);
            match o.dist {
                OreDist::Linear => {
                    if o.min_y > o.max_y {
                        self.err(&format!("{p}.max_y"), format!("max_y must not be below min_y (min_y {}, max_y {})", o.min_y, o.max_y));
                    } else if o.min_y < 0 || o.max_y > MAX_Y || o.min_y == o.max_y {
                        self.err(&p, format!("a linear ore needs 0 <= min_y < max_y <= {MAX_Y} (got {}..{})", o.min_y, o.max_y));
                    }
                }
                OreDist::Triangular => {
                    // Centre `min_y`, spread `max_y`: the heights run over `min_y - max_y .. min_y + max_y`.
                    self.int(&format!("{p}.max_y"), o.max_y, 1, MAX_Y);
                    self.int(&format!("{p}.min_y"), o.min_y, 0, MAX_Y);
                }
            }
            self.ore_g1(&p, o, MAX_ATTEMPTS as f64);
        }
    }

    /// The G1 fields of one ore (`curve`, `exposure`; WG-G1): points in increasing y with some weight inside the heights the ore draws, multipliers
    /// in `0 ..= MAX_EXPOSURE` with `count * max` inside the attempts limit.
    fn ore_g1(&mut self, p: &str, o: &crate::types::OreSpec, max_attempts: f64) {
        use crate::ores::{MAX_EXPOSURE, MAX_ORE_CURVE_POINTS};
        if let Some(c) = &o.curve {
            if c.is_empty() || c.len() > MAX_ORE_CURVE_POINTS {
                self.err(&format!("{p}.curve"), format!("needs 1 to {MAX_ORE_CURVE_POINTS} points (got {}); remove the curve to draw the height from the distribution", c.len()));
            }
            for (i, pt) in c.iter().enumerate() {
                self.int(&format!("{p}.curve[{i}].y"), pt.y, -2048, 2048);
                self.float(&format!("{p}.curve[{i}].weight"), pt.weight, 0.0, 1_000_000.0);
                if i > 0 && pt.y <= c[i - 1].y {
                    self.err(&format!("{p}.curve[{i}].y"), format!("the points must be in increasing y ({} is not above {})", pt.y, c[i - 1].y));
                }
            }
            if !c.is_empty() && c.len() <= MAX_ORE_CURVE_POINTS && c.iter().all(|pt| pt.weight.is_finite()) && o.curve_table().is_some_and(|t| t.total() <= 0.0) {
                self.err(&format!("{p}.curve"), format!("the curve is 0 everywhere between y {} and {}, the heights this ore draws", o.height_span().0, o.height_span().1));
            }
        }
        if let Some(e) = &o.exposure {
            self.float(&format!("{p}.exposure.exposed"), e.exposed, 0.0, MAX_EXPOSURE);
            self.float(&format!("{p}.exposure.hidden"), e.hidden, 0.0, MAX_EXPOSURE);
            if e.exposed.is_finite() && e.hidden.is_finite() {
                if e.max() <= 0.0 {
                    self.err(&format!("{p}.exposure"), "both multipliers are 0: the ore would never be placed (set the veins per chunk to 0 instead)".into());
                } else if o.count.is_finite() && o.attempts() > max_attempts {
                    self.err(&format!("{p}.exposure"), format!("veins per chunk times the larger multiplier is {} (at most {max_attempts})", o.attempts()));
                }
            }
        }
    }

    /// The deep band (WG-D8). Its carvers work on a 128-row column (index = y + 128), so their heights stop at 127; ore heights are world y.
    fn deep(&mut self, c: &GenConfig) {
        let d = &c.deep;
        self.int("deep.ceiling_depth", d.ceiling_depth, 0, 3);
        self.float("deep.ceiling_scale", d.ceiling_scale, 1.0, 64.0);
        self.int("deep.floor_thickness", d.floor_thickness, 1, 16);
        let k = &d.carvers;
        self.int_because("deep.carvers.range", k.range, 2, 16, "a range of 1 chunk leaves no room for a tunnel (its length is range * 16 - 16 blocks)");
        self.int("deep.carvers.lava_level", k.lava_level, 0, DEEP_ROWS - 1);
        self.int("deep.carvers.max_y", k.max_y, 1, DEEP_ROWS - 1);
        let ca = &k.caves;
        self.int("deep.carvers.caves.count_max", ca.count_max, 1, 1000);
        self.chance_to("deep.carvers.caves.rarity", ca.rarity, 100_000.0);
        self.int("deep.carvers.caves.y_span", ca.y_span, 1, DEEP_ROWS);
        self.int("deep.carvers.caves.y_off", ca.y_off, 1, DEEP_ROWS);
        self.chance_to("deep.carvers.caves.room_chance", ca.room_chance, 100_000.0);
        self.int("deep.carvers.caves.extra_tunnels", ca.extra_tunnels, 1, 100);
        let r = &k.ravines;
        self.chance_to("deep.carvers.ravines.rarity", r.rarity, 100_000.0);
        self.int("deep.carvers.ravines.y_span", r.y_span, 1, DEEP_ROWS);
        self.int("deep.carvers.ravines.y_off", r.y_off, 1, DEEP_ROWS);
        self.int("deep.carvers.ravines.y_min", r.y_min, 0, DEEP_ROWS - 1);
        self.positive("deep.carvers.ravines.height_ratio", r.height_ratio);
        for (i, o) in d.ores.iter().enumerate() {
            let p = format!("deep.ores[{i}]");
            self.block(&format!("{p}.block"), o.block);
            // (a vein reaches at most size * 3 / 16 + 1 blocks from where it starts, which must stay inside the neighbouring chunks)
            self.int(&format!("{p}.size"), o.size, 1, 64);
            self.count(&format!("{p}.count"), o.count, 0.0, 1000.0);
            match o.dist {
                OreDist::Linear => {
                    if o.min_y >= o.max_y || o.min_y < -DEEP_ROWS || o.max_y > 0 {
                        self.err(&p, format!("a linear deep ore needs -{DEEP_ROWS} <= min_y < max_y <= 0 (got {}..{})", o.min_y, o.max_y));
                    }
                }
                OreDist::Triangular => {
                    self.int(&format!("{p}.max_y"), o.max_y, 1, DEEP_ROWS);
                    self.int(&format!("{p}.min_y"), o.min_y, -DEEP_ROWS, 0);
                }
            }
            self.ore_g1(&p, o, 1000.0);
        }
        if d.lava_lake_chance != 0.0 {
            self.chance("deep.lava_lake_chance", d.lava_lake_chance);
        }
        self.int("deep.lava_lake_max_y", d.lava_lake_max_y, -DEEP_ROWS + 8, -1);
        self.int("deep.lava_lake_radius", d.lava_lake_radius, 2, 12);
        self.cave_builder("deep.carvers", k, DEEP_ROWS);
        for (i, e) in k.extra.iter().enumerate() {
            if e.kind == crate::caves::ExtraKind::Cavity || e.cavity.is_some() {
                self.err(&format!("deep.carvers.extra[{i}]"), "a volcano hollow belongs to the surface carvers (the deep band has no volcano)".into());
            }
        }
        if d.stone_mix.len() > MAX_STONE_MIX {
            self.err("deep.stone_mix", format!("at most {MAX_STONE_MIX} entries (got {})", d.stone_mix.len()));
        }
        for (i, m) in d.stone_mix.iter().enumerate() {
            let p = format!("deep.stone_mix[{i}]");
            self.block(&format!("{p}.block"), m.block);
            self.float(&format!("{p}.fraction"), m.fraction, 0.0, 1.0);
            self.float(&format!("{p}.scale"), m.scale, 8.0, 128.0);
            self.int(&format!("{p}.min_y"), m.min_y, -DEEP_ROWS, -1);
            self.int(&format!("{p}.max_y"), m.max_y, -DEEP_ROWS, -1);
            if m.min_y > m.max_y {
                self.err(&p, format!("min_y ({}) must not be above max_y ({})", m.min_y, m.max_y));
            }
        }
    }

    /// The shaping toolkit and the surface rules of one custom biome (WG-F2).
    /// WG-SURF2: the optional fields of a surface rule.
    fn surface_rule_v2(&mut self, q: &str, r: &crate::shaping::SurfaceRule) {
        for (n, v) in [("top_meta", r.top_meta), ("filler_meta", r.filler_meta)] {
            if let Some(v) = v {
                self.int(&format!("{q}.{n}"), v as i32, 0, 15);
            }
        }
        if let Some(d) = r.depth {
            self.int(&format!("{q}.depth"), d, 1, crate::surface2::MAX_BAND_THICKNESS);
        }
        if let Some(j) = &r.y_jitter {
            self.float(&format!("{q}.y_jitter.scale"), j.scale as f64, 4.0, 4096.0);
            self.float(&format!("{q}.y_jitter.amplitude"), j.amplitude as f64, -512.0, 512.0);
            self.int(&format!("{q}.y_jitter.octaves"), j.octaves, 1, 6);
        }
        if let Some(b) = r.y_blend {
            self.float(&format!("{q}.y_blend"), b as f64, 1.0, 64.0);
        }
        if let Some(d) = &r.ocean_distance {
            self.dist_range(&format!("{q}.ocean_distance"), d.min, d.max);
        }
        if let Some(d) = &r.distance {
            self.dist_range(&format!("{q}.distance"), d.min, d.max);
            if let crate::surface2::DistanceTarget::Ids(ids) = &d.to {
                if ids.is_empty() {
                    self.err(&format!("{q}.distance.to"), "an id list needs at least one biome id".into());
                }
                for (i, &id) in ids.iter().enumerate() {
                    self.int(&format!("{q}.distance.to.ids[{i}]"), id, 0, 255);
                }
            }
        }
        if let Some(u) = &r.under_water {
            self.block(&format!("{q}.under_water.block"), u.block);
            self.int(&format!("{q}.under_water.meta"), u.meta as i32, 0, 15);
        }
    }

    fn dist_range(&mut self, q: &str, min: Option<f32>, max: Option<f32>) {
        for (n, v) in [("min", min), ("max", max)] {
            if let Some(v) = v {
                self.float(&format!("{q}.{n}"), v as f64, 0.0, crate::surface2::MAX_DISTANCE as f64);
            }
        }
        if let (Some(a), Some(z)) = (min, max) {
            if a > z {
                self.err(&format!("{q}.max"), format!("must not be below min ({a})"));
            }
        }
    }

    /// WG-SURF2: the rock strata of a biome.
    fn strata(&mut self, p: &str, strata: &[crate::surface2::Strata]) {
        use crate::surface2::{MAX_BAND_THICKNESS, MAX_STRATA, MAX_STRATA_BANDS};
        if strata.len() > MAX_STRATA {
            self.err(&format!("{p}.strata"), format!("at most {MAX_STRATA} strata (got {})", strata.len()));
        }
        for (i, s) in strata.iter().enumerate() {
            let q = format!("{p}.strata[{i}]");
            for (n, v) in [("min_y", s.min_y), ("max_y", s.max_y)] {
                if let Some(v) = v {
                    self.int(&format!("{q}.{n}"), v, 0, TALLEST_Y);
                }
            }
            if let (Some(a), Some(z)) = (s.min_y, s.max_y) {
                if a > z {
                    self.err(&format!("{q}.max_y"), format!("must not be below min_y ({a})"));
                }
            }
            if s.bands.is_empty() || s.bands.len() > MAX_STRATA_BANDS {
                self.err(&format!("{q}.bands"), format!("between 1 and {MAX_STRATA_BANDS} bands (got {})", s.bands.len()));
            }
            for (j, b) in s.bands.iter().enumerate() {
                self.block(&format!("{q}.bands[{j}].block"), b.block);
                self.int(&format!("{q}.bands[{j}].meta"), b.meta as i32, 0, 15);
                self.int(&format!("{q}.bands[{j}].thickness"), b.thickness, 1, MAX_BAND_THICKNESS);
            }
            self.float(&format!("{q}.tilt"), s.tilt as f64, -1000.0, 1000.0);
            self.float(&format!("{q}.tilt_z"), s.tilt_z as f64, -1000.0, 1000.0);
            if let Some(w) = &s.wobble {
                self.float(&format!("{q}.wobble.scale"), w.scale as f64, 4.0, 4096.0);
                self.float(&format!("{q}.wobble.amplitude"), w.amplitude as f64, -512.0, 512.0);
                self.int(&format!("{q}.wobble.octaves"), w.octaves, 1, 6);
            }
        }
    }

    fn shaping(&mut self, c: &GenConfig, p: &str, b: &BandBiome) {
        use crate::shaping::{CurveInput, MAX_BLEND_RADIUS, MAX_CURVE_POINTS, MAX_SHAPED_BIOMES, MAX_SURFACE_RULES};
        for (path, message) in crate::stamps::list_problems(&format!("{p}.stamps"), &b.stamps) {
            self.err(&path, message);
        }
        if !b.stamps.is_empty() && c.band_biomes.iter().filter(|x| x.shaping.is_some() || x.graph.is_some() || !x.layers.is_empty() || !x.stamps.is_empty()).count() > MAX_SHAPED_BIOMES {
            self.err(&format!("{p}.stamps"), format!("at most {MAX_SHAPED_BIOMES} biomes may have shaping, a graph or stamps"));
        }
        if let Some(g) = &b.graph {
            for (path, message) in g.problems(crate::graph::Domain::Terrain) {
                self.err(&format!("{p}.graph.{path}"), message);
            }
            if b.shaping.as_ref().is_some_and(|s| s.has_terms()) {
                self.err(&format!("{p}.graph"), "a biome shapes the ground with a graph or with shaping terms, not both (only the blend radius may stay)".into());
            }
            if c.band_biomes.iter().filter(|x| x.shaping.is_some() || x.graph.is_some() || !x.layers.is_empty() || !x.stamps.is_empty()).count() > MAX_SHAPED_BIOMES {
                self.err(&format!("{p}.graph"), format!("at most {MAX_SHAPED_BIOMES} biomes may have shaping or a graph"));
            }
        }
        if !b.layers.is_empty() {
            for (path, message) in crate::layers::problems(&b.layers, c.terrain.sea_level, c.terrain.max_height) {
                self.err(&format!("{p}.{path}"), message);
            }
            if b.graph.is_some() {
                self.err(&format!("{p}.layers"), "a biome shapes the ground with layers or with a graph, not both".into());
            }
            if b.shaping.as_ref().is_some_and(|s| s.has_terms()) {
                self.err(&format!("{p}.layers"), "a biome shapes the ground with layers or with shaping terms, not both (only the blend radius may stay)".into());
            }
            if c.band_biomes.iter().filter(|x| x.shaping.is_some() || x.graph.is_some() || !x.layers.is_empty() || !x.stamps.is_empty()).count() > MAX_SHAPED_BIOMES {
                self.err(&format!("{p}.layers"), format!("at most {MAX_SHAPED_BIOMES} biomes may have shaping, a graph or layers"));
            }
        }
        if let Some(sh) = &b.shaping {
            if c.band_biomes.iter().filter(|x| x.shaping.is_some() || x.graph.is_some() || !x.layers.is_empty() || !x.stamps.is_empty()).count() > MAX_SHAPED_BIOMES {
                self.err(&format!("{p}.shaping"), format!("at most {MAX_SHAPED_BIOMES} biomes may have shaping"));
            }
            for (name, term) in [("ridged", &sh.ridged), ("billow", &sh.billow)] {
                if let Some(t) = term {
                    let q = format!("{p}.shaping.{name}");
                    self.float(&format!("{q}.scale"), t.scale as f64, 16.0, 4096.0);
                    self.float(&format!("{q}.amplitude"), t.amplitude as f64, -512.0, 512.0);
                    self.int(&format!("{q}.octaves"), t.octaves, 1, 6);
                }
            }
            if let Some(hc) = &sh.height_curve {
                let q = format!("{p}.shaping.height_curve");
                if hc.input == CurveInput::Noise {
                    self.float(&format!("{q}.scale"), hc.scale as f64, 16.0, 4096.0);
                    self.int(&format!("{q}.octaves"), hc.octaves, 1, 6);
                }
                if hc.points.is_empty() || hc.points.len() > MAX_CURVE_POINTS {
                    self.err(&format!("{q}.points"), format!("needs 1 to {MAX_CURVE_POINTS} points (got {})", hc.points.len()));
                }
                let (lo, hi) = if hc.input == CurveInput::Noise { (-1.0, 1.0) } else { (-2048.0, 2048.0) };
                for (i, pt) in hc.points.iter().enumerate() {
                    self.float(&format!("{q}.points[{i}].at"), pt.at as f64, lo, hi);
                    self.float(&format!("{q}.points[{i}].offset"), pt.offset as f64, -512.0, 512.0);
                    if i > 0 && pt.at <= hc.points[i - 1].at {
                        self.err(&format!("{q}.points[{i}].at"), format!("points must be in increasing order of 'at' (got {} after {})", pt.at, hc.points[i - 1].at));
                    }
                    // (a y curve shifts the world up by `offset` at `at`: the shifted y must keep rising, or the terrain folds over itself)
                    if hc.input == CurveInput::Y && i > 0 {
                        let a = hc.points[i - 1];
                        let slope = if hc.smooth && pt.at > a.at { hc.segment_max_slope(i - 1) } else { (pt.offset - a.offset) as f64 / ((pt.at - a.at) as f64).max(1e-6) };
                        if slope > 0.95 {
                            self.err(&format!("{q}.points[{i}].offset"), format!("a y curve may rise at most 0.95 blocks per block (this segment rises {slope:.2})"));
                        }
                    }
                }
            }
            if let Some(t) = &sh.terraces {
                self.float(&format!("{p}.shaping.terraces.step"), t.step as f64, 2.0, 64.0);
                self.float(&format!("{p}.shaping.terraces.smoothness"), t.smoothness as f64, 0.0, 1.0);
            }
            if let Some(k) = &sh.cliffs {
                self.float(&format!("{p}.shaping.cliffs.scale"), k.scale as f64, 16.0, 4096.0);
                self.float(&format!("{p}.shaping.cliffs.height"), k.height as f64, -256.0, 256.0);
                self.float(&format!("{p}.shaping.cliffs.threshold"), k.threshold as f64, 0.0, 1.0);
                self.float(&format!("{p}.shaping.cliffs.sharpness"), k.sharpness as f64, 0.0, 1.0);
            }
            if let Some(o) = sh.overhang {
                self.float(&format!("{p}.shaping.overhang"), o as f64, 0.0, 2.0);
            }
            if let Some(h) = sh.peak_height {
                let top = c.terrain.max_height.max(crate::types::VANILLA_MAX_HEIGHT);
                if h < c.terrain.sea_level + 8 || h > top {
                    let hint = if h > top { format!("; ground under y {h} needs a terrain.max_height of at least {}", crate::height::height_for_peak(h, c.terrain.top_blend)) } else { String::new() };
                    self.err(&format!("{p}.shaping.peak_height"), format!("must be between {} and {top} (the sea level + 8 and the config's terrain.max_height; got {h}){hint}", c.terrain.sea_level + 8));
                }
            }
            if let Some(r) = sh.blend_radius {
                self.int(&format!("{p}.shaping.blend_radius"), r, 0, MAX_BLEND_RADIUS);
            }
            if let Some(r) = &sh.interior_rise {
                let q = format!("{p}.shaping.interior_rise");
                self.float(&format!("{q}.start"), r.start as f64, 0.0, crate::shaping::MAX_INTERIOR as f64);
                self.float(&format!("{q}.full"), r.full as f64, 4.0, crate::shaping::MAX_INTERIOR as f64);
                if r.full < r.start + 4.0 {
                    self.err(&format!("{q}.full"), format!("must be at least 4 blocks above the start ({}; got {})", r.start, r.full));
                }
                self.float(&format!("{q}.height"), r.height as f64, -512.0, 512.0);
                if r.easing == crate::shaping::Easing::Custom {
                    if r.curve.is_empty() || r.curve.len() > MAX_CURVE_POINTS {
                        self.err(&format!("{q}.curve"), format!("a custom easing needs 1 to {MAX_CURVE_POINTS} points (got {})", r.curve.len()));
                    }
                } else if !r.curve.is_empty() {
                    self.err(&format!("{q}.curve"), "only a custom easing uses a curve".to_string());
                }
                for (i, pt) in r.curve.iter().enumerate() {
                    self.float(&format!("{q}.curve[{i}].at"), pt.at as f64, 0.0, 1.0);
                    self.float(&format!("{q}.curve[{i}].offset"), pt.offset as f64, 0.0, 1.0);
                    if i > 0 && pt.at <= r.curve[i - 1].at {
                        self.err(&format!("{q}.curve[{i}].at"), format!("points must be in increasing order of 'at' (got {} after {})", pt.at, r.curve[i - 1].at));
                    }
                }
                if let Some(s) = &r.summit {
                    self.float(&format!("{q}.summit.scale"), s.scale as f64, 16.0, 4096.0);
                    self.float(&format!("{q}.summit.amplitude"), s.amplitude as f64, -512.0, 512.0);
                    self.int(&format!("{q}.summit.octaves"), s.octaves, 1, 6);
                }
                if let Some(s) = r.sharpness {
                    self.float(&format!("{q}.sharpness"), s as f64, 0.0, 1.0);
                }
            }
        }
        if b.surface_rules.len() > MAX_SURFACE_RULES {
            self.err(&format!("{p}.surface_rules"), format!("at most {MAX_SURFACE_RULES} rules (got {})", b.surface_rules.len()));
        }
        for (i, r) in b.surface_rules.iter().enumerate() {
            let q = format!("{p}.surface_rules[{i}]");
            self.block(&format!("{q}.top"), r.top);
            self.block(&format!("{q}.filler"), r.filler);
            for (n, v) in [("min_y", r.min_y), ("max_y", r.max_y)] {
                if let Some(v) = v {
                    self.int(&format!("{q}.{n}"), v, -2048, 4096);
                }
            }
            if let (Some(a), Some(z)) = (r.min_y, r.max_y) {
                if a > z {
                    self.err(&format!("{q}.max_y"), format!("must not be below min_y ({a})"));
                }
            }
            for (n, v) in [("min_slope", r.min_slope), ("max_slope", r.max_slope)] {
                if let Some(v) = v {
                    self.float(&format!("{q}.{n}"), v as f64, 0.0, 16.0);
                }
            }
            if let (Some(a), Some(z)) = (r.min_slope, r.max_slope) {
                if a > z {
                    self.err(&format!("{q}.max_slope"), format!("must not be below min_slope ({a})"));
                }
            }
            for (n, v) in [("min_depth", r.min_depth), ("max_depth", r.max_depth)] {
                if let Some(v) = v {
                    self.int(&format!("{q}.{n}"), v, 0, 512);
                }
            }
            if let (Some(a), Some(z)) = (r.min_depth, r.max_depth) {
                if a > z {
                    self.err(&format!("{q}.max_depth"), format!("must not be below min_depth ({a})"));
                }
            }
            if let Some(n) = &r.noise {
                self.float(&format!("{q}.noise.scale"), n.scale as f64, 4.0, 4096.0);
                self.int(&format!("{q}.noise.octaves"), n.octaves, 1, 6);
                self.float(&format!("{q}.noise.threshold"), n.threshold as f64, -1.0, 1.0);
            }
            self.surface_rule_v2(&q, r);
        }
        self.strata(p, &b.strata);
    }

    /// The vertical biomes (WG-E1): the band biome definitions and the rules that name them.
    fn bands(&mut self, c: &GenConfig) {
        use crate::biome_registry::{FIRST_CUSTOM_BIOME, LAST_CUSTOM_BIOME};
        const MAX_BAND_BIOMES: usize = 32;
        const MAX_RULES: usize = 64;
        if c.band_biomes.len() > MAX_BAND_BIOMES {
            self.err("band_biomes", format!("at most {MAX_BAND_BIOMES} band biomes (got {})", c.band_biomes.len()));
        }
        if c.bands.len() > MAX_RULES {
            self.err("bands", format!("at most {MAX_RULES} band rules (got {})", c.bands.len()));
        }
        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for (i, b) in c.band_biomes.iter().enumerate() {
            let p = format!("band_biomes[{i}]");
            if !crate::biome_registry::valid_name(&b.name) {
                self.err(&format!("{p}.name"), format!("\"{}\": use 1 to 64 characters of a-z 0-9 _ . : -", b.name));
            } else if !names.insert(b.name.clone()) {
                self.err(&format!("{p}.name"), format!("the band biome \"{}\" is defined twice", b.name));
            }
            if b.id < FIRST_CUSTOM_BIOME as i32 || b.id > LAST_CUSTOM_BIOME as i32 {
                self.err(&format!("{p}.id"), format!("must be between {FIRST_CUSTOM_BIOME} and {LAST_CUSTOM_BIOME} (got {})", b.id));
            } else if !ids.insert(b.id) {
                self.err(&format!("{p}.id"), format!("the id {} is used by two band biomes", b.id));
            }
            if b.title.trim().is_empty() || b.title.len() > 64 {
                self.err(&format!("{p}.title"), "must be 1 to 64 characters".into());
            }
            self.float(&format!("{p}.temperature"), b.temperature as f64, -2.0, 2.0);
            self.float(&format!("{p}.rainfall"), b.rainfall as f64, 0.0, 1.0);
            self.block(&format!("{p}.top_block"), b.top_block);
            self.block(&format!("{p}.filler_block"), b.filler_block);
            // surface biomes (WG-F1): the weighted height blend divides by `base_height + height_weight_offset`
            if let Some(h) = b.base_height {
                self.float(&format!("{p}.base_height"), h as f64, -1.9, 3.0);
                if (h as f64) + c.terrain.height_weight_offset as f64 <= 0.05 {
                    self.err(&format!("{p}.base_height"), format!("{h} + terrain.height_weight_offset must stay above 0.05 (the terrain blend divides by it)"));
                }
            }
            if let Some(v) = b.height_variation {
                self.float(&format!("{p}.height_variation"), v as f64, 0.0, 4.0);
            }
            self.shaping(c, &p, b);
            self.decoration_ext(&p, b);
            if let Some(m) = &b.mobs {
                self.biome_mobs(&format!("{p}.mobs"), m);
            }
            for (n, v) in [("grass", b.colors.grass), ("foliage", b.colors.foliage), ("water", b.colors.water), ("sky", b.colors.sky), ("fog", b.colors.fog.unwrap_or(0))] {
                if v > 0xFF_FFFF {
                    self.err(&format!("{p}.colors.{n}"), format!("must be a colour 0..=16777215 (0xRRGGBB, got {v})"));
                }
            }
            let d = &b.decorator;
            if d.biome != b.id {
                self.err(&format!("{p}.decorator.biome"), format!("must be the band biome's own id {} (got {})", b.id, d.biome));
            }
            for (n, v) in [
                ("lily_pad_attempts", d.lily_pad_attempts),
                ("tree_attempts", d.tree_attempts),
                ("flower_attempts", d.flower_attempts),
                ("grass_attempts", d.grass_attempts),
                ("dead_bush_attempts", d.dead_bush_attempts),
                ("mushroom_attempts", d.mushroom_attempts),
                ("sugarcane_attempts", d.sugarcane_attempts),
                ("cactus_attempts", d.cactus_attempts),
                ("gravel_patch_attempts", d.gravel_patch_attempts),
                ("sand_patch_attempts", d.sand_patch_attempts),
                ("clay_patch_attempts", d.clay_patch_attempts),
                ("huge_mushroom_attempts", d.huge_mushroom_attempts),
            ] {
                if !v.is_finite() {
                    self.err(&format!("{p}.decorator.{n}"), "must be a finite number".into());
                } else if v > MAX_ATTEMPTS as f64 {
                    self.err(&format!("{p}.decorator.{n}"), format!("must be at most {MAX_ATTEMPTS} (got {v})"));
                }
            }
            if let Some(v) = b.decorator.water_lake_chance {
                self.chance_or_off(&format!("{p}.decorator.water_lake_chance"), v);
            }
            if let Some(v) = b.decorator.lava_lake_chance {
                self.chance_or_off(&format!("{p}.decorator.lava_lake_chance"), v);
            }
            self.carve_amounts(&format!("{p}.decorator"), &b.decorator);
            for (list_name, list) in [("monsters", &b.spawns.monsters), ("creatures", &b.spawns.creatures), ("ambient", &b.spawns.ambient), ("water", &b.spawns.water)] {
                for (j, e) in list.iter().enumerate() {
                    let q = format!("{p}.spawns.{list_name}[{j}]");
                    if !SPAWNABLE.contains(&e.name.as_str()) {
                        self.err(&format!("{q}.name"), format!("\"{}\" cannot spawn naturally here (use one of {})", e.name, SPAWNABLE.join(", ")));
                    }
                    if list_name == "creatures" && SPAWNABLE.contains(&e.name.as_str()) && !POPULATION_ANIMALS.contains(&e.name.as_str()) {
                        // chunk population only places animals; a monster / bat / squid belongs in its own list
                        self.err(
                            &format!("{q}.name"),
                            format!("\"{}\" is not an animal: the \"creatures\" list is for {} (put it under monsters, ambient or water)", e.name, POPULATION_ANIMALS.join(", ")),
                        );
                    }
                    self.int(&format!("{q}.weight"), e.weight, 1, 1000);
                    self.int(&format!("{q}.min"), e.min, 1, 16);
                    self.int(&format!("{q}.max"), e.max, e.min.clamp(1, 16), 16);
                }
            }
        }
        for (i, r) in c.bands.iter().enumerate() {
            let p = format!("bands[{i}]");
            if !names.contains(&r.biome) {
                self.err(&format!("{p}.biome"), format!("\"{}\" is not defined in band_biomes", r.biome));
            }
            if r.below.is_none() && r.above.is_none() {
                self.err(&p, "needs \"below\" or \"above\" (a rule without a height covers every cell)".into());
            }
            for (n, v) in [("below", r.below), ("above", r.above), ("where_surface_above", r.where_surface_above)] {
                if let Some(v) = v {
                    self.int(&format!("{p}.{n}"), v, -128, MAX_TALL_Y);
                }
            }
            if let (Some(b), Some(a)) = (r.below, r.above) {
                if a >= b {
                    self.err(&p, format!("above {a} must be below \"below\" {b} (no cell is in both)"));
                }
            }
            for (j, &id) in r.parents.iter().enumerate() {
                // (a parent is a column biome: a vanilla one or one the layer stack can make)
                if !(0..=biome::LAST_VANILLA).contains(&id) && !ids.contains(&id) {
                    self.err(&format!("{p}.parents[{j}]"), format!("unknown column biome {id} (parents are vanilla ids 0..={} or surface biomes of this config)", biome::LAST_VANILLA));
                }
            }
        }
        self.placements(c, &ids);
    }

    /// Where the layer stack puts the config's surface biomes (WG-F1): weighted rows of `BiomeInit`, rare variants and sub-biome rules. Every
    /// biome they name is defined in `band_biomes`; parents and neighbours are vanilla ids or defined ones.
    fn placements(&mut self, c: &GenConfig, ids: &BTreeSet<i32>) {
        const MAX_PLACEMENTS: usize = 32;
        const MAX_VARIANTS: usize = 16;
        const MAX_SUBS: usize = 32;
        let l = &c.layers;
        let known = |id: i32| (0..=biome::LAST_VANILLA).contains(&id) || ids.contains(&id);
        for (list, len, max) in [("placements", l.placements.len(), MAX_PLACEMENTS), ("rare_variants", l.rare_variants.len(), MAX_VARIANTS), ("sub_biomes", l.sub_biomes.len(), MAX_SUBS)] {
            if len > max {
                self.err(&format!("layers.{list}"), format!("at most {max} entries (got {len})"));
            }
        }
        let table_ids: BTreeSet<i32> = l.biome_table.iter().map(|&(id, _)| id).collect();
        let mut placed = BTreeSet::new();
        for (i, p) in l.placements.iter().enumerate() {
            let path = format!("layers.placements[{i}]");
            if !ids.contains(&p.biome) {
                self.err(&format!("{path}.biome"), format!("{} is not a biome defined in band_biomes", p.biome));
            } else if table_ids.contains(&p.biome) {
                self.err(&format!("{path}.biome"), format!("biome {} is already a row of layers.biome_table", p.biome));
            } else if !placed.insert(p.biome) {
                self.err(&format!("{path}.biome"), format!("biome {} is placed twice (one row per biome; pick \"any\" to join both groups)", p.biome));
            }
            if !p.weight.is_finite() || p.weight < 0.0 {
                self.err(&format!("{path}.weight"), format!("weight must be a number of 0 or more (got {})", p.weight));
            } else if p.weight != 0.0 && p.weight < crate::decimal::MIN_WEIGHT {
                self.err(&format!("{path}.weight"), format!("weight must be 0 or at least {} (got {})", crate::decimal::MIN_WEIGHT, p.weight));
            }
        }
        for cold in [false, true] {
            let total: f64 = l.group_table(cold).iter().map(|&(_, w)| if w.is_finite() { w } else { 0.0 }).sum();
            if total > 100_000.0 {
                self.err("layers.placements", format!("the weights of the {} group add up to {total}; keep the sum at or below 100000", if cold { "cold" } else { "temperate" }));
            }
        }
        for (i, v) in l.rare_variants.iter().enumerate() {
            let path = format!("layers.rare_variants[{i}]");
            if !ids.contains(&v.biome) {
                self.err(&format!("{path}.biome"), format!("{} is not a biome defined in band_biomes", v.biome));
            }
            self.chance(&format!("{path}.odds"), v.odds);
            if v.parents.is_empty() {
                self.err(&format!("{path}.parents"), "needs at least one parent biome (0 = ocean, as the mushroom island has)".into());
            }
            for (j, &id) in v.parents.iter().enumerate() {
                if !known(id) {
                    self.err(&format!("{path}.parents[{j}]"), format!("unknown biome id {id}"));
                } else if id == v.biome {
                    self.err(&format!("{path}.parents[{j}]"), "a variant cannot be its own parent".into());
                }
            }
            for (j, &id) in v.neighbours.iter().enumerate() {
                if !known(id) {
                    self.err(&format!("{path}.neighbours[{j}]"), format!("unknown biome id {id}"));
                }
            }
            self.int(&format!("{path}.min_size"), v.min_size, 0, 4);
            if let Some(shore) = v.shore {
                if !known(shore) {
                    self.err(&format!("{path}.shore"), format!("unknown biome id {shore}"));
                }
            }
        }
        for (i, r) in l.sub_biomes.iter().enumerate() {
            let path = format!("layers.sub_biomes[{i}]");
            if !known(r.parent) {
                self.err(&format!("{path}.parent"), format!("unknown biome id {}", r.parent));
            }
            if !ids.contains(&r.biome) {
                self.err(&format!("{path}.biome"), format!("{} is not a biome defined in band_biomes", r.biome));
            } else if r.biome == r.parent {
                self.err(&format!("{path}.biome"), "a sub-biome must differ from its parent".into());
            }
            self.chance(&format!("{path}.odds"), r.odds);
        }
        // (WG-BS) per-biome sizes: one entry per biome, a known id, a factor in range
        let mut sized = BTreeSet::new();
        if l.biome_sizes.len() > 64 {
            self.err("layers.biome_sizes", format!("at most 64 entries (got {})", l.biome_sizes.len()));
        }
        for (i, s) in l.biome_sizes.iter().enumerate() {
            let path = format!("layers.biome_sizes[{i}]");
            if !known(s.biome) {
                self.err(&format!("{path}.biome"), format!("unknown biome id {}", s.biome));
            } else if !sized.insert(s.biome) {
                self.err(&format!("{path}.biome"), format!("biome {} has two size entries", s.biome));
            }
            self.float(&format!("{path}.size"), s.size, crate::types::BIOME_SIZE_MIN, crate::types::BIOME_SIZE_MAX);
        }
        // (WG-REGION) regions, shore variants and per-biome river handling
        for (path, message) in crate::regions::problems(l, &known) {
            self.err(&path, message);
        }
    }

    /// Rock formations (WG-FORM): ranges, blocks, the biome ids and region names the filters name.
    fn formations(&mut self, c: &GenConfig) {
        if c.formations.is_empty() {
            return;
        }
        let (ctx, ids) = (self.ctx, self.defined.clone());
        let known = |id: i32| ctx.knows(id) || ids.contains(&id);
        let region_known = |n: &str| c.layers.regions.iter().any(|r| r.name == n);
        for (path, message) in crate::formations::problems(&c.formations, &known, &region_known) {
            self.err(&path, message);
        }
    }

    /// Custom features (the feature builder): ranges, blocks, the biome ids the placement names.
    fn custom_features(&mut self, c: &GenConfig) {
        if c.custom_features.is_empty() {
            return;
        }
        let (ctx, ids) = (self.ctx, self.defined.clone());
        let known = |id: i32| ctx.knows(id) || ids.contains(&id);
        for (path, message) in crate::custom_features::problems(&c.custom_features, &known) {
            self.err(&path, message);
        }
    }

    fn extras_features_structures(&mut self, c: &GenConfig) {
        let e = &c.biome_extras;
        self.chance("biome_extras.desert_well_chance", e.desert_well_chance);
        self.count("biome_extras.emerald_base", e.emerald_base, 0.0, MAX_ATTEMPTS as f64);
        self.int("biome_extras.emerald_extra", e.emerald_extra, 1, MAX_ATTEMPTS);
        self.int("biome_extras.emerald_y_span", e.emerald_y_span, 1, MAX_Y);
        self.int("biome_extras.emerald_y_min", e.emerald_y_min, 0, MAX_Y - 1);
        self.count("biome_extras.silverfish_count", e.silverfish_count, 0.0, MAX_ATTEMPTS as f64);
        self.int("biome_extras.silverfish_size", e.silverfish_size, 1, 128);
        self.int("biome_extras.silverfish_max_y", e.silverfish_max_y, 1, MAX_Y);
        self.count("biome_extras.jungle_vines", e.jungle_vines, 0.0, MAX_ATTEMPTS as f64);

        let f = &c.features;
        self.chance_or_off("features.water_lake_chance", f.water_lake_chance);
        self.int("features.water_lake_y", f.water_lake_y, 1, MAX_Y);
        self.chance_or_off("features.lava_lake_chance", f.lava_lake_chance);
        self.int("features.lava_lake_span", f.lava_lake_span, 1, MAX_Y);
        self.int("features.lava_lake_off", f.lava_lake_off, 1, MAX_Y);
        self.int("features.lava_lake_surface", f.lava_lake_surface, 0, MAX_Y - 1);
        self.chance("features.lava_lake_surface_chance", f.lava_lake_surface_chance);
        self.count("features.dungeon_attempts", f.dungeon_attempts, 0.0, 1000.0);
        self.int("features.dungeon_y", f.dungeon_y, 1, MAX_Y);
        self.count("features.water_spring.count", f.water_spring.count, 0.0, MAX_ATTEMPTS as f64);
        self.int("features.water_spring.span", f.water_spring.span, 1, MAX_Y);
        self.int("features.water_spring.off", f.water_spring.off, 1, MAX_Y);
        self.count("features.lava_spring.count", f.lava_spring.count, 0.0, MAX_ATTEMPTS as f64);
        self.int("features.lava_spring.span", f.lava_spring.span, 1, MAX_Y);
        self.int("features.lava_spring.off", f.lava_spring.off, 1, MAX_Y);
        self.int("features.lava_spring.off2", f.lava_spring.off2, 1, MAX_Y);

        let s = &c.structures;
        self.float("structures.mineshaft_chance", s.mineshaft_chance, 0.0, 1.0);
        self.int("structures.village_gap", s.village_gap, 0, 1000);
        if s.village_distance <= s.village_gap {
            self.err("structures.village_distance", format!("must be greater than village_gap {} (got {})", s.village_gap, s.village_distance));
        } else if s.village_distance > 10_000 {
            self.err("structures.village_distance", format!("must be at most 10000 (got {})", s.village_distance));
        }
        self.at_least("structures.village_size", s.village_size, 0);
        self.int("structures.temple_gap", s.temple_gap, 0, 1000);
        if s.temple_distance <= s.temple_gap {
            self.err("structures.temple_distance", format!("must be greater than temple_gap {} (got {})", s.temple_gap, s.temple_distance));
        } else if s.temple_distance > 10_000 {
            self.err("structures.temple_distance", format!("must be at most 10000 (got {})", s.temple_distance));
        }
        if !(1..=128).contains(&s.stronghold_count) {
            self.err("structures.stronghold_count", format!("must be between 1 and 128 (got {})", s.stronghold_count));
        }
        self.float("structures.stronghold_distance", s.stronghold_distance, 1.0, 1_000_000.0);
        self.int("structures.stronghold_spread", s.stronghold_spread, 1, 1000);
    }
}
