//! `net.minecraft.world.biome.layer` (the 1.6.4 biome layer stack), bug-for-bug.
//!
//! Each layer has its own LCG (`Layer.nextInt`: `(chunkSeed >> 24) % bound`), seeded per cell with
//! `setChunkSeed(x, z)`. `IntCache` reuses arrays with stale contents, but every cell a layer reads was written
//! first (checked for each layer), so fresh vectors give identical results.

/// Biome ids used by the layers (`Biome.*.id`).
pub mod biome {
    pub const OCEAN: i32 = 0;
    pub const PLAINS: i32 = 1;
    pub const DESERT: i32 = 2;
    pub const EXTREME_HILLS: i32 = 3;
    pub const FOREST: i32 = 4;
    pub const TAIGA: i32 = 5;
    pub const SWAMPLAND: i32 = 6;
    pub const RIVER: i32 = 7;
    pub const HELL: i32 = 8;
    pub const THE_END: i32 = 9;
    pub const FROZEN_OCEAN: i32 = 10;
    pub const FROZEN_RIVER: i32 = 11;
    pub const ICE_PLAINS: i32 = 12;
    pub const ICE_MOUNTAINS: i32 = 13;
    pub const MUSHROOM_ISLAND: i32 = 14;
    pub const MUSHROOM_ISLAND_SHORE: i32 = 15;
    pub const BEACH: i32 = 16;
    pub const DESERT_HILLS: i32 = 17;
    pub const FOREST_HILLS: i32 = 18;
    pub const TAIGA_HILLS: i32 = 19;
    pub const EXTREME_HILLS_EDGE: i32 = 20;
    pub const JUNGLE: i32 = 21;
    pub const JUNGLE_HILLS: i32 = 22;
}

use biome::*;
use mc_worldgen_config::decimal::{Chance, PickTable};

pub use crate::gen_config::LayerConfig;

/// The world types that affect the layer stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldGeneratorType {
    Default,
    LargeBiomes,
    /// `default_1_1`: worlds from 1.1 (no jungle).
    Default11,
}

const MUL: i64 = 6364136223846793005;
const ADD: i64 = 1442695040888963407;

#[inline]
fn step(s: i64) -> i64 {
    s.wrapping_mul(s.wrapping_mul(MUL).wrapping_add(ADD))
}

enum Kind {
    /// Land where `nextInt(chance) == 0` (a fractional chance: `nextInt(FIXED) < FIXED / chance`).
    Island(Chance),
    FuzzyZoom(Box<Layer>),
    AddIsland(Box<Layer>),
    NormalZoom(Box<Layer>),
    AddSnowyBiomes(Box<Layer>, Chance),
    AddMushroomIsland(Box<Layer>, Chance),
    RiverInit(Box<Layer>),
    River(Box<Layer>),
    Smooth(Box<Layer>),
    BiomeInit(Box<Layer>, BiomeTable),
    RegionHills(Box<Layer>, Chance),
    Shore(Box<Layer>),
    HumidLakes(Box<Layer>),
    OceanRiverMixer(Box<Layer>, Box<Layer>),
    VoronoiZoom(Box<Layer>),
}

/// `Layer`'s seed fields and its LCG.
struct Rng {
    seed: i64,
    local_world_seed: i64,
    chunk_seed: i64,
}

pub struct Layer {
    rng: Rng,
    kind: Kind,
}

/// `BiomeInit`'s pick table: the weighted list expanded to one entry per weight unit (so `table[nextInt(len)]`, as
/// the original's uniform pick when every weight is 1; fractional weights pick by cumulative weight, see `PickTable`), and what the
/// snowy regions keep / turn the rest into.
struct BiomeTable {
    table: PickTable,
    cold_keep: i32,
    cold_fallback: i32,
}

impl Layer {
    fn new(seed: i64, kind: Kind) -> Self {
        let mut s = seed;
        for _ in 0..3 {
            s = step(s).wrapping_add(seed);
        }
        Self { rng: Rng { seed: s, local_world_seed: 0, chunk_seed: 0 }, kind }
    }

    fn boxed(seed: i64, kind: Kind) -> Box<Layer> {
        Box::new(Self::new(seed, kind))
    }

    /// `Layer.init(seed, type)`: `(generation layer, voronoi layer)` (the original returns the generation layer a
    /// second time as the third element).
    pub fn init(seed: i64, generator_type: WorldGeneratorType) -> (Layer, Layer) {
        Self::init_config(seed, &LayerConfig::vanilla(generator_type))
    }

    /// [`Layer::init`] with the stack's numbers from a config (`LayerConfig::vanilla(type)` is the original).
    pub fn init_config(seed: i64, cfg: &LayerConfig) -> (Layer, Layer) {
        // The original shares objects (the AddMushroomIsland layer feeds both branches, the voronoi layer wraps the
        // returned mixer). Once seeded a layer is a pure function of its arguments: `chunkSeed` is reset by
        // `setChunkSeed` before every use and re-seeding with the same world seed is idempotent. So separate
        // identical instances give identical results.
        let mut mixer = Self::mixer(cfg);
        let mut voronoi = Layer::new(10, Kind::VoronoiZoom(Box::new(Self::mixer(cfg))));
        mixer.set_local_world_seed(seed);
        voronoi.set_local_world_seed(seed);
        (mixer, voronoi)
    }

    /// The unseeded `OceanRiverMixerLayer` stack built by `Layer.init`.
    fn mixer(cfg: &LayerConfig) -> Layer {
        let islands = || -> Box<Layer> {
            let l = Self::boxed(1, Kind::Island(Chance::new(cfg.island_chance)));
            let l = Self::boxed(2000, Kind::FuzzyZoom(l));
            let l = Self::boxed(1, Kind::AddIsland(l));
            let l = Self::boxed(2001, Kind::NormalZoom(l));
            let l = Self::boxed(2, Kind::AddIsland(l));
            let l = Self::boxed(2, Kind::AddSnowyBiomes(l, Chance::new(cfg.snowy_chance)));
            let l = Self::boxed(2002, Kind::NormalZoom(l));
            let l = Self::boxed(3, Kind::AddIsland(l));
            let l = Self::boxed(2003, Kind::NormalZoom(l));
            let l = Self::boxed(4, Kind::AddIsland(l));
            Self::boxed(5, Kind::AddMushroomIsland(l, Chance::new(cfg.mushroom_chance)))
        };
        let zoom_count = cfg.zoom_count;

        let mut river = zoom(1000, islands(), 0);
        river = Self::boxed(100, Kind::RiverInit(river));
        river = zoom(1000, river, zoom_count + cfg.river_zoom_extra);
        river = Self::boxed(1, Kind::River(river));
        let river = Self::boxed(1000, Kind::Smooth(river));

        let mut biomes = zoom(1000, islands(), 0);
        let table = BiomeTable { table: cfg.pick_table(), cold_keep: cfg.cold_keep, cold_fallback: cfg.cold_fallback };
        biomes = Self::boxed(200, Kind::BiomeInit(biomes, table));
        biomes = zoom(1000, biomes, cfg.biome_zooms);
        let mut hills = Self::boxed(1000, Kind::RegionHills(biomes, Chance::new(cfg.hills_chance)));
        for i in 0..zoom_count {
            hills = Self::boxed(1000 + i as i64, Kind::NormalZoom(hills));
            if i == 0 {
                hills = Self::boxed(3, Kind::AddIsland(hills));
            }
            if i == 1 {
                hills = Self::boxed(1000, Kind::Shore(hills));
            }
            if i == 1 {
                hills = Self::boxed(1000, Kind::HumidLakes(hills));
            }
        }
        let smooth = Self::boxed(1000, Kind::Smooth(hills));
        Layer::new(100, Kind::OceanRiverMixer(smooth, river))
    }

    /// `setLocalWorldSeed`: parents first (the mixer seeds both inputs), then this layer.
    pub fn set_local_world_seed(&mut self, world_seed: i64) {
        self.rng.local_world_seed = world_seed;
        match &mut self.kind {
            Kind::Island(_) => {}
            Kind::OceanRiverMixer(a, b) => {
                a.set_local_world_seed(world_seed);
                b.set_local_world_seed(world_seed);
            }
            Kind::FuzzyZoom(p)
            | Kind::AddIsland(p)
            | Kind::NormalZoom(p)
            | Kind::AddSnowyBiomes(p, _)
            | Kind::AddMushroomIsland(p, _)
            | Kind::RiverInit(p)
            | Kind::River(p)
            | Kind::Smooth(p)
            | Kind::BiomeInit(p, _)
            | Kind::RegionHills(p, _)
            | Kind::Shore(p)
            | Kind::HumidLakes(p)
            | Kind::VoronoiZoom(p) => p.set_local_world_seed(world_seed),
        }
        let mut s = world_seed;
        for _ in 0..3 {
            s = step(s).wrapping_add(self.rng.seed);
        }
        self.rng.local_world_seed = s;
    }
}

impl Rng {
    fn set_chunk_seed(&mut self, x: i64, z: i64) {
        let mut s = self.local_world_seed;
        s = step(s).wrapping_add(x);
        s = step(s).wrapping_add(z);
        s = step(s).wrapping_add(x);
        s = step(s).wrapping_add(z);
        self.chunk_seed = s;
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        let mut r = ((self.chunk_seed >> 24).wrapping_rem(bound as i64)) as i32;
        if r < 0 {
            r += bound;
        }
        self.chunk_seed = step(self.chunk_seed).wrapping_add(self.local_world_seed);
        r
    }

    /// A "1 in N" chance (`nextInt(N) == 0`, or the fixed-point draw of a fractional N).
    fn hit(&mut self, chance: Chance) -> bool {
        chance.hit(|b| self.next_int(b))
    }

    fn pick2(&mut self, a: i32, b: i32) -> i32 {
        if self.next_int(2) == 0 {
            a
        } else {
            b
        }
    }

    fn pick4(&mut self, a: i32, b: i32, c: i32, d: i32) -> i32 {
        match self.next_int(4) {
            0 => a,
            1 => b,
            2 => c,
            _ => d,
        }
    }

    /// `NormalZoomLayer.getModeOrRandom` (kept with its redundant and asymmetric branches).
    #[allow(clippy::if_same_then_else, clippy::ifs_same_cond)]
    fn mode_or_random(&mut self, i1: i32, i2: i32, i3: i32, i4: i32) -> i32 {
        if i2 == i3 && i3 == i4 {
            i2
        } else if i1 == i2 && i1 == i3 {
            i1
        } else if i1 == i2 && i1 == i4 {
            i1
        } else if i1 == i3 && i1 == i4 {
            i1
        } else if i1 == i2 && i3 != i4 {
            i1
        } else if i1 == i3 && i2 != i4 {
            i1
        } else if i1 == i4 && i2 != i3 {
            i1
        } else if i2 == i1 && i3 != i4 {
            i2
        } else if i2 == i3 && i1 != i4 {
            i2
        } else if i2 == i4 && i1 != i3 {
            i2
        } else if i3 == i1 && i2 != i4 {
            i3
        } else if i3 == i2 && i1 != i4 {
            i3
        } else if i3 == i4 && i1 != i2 {
            i3
        } else if i4 == i1 && i2 != i3 {
            i3
        } else if i4 == i2 && i1 != i3 {
            i3
        } else if i4 == i3 && i1 != i2 {
            i3
        } else {
            self.pick4(i1, i2, i3, i4)
        }
    }
}

impl Layer {
    /// `getArea(x, z, sizeX, sizeZ)`: `sizeX * sizeZ` ids, row-major by z.
    pub fn get_area(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
        let n = (sx * sz) as usize;
        let mut out = vec![0i32; n];
        let rng = &mut self.rng;
        match &mut self.kind {
            Kind::Island(chance) => {
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(x.wrapping_add(i) as i64, z.wrapping_add(j) as i64);
                        out[(i + j * sx) as usize] = if rng.hit(*chance) { 1 } else { 0 };
                    }
                }
                if x > -sx && x <= 0 && z > -sz && z <= 0 {
                    out[(-x + -z * sx) as usize] = 1;
                }
            }
            Kind::FuzzyZoom(p) => out = zoom_area(rng, p, x, z, sx, sz, true),
            Kind::NormalZoom(p) => out = zoom_area(rng, p, x, z, sx, sz, false),
            Kind::AddIsland(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let a = parent[(i + j * pw) as usize];
                        let b = parent[(i + 2 + j * pw) as usize];
                        let c = parent[(i + (j + 2) * pw) as usize];
                        let d = parent[(i + 2 + (j + 2) * pw) as usize];
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let o = &mut out[(i + j * sx) as usize];
                        if e != 0 || (a == 0 && b == 0 && c == 0 && d == 0) {
                            if e > 0 && (a == 0 || b == 0 || c == 0 || d == 0) {
                                if rng.next_int(5) == 0 {
                                    *o = if e == ICE_PLAINS { FROZEN_OCEAN } else { 0 };
                                } else {
                                    *o = e;
                                }
                            } else {
                                *o = e;
                            }
                        } else {
                            let mut bound = 1;
                            let mut pick = 1;
                            for v in [a, b, c, d] {
                                if v != 0 {
                                    let r = rng.next_int(bound);
                                    bound += 1;
                                    if r == 0 {
                                        pick = v;
                                    }
                                }
                            }
                            *o = if rng.next_int(3) == 0 {
                                pick
                            } else if pick == ICE_PLAINS {
                                FROZEN_OCEAN
                            } else {
                                0
                            };
                        }
                    }
                }
            }
            Kind::AddSnowyBiomes(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        out[(i + j * sx) as usize] = if e == 0 {
                            0
                        } else if rng.hit(*chance) {
                            ICE_PLAINS
                        } else {
                            1
                        };
                    }
                }
            }
            Kind::AddMushroomIsland(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let a = parent[(i + j * pw) as usize];
                        let b = parent[(i + 2 + j * pw) as usize];
                        let c = parent[(i + (j + 2) * pw) as usize];
                        let d = parent[(i + 2 + (j + 2) * pw) as usize];
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        // && short-circuits: next_int(100) only runs when all five are ocean.
                        out[(i + j * sx) as usize] =
                            if e == 0 && a == 0 && b == 0 && c == 0 && d == 0 && rng.hit(*chance) {
                                MUSHROOM_ISLAND
                            } else {
                                e
                            };
                    }
                }
            }
            Kind::RiverInit(p) => {
                let parent = p.get_area(x, z, sx, sz);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let k = (i + j * sx) as usize;
                        out[k] = if parent[k] > 0 { rng.next_int(2) + 2 } else { 0 };
                    }
                }
            }
            Kind::River(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        out[(i + j * sx) as usize] =
                            if c != 0 && w != 0 && e != 0 && n != 0 && s != 0 && c == w && c == n && c == e && c == s {
                                -1
                            } else {
                                RIVER
                            };
                    }
                }
            }
            Kind::Smooth(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        let mut c = parent[(i + 1 + (j + 1) * pw) as usize];
                        if w == e && n == s {
                            rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                            c = if rng.next_int(2) == 0 { w } else { n };
                        } else {
                            if w == e {
                                c = w;
                            }
                            if n == s {
                                c = n;
                            }
                        }
                        out[(i + j * sx) as usize] = c;
                    }
                }
            }
            Kind::BiomeInit(p, bt) => {
                let parent = p.get_area(x, z, sx, sz);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let k = (i + j * sx) as usize;
                        let v = parent[k];
                        out[k] = if v == 0 {
                            0
                        } else if v == MUSHROOM_ISLAND {
                            v
                        } else if v == 1 {
                            bt.table.pick(|b| rng.next_int(b))
                        } else {
                            let b = bt.table.pick(|b| rng.next_int(b));
                            if b == bt.cold_keep {
                                b
                            } else {
                                bt.cold_fallback
                            }
                        };
                    }
                }
            }
            Kind::RegionHills(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        let o = &mut out[(i + j * sx) as usize];
                        if rng.hit(*chance) {
                            let hill = match c {
                                DESERT => DESERT_HILLS,
                                FOREST => FOREST_HILLS,
                                TAIGA => TAIGA_HILLS,
                                PLAINS => FOREST,
                                ICE_PLAINS => ICE_MOUNTAINS,
                                JUNGLE => JUNGLE_HILLS,
                                other => other,
                            };
                            if hill == c {
                                *o = c;
                            } else {
                                let n = parent[(i + 1 + j * pw) as usize];
                                let e = parent[(i + 2 + (j + 1) * pw) as usize];
                                let w = parent[(i + (j + 1) * pw) as usize];
                                let s = parent[(i + 1 + (j + 2) * pw) as usize];
                                *o = if n == c && e == c && w == c && s == c { hill } else { c };
                            }
                        } else {
                            *o = c;
                        }
                    }
                }
            }
            Kind::Shore(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        out[(i + j * sx) as usize] = if c == MUSHROOM_ISLAND {
                            if n != OCEAN && e != OCEAN && w != OCEAN && s != OCEAN {
                                c
                            } else {
                                MUSHROOM_ISLAND_SHORE
                            }
                        } else if c != OCEAN && c != RIVER && c != SWAMPLAND && c != EXTREME_HILLS {
                            if n != OCEAN && e != OCEAN && w != OCEAN && s != OCEAN {
                                c
                            } else {
                                BEACH
                            }
                        } else if c == EXTREME_HILLS {
                            if n == EXTREME_HILLS && e == EXTREME_HILLS && w == EXTREME_HILLS && s == EXTREME_HILLS {
                                c
                            } else {
                                EXTREME_HILLS_EDGE
                            }
                        } else {
                            c
                        };
                    }
                }
            }
            Kind::HumidLakes(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        // Short-circuit order as in the original condition.
                        let keep_swamp = c != SWAMPLAND || rng.next_int(6) != 0;
                        let keep = keep_swamp && ((c != JUNGLE && c != JUNGLE_HILLS) || rng.next_int(8) != 0);
                        out[(i + j * sx) as usize] = if keep { c } else { RIVER };
                    }
                }
            }
            Kind::OceanRiverMixer(biomes, rivers) => {
                let b = biomes.get_area(x, z, sx, sz);
                let r = rivers.get_area(x, z, sx, sz);
                for k in 0..n {
                    out[k] = if b[k] == OCEAN {
                        b[k]
                    } else if r[k] >= 0 {
                        if b[k] == ICE_PLAINS {
                            FROZEN_RIVER
                        } else if b[k] != MUSHROOM_ISLAND && b[k] != MUSHROOM_ISLAND_SHORE {
                            r[k]
                        } else {
                            MUSHROOM_ISLAND_SHORE
                        }
                    } else {
                        b[k]
                    };
                }
            }
            Kind::VoronoiZoom(p) => {
                out = voronoi_area(rng, p, x, z, sx, sz);
            }
        }
        out
    }
}

/// `NormalZoomLayer` / `FuzzyZoomLayer` (fuzzy picks a random corner instead of the mode).
fn zoom_area(r: &mut Rng, p: &mut Layer, x: i32, z: i32, sx: i32, sz: i32, fuzzy: bool) -> Vec<i32> {
    let px = x >> 1;
    let pz = z >> 1;
    let pw = (sx >> 1) + 3;
    let ph = (sz >> 1) + 3;
    let parent = p.get_area(px, pz, pw, ph);
    let w2 = pw << 1;
    let mut big = vec![0i32; (pw * 2 * ph * 2) as usize];
    for j in 0..ph - 1 {
        let mut idx = ((j << 1) * w2) as usize;
        let mut a = parent[(j * pw) as usize];
        let mut b = parent[((j + 1) * pw) as usize];
        for i in 0..pw - 1 {
            r.set_chunk_seed((i.wrapping_add(px) << 1) as i64, (j.wrapping_add(pz) << 1) as i64);
            let c = parent[(i + 1 + j * pw) as usize];
            let d = parent[(i + 1 + (j + 1) * pw) as usize];
            big[idx] = a;
            big[idx + w2 as usize] = r.pick2(a, b);
            idx += 1;
            big[idx] = r.pick2(a, c);
            big[idx + w2 as usize] = if fuzzy { r.pick4(a, c, b, d) } else { r.mode_or_random(a, c, b, d) };
            idx += 1;
            a = c;
            b = d;
        }
    }
    let mut out = vec![0i32; (sx * sz) as usize];
    for j in 0..sz {
        let src = ((j + (z & 1)) * w2 + (x & 1)) as usize;
        out[(j * sx) as usize..(j * sx + sx) as usize].copy_from_slice(&big[src..src + sx as usize]);
    }
    out
}

/// `VoronoiZoomLayer.getArea` (int/double mixing kept exactly).
#[allow(clippy::explicit_counter_loop)] // mirrors the original `var40++` indexing
fn voronoi_area(r: &mut Rng, p: &mut Layer, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
    let x0 = x.wrapping_sub(2);
    let z0 = z.wrapping_sub(2);
    let bits = 2;
    let cell = 1 << bits; // 4
    let px = x0 >> bits;
    let pz = z0 >> bits;
    let pw = (sx >> bits) + 3;
    let ph = (sz >> bits) + 3;
    let parent = p.get_area(px, pz, pw, ph);
    let bw = pw << bits;
    let bh = ph << bits;
    let mut big = vec![0i32; (bw * bh) as usize];
    let jitter = |l: &mut Rng| (l.next_int(1024) as f64 / 1024.0 - 0.5) * (cell as f64 * 0.9);
    for j in 0..ph - 1 {
        let mut v00 = parent[(j * pw) as usize];
        let mut v01 = parent[((j + 1) * pw) as usize];
        for i in 0..pw - 1 {
            r.set_chunk_seed((i.wrapping_add(px) << bits) as i64, (j.wrapping_add(pz) << bits) as i64);
            let ax = jitter(r);
            let az = jitter(r);
            r.set_chunk_seed((i.wrapping_add(px).wrapping_add(1) << bits) as i64, (j.wrapping_add(pz) << bits) as i64);
            let bx = jitter(r) + cell as f64;
            let bz = jitter(r);
            r.set_chunk_seed((i.wrapping_add(px) << bits) as i64, (j.wrapping_add(pz).wrapping_add(1) << bits) as i64);
            let cx = jitter(r);
            let cz = jitter(r) + cell as f64;
            r.set_chunk_seed(
                (i.wrapping_add(px).wrapping_add(1) << bits) as i64,
                (j.wrapping_add(pz).wrapping_add(1) << bits) as i64,
            );
            let dx = jitter(r) + cell as f64;
            let dz = jitter(r) + cell as f64;
            let v10 = parent[(i + 1 + j * pw) as usize];
            let v11 = parent[(i + 1 + (j + 1) * pw) as usize];
            for zz in 0..cell {
                let mut idx = (((j << bits) + zz) * bw + (i << bits)) as usize;
                for xx in 0..cell {
                    let (fz, fx) = (zz as f64, xx as f64);
                    let da = (fz - az) * (fz - az) + (fx - ax) * (fx - ax);
                    let db = (fz - bz) * (fz - bz) + (fx - bx) * (fx - bx);
                    let dc = (fz - cz) * (fz - cz) + (fx - cx) * (fx - cx);
                    let dd = (fz - dz) * (fz - dz) + (fx - dx) * (fx - dx);
                    big[idx] = if da < db && da < dc && da < dd {
                        v00
                    } else if db < da && db < dc && db < dd {
                        v10
                    } else if dc < da && dc < db && dc < dd {
                        v01
                    } else {
                        v11
                    };
                    idx += 1;
                }
            }
            v00 = v10;
            v01 = v11;
        }
    }
    let mut out = vec![0i32; (sx * sz) as usize];
    for j in 0..sz {
        let src = ((j + (z0 & (cell - 1))) * bw + (x0 & (cell - 1))) as usize;
        out[(j * sx) as usize..(j * sx + sx) as usize].copy_from_slice(&big[src..src + sx as usize]);
    }
    out
}

/// `NormalZoomLayer.zoom(seed, layer, magnification)`.
fn zoom(seed: i64, mut layer: Box<Layer>, times: i32) -> Box<Layer> {
    for i in 0..times {
        layer = Layer::boxed(seed + i as i64, Kind::NormalZoom(layer));
    }
    layer
}
