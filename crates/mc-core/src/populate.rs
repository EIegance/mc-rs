//! Chunk population (`OverworldChunkGenerator.populateChunk` and the biome decorators: `FeatureDecorator.decorate`,
//! `Biome.pickTree` / `pickPlant` / `decorate` per biome class), bug-for-bug. The features are in `feature` / `tree`.
//!
//! Structures are placed through `structure` (only mineshafts are ported: other starts panic when created).
//! `NaturalSpawner.populateChunk` (the animals of a new chunk) is ported as data (D47): the species are picked with
//! `World.random` - reseeded by the village / temple start checks while chunks generate, so deterministic with
//! structures on (without them it is unseeded in vanilla too) - and the positions and yaw with the population
//! Random; the animals are recorded in [`World::spawned_animals`]. Nothing after it draws from the population
//! Random, so it never changes a block.

use crate::decorator_table::BiomeKind;
use crate::feature::*;
use crate::gen_config::{BiomeDecorator, CustomTree, DecorationExt, FeatureKind, FeatureRule, GenConfig, OreDist, Placement, TreeKind, TreeWeight, YRange};
use crate::tree::*;
use crate::world::World;
use mc_jvm::JavaRandom;

const NETHERRACK: i32 = 87;
const FIRE: i32 = 51;
const GLOWSTONE: i32 = 89;

const ICE: i32 = 79;
const SNOW_LAYER: i32 = 78;
const WATER: i32 = 9;
const LAVA: i32 = 11;
const FLOWING_WATER: i32 = 8;
const FLOWING_LAVA: i32 = 10;
const STONE: i32 = 1;
const EMERALD_ORE: i32 = 129;
const MONSTER_EGG: i32 = 97;
const DESERT: i32 = 2;
const DESERT_HILLS: i32 = 17;

/// The end of `populateChunk`: for the 16x16 columns from (chunkX * 16 + 8, chunkZ * 16 + 8) - offset by 8, so they
/// straddle four chunks - freeze the water just below the precipitation height (`canFreeze`, without the
/// non-water-neighbour requirement) and put a snow layer at it (`canSnowFall`). Both with flags 2.
pub fn snow_and_ice(world: &mut World, chunk_x: i32, chunk_z: i32) {
    let _t = crate::gen_timing::scope(crate::gen_timing::Stage::SnowIce);
    let x0 = chunk_x.wrapping_mul(16) + 8;
    let z0 = chunk_z.wrapping_mul(16) + 8;
    for dx in 0..16 {
        for dz in 0..16 {
            let top = world.get_precipitation_height(x0 + dx, z0 + dz);
            if world.can_freeze(dx + x0, top - 1, dz + z0, false) {
                world.set_block_with_metadata(dx + x0, top - 1, dz + z0, ICE, 0, 2);
            }
            if world.can_snow_fall(dx + x0, top, dz + z0) {
                world.set_block_with_metadata(dx + x0, top, dz + z0, SNOW_LAYER, 0, 2);
            }
        }
    }
}

/// WG-BETA-2: the structure step of `populateChunk` alone (mineshaft, village, stronghold, temple) for a chunk of a Beta region whose `structures`
/// flag is set, with the same population seed as the full populate.
pub fn place_structures_only(world: &mut World, cx: i32, cz: i32) {
    let (random, seed, place_structures) = {
        let s = world.source.as_ref().expect("populate needs the chunk source");
        (s.generator.random.clone(), s.seed, s.place_structures)
    };
    if !place_structures {
        return;
    }
    let rnd: &JavaRandom = &random;
    rnd.set_seed(seed);
    let a = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    let b = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    rnd.set_seed((cx as i64).wrapping_mul(a).wrapping_add((cz as i64).wrapping_mul(b)) ^ seed);
    let features = world.source.as_ref().unwrap().structures.len();
    for i in 0..features {
        crate::structure::StructureFeature::place_in_chunk(world, i, rnd, cx, cz);
    }
}

/// The water and lava lake chances (1 chunk in N, 0 = none) of a chunk whose population biome is `biome`. A biome's own number
/// replaces the world-wide one (and vanilla's no-water-lakes-in-deserts rule); 0 draws nothing.
pub(crate) fn lake_chances(cfg: &GenConfig, biome: i32) -> (f64, f64) {
    let bd = cfg.decorator(biome);
    let water = match bd.water_lake_chance {
        Some(c) => c,
        None if biome == DESERT || biome == DESERT_HILLS => 0.0,
        None => cfg.features.water_lake_chance,
    };
    (water, bd.lava_lake_chance.unwrap_or(cfg.features.lava_lake_chance))
}

/// `OverworldChunkGenerator.populateChunk(source, chunkX, chunkZ)` with the generator's shared Random.
pub fn populate_chunk(world: &mut World, cx: i32, cz: i32) {
    let mut stage = crate::gen_timing::scope(crate::gen_timing::Stage::Populate);
    world.fall_immediately = true;
    let x = cx.wrapping_mul(16);
    let z = cz.wrapping_mul(16);
    let biome = world.get_biome(x + 16, z + 16).id;
    let (random, seed, place_structures, cfg) = {
        let s = world.source.as_ref().expect("populate needs the chunk source");
        (s.generator.random.clone(), s.seed, s.place_structures, s.config.clone())
    };
    let ft = &cfg.features;
    let rnd: &JavaRandom = &random;
    rnd.set_seed(seed);
    let a = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    let b = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    rnd.set_seed((cx as i64).wrapping_mul(a).wrapping_add((cz as i64).wrapping_mul(b)) ^ seed);
    let mut village = false;
    stage.switch(crate::gen_timing::Stage::Structures);
    if place_structures {
        // mineshaft, village (its result suppresses lakes), stronghold, temple
        // (ST-4: a world with standalone custom structures has a fifth feature; a vanilla one has exactly these four)
        let features = world.source.as_ref().unwrap().structures.len();
        for i in 0..features {
            let placed = crate::structure::StructureFeature::place_in_chunk(world, i, rnd, cx, cz);
            if i == 1 {
                village = placed;
            }
        }
    }
    stage.switch(crate::gen_timing::Stage::Lakes);
    let (water_chance, lava_chance) = lake_chances(&cfg, biome);
    if water_chance > 0.0 && !village && crate::gen_draw::one_in(rnd, water_chance) {
        let lx = x + rnd.next_int_bounded(16) + 8;
        let ly = rnd.next_int_bounded(ft.water_lake_y);
        let lz = z + rnd.next_int_bounded(16) + 8;
        LakeFeature { liquid: WATER }.place(world, rnd, lx, ly, lz);
    }
    if lava_chance > 0.0 && !village && crate::gen_draw::one_in(rnd, lava_chance) {
        let lx = x + rnd.next_int_bounded(16) + 8;
        let inner = rnd.next_int_bounded(ft.lava_lake_span) + ft.lava_lake_off;
        let ly = rnd.next_int_bounded(inner);
        let lz = z + rnd.next_int_bounded(16) + 8;
        if ly < ft.lava_lake_surface || crate::gen_draw::one_in(rnd, ft.lava_lake_surface_chance) {
            LakeFeature { liquid: LAVA }.place(world, rnd, lx, ly, lz);
        }
    }
    stage.switch(crate::gen_timing::Stage::Dungeons);
    for _ in 0..crate::gen_draw::count(rnd, ft.dungeon_attempts) {
        let dx = x + rnd.next_int_bounded(16) + 8;
        let dy = rnd.next_int_bounded(ft.dungeon_y);
        let dz = z + rnd.next_int_bounded(16) + 8;
        DungeonFeature.place(world, rnd, dx, dy, dz);
    }
    drop(stage);
    biome_decorate(world, rnd, &cfg, biome, x, z);
    let creatures = creature_entries_in(&cfg, biome);
    spawn_animals(world, creatures, x + 8, z + 8, 16, 16, rnd);
    snow_and_ice(world, cx, cz);
    world.fall_immediately = false;
}

/// `FlatChunkGenerator.populateChunk(source, chunkX, chunkZ)`: the structures the settings named (the village's result
/// suppresses the lakes), the lakes and dungeons the settings switch on, and the biome's decoration if `decoration` is set.
/// No animals, no snow and ice, and no `fallInstantly` (the overworld's generator sets it around its population).
pub fn populate_flat(world: &mut World, cx: i32, cz: i32) {
    use crate::structure::StartKind;
    let x = cx.wrapping_mul(16);
    let z = cz.wrapping_mul(16);
    let biome = world.get_biome(x + 16, z + 16).id;
    let (seed, kinds, water_lake, lava_lake, dungeons, decoration, cfg) = {
        let s = world.source.as_ref().expect("populate needs the chunk source");
        let f = s.flat.as_ref().expect("a superflat chunk source");
        let kinds: Vec<StartKind> = s.structures.iter().map(|f| f.as_ref().expect("the structure feature").kind).collect();
        (s.seed, kinds, f.water_lake, f.lava_lake, f.has_dungeons, f.has_decoration, s.config.clone())
    };
    // (the generator's own Random is reseeded here, and nothing else reads it)
    let random = JavaRandom::new(seed);
    let rnd: &JavaRandom = &random;
    rnd.set_seed(seed);
    let a = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    let b = (rnd.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    rnd.set_seed((cx as i64).wrapping_mul(a).wrapping_add((cz as i64).wrapping_mul(b)) ^ seed);
    let mut village = false;
    for (i, kind) in kinds.iter().enumerate() {
        let placed = crate::structure::StructureFeature::place_in_chunk(world, i, rnd, cx, cz);
        if *kind == StartKind::Village {
            village |= placed;
        }
    }
    if water_lake && !village && rnd.next_int_bounded(4) == 0 {
        let lx = x + rnd.next_int_bounded(16) + 8;
        let ly = rnd.next_int_bounded(128);
        let lz = z + rnd.next_int_bounded(16) + 8;
        LakeFeature { liquid: WATER }.place(world, rnd, lx, ly, lz);
    }
    if lava_lake && !village && rnd.next_int_bounded(8) == 0 {
        let lx = x + rnd.next_int_bounded(16) + 8;
        let inner = rnd.next_int_bounded(120) + 8;
        let ly = rnd.next_int_bounded(inner);
        let lz = z + rnd.next_int_bounded(16) + 8;
        if ly < 63 || rnd.next_int_bounded(10) == 0 {
            LakeFeature { liquid: LAVA }.place(world, rnd, lx, ly, lz);
        }
    }
    if dungeons {
        for _ in 0..8 {
            let dx = x + rnd.next_int_bounded(16) + 8;
            let dy = rnd.next_int_bounded(128);
            let dz = z + rnd.next_int_bounded(16) + 8;
            DungeonFeature.place(world, rnd, dx, dy, dz);
        }
    }
    if decoration {
        biome_decorate(world, rnd, &cfg, biome, x, z);
    }
}

/// The default creature list (`Biome` constructor): name, weight, min and max group size.
const DEFAULT_CREATURES: [(&str, i32, i32, i32); 4] = [("Sheep", 12, 4, 4), ("Pig", 10, 4, 4), ("Chicken", 10, 4, 4), ("Cow", 8, 4, 4)];

/// `Biome.getSpawnEntries(CREATURE)` per overworld biome, in list order: the default, plus a horse on plains
/// (`StoneBeachBiome` in these mappings), a wolf in forests and taigas, a second chicken entry in jungles; mushroom
/// islands only mooshrooms; none in oceans, rivers, beaches and deserts.
pub(crate) fn creature_entries(biome: i32) -> Vec<(&'static str, i32, i32, i32)> {
    let mut v = DEFAULT_CREATURES.to_vec();
    match biome {
        0 | 2 | 7 | 8 | 9 | 10 | 11 | 16 | 17 => v.clear(),
        1 => v.push(("EntityHorse", 5, 2, 6)),
        4 | 18 => v.push(("Wolf", 5, 4, 4)),
        5 | 19 => v.push(("Wolf", 8, 4, 4)),
        21 | 22 => v.push(("Chicken", 10, 4, 4)),
        14 | 15 => v = vec![("MushroomCow", 8, 4, 8)],
        3 | 6 | 12 | 13 | 20 => {}
        // a biome id the tables do not know (a custom surface biome whose definition is gone from the config, a stray id in a chunk's biome
        // array): the plains list, as `creature_entries_in` does; a spawn tick must never take the server down
        _ => return creature_entries(1),
    }
    v
}

/// [`creature_entries`] for any column biome id of a config: a custom surface biome (WG-F1) brings its own animal list.
fn creature_entries_in(cfg: &GenConfig, biome: i32) -> Vec<(&'static str, i32, i32, i32)> {
    if (0..=22).contains(&biome) {
        return creature_entries(biome);
    }
    match cfg.band_biome(biome) {
        Some(def) => def
            .spawns
            .creatures
            .iter()
            // (validation rejects the others; a config that skipped it must not make the first populate panic)
            .filter_map(|e| mc_worldgen_config::POPULATION_ANIMALS.iter().find(|n| **n == e.name).map(|n| (*n, e.weight, e.min, e.max)))
            .collect(),
        None => creature_entries(1),
    }
}

/// `NaturalSpawner.isValidSpawnPos(CREATURE, world, x, y, z)`: a solid top below (not bedrock), and room for the mob.
pub(crate) fn creature_can_spawn(world: &mut World, x: i32, y: i32, z: i32) -> bool {
    if !world.has_solid_top(x, y - 1, z) {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    below != 7 && !world.is_solid_block(x, y, z) && !world.get_material(x, y, z).props().liquid && !world.is_solid_block(x, y + 1, z)
}

/// [`creature_can_spawn`] on the cells' ids (the block below with its metadata, the feet, the head): the client's light overlay asks it of the
/// cells it reads from the chunks. A solid top below (not bedrock), no solid block or liquid at the feet, no solid block at the head.
pub fn spawn_cells_ok(below_id: i32, below_meta: i32, feet_id: i32, head_id: i32) -> bool {
    if !crate::world::block_has_solid_top(below_id, below_meta) {
        return false;
    }
    let liquid = feet_id != 0 && crate::block::by_id(feet_id).expect("registered").material.props().liquid;
    below_id != 7 && !crate::block::is_solid(feet_id) && !liquid && !crate::block::is_solid(head_id)
}

/// `SheepEntity.pickColor(World.random)`: white mostly; black, grey, light grey, brown, and pink with 1/500.
pub(crate) fn sheep_color(world: &World) -> i32 {
    let r = world.random.next_int_bounded(100);
    if r < 5 {
        15
    } else if r < 10 {
        7
    } else if r < 15 {
        8
    } else if r < 18 {
        12
    } else if world.random.next_int_bounded(500) == 0 {
        6
    } else {
        0
    }
}

/// `NaturalSpawner.populateChunk(world, biome, x, z, 16, 16, random)`: while `nextFloat() < 0.1`, a group of a species
/// picked with `World.random` (`WeightedPicker`), around a random column; each member tries 4 times to stand on the
/// surface, wandering by `nextInt(5) - nextInt(5)` and re-drawn from the group's start while outside the area (vanilla
/// tests z against the x range: both are 16). A placed animal gets its yaw from the population Random, then
/// `initialize`: only sheep draw `World.random` (their colour); the rest use the entity's own unseeded Random.
#[allow(clippy::too_many_arguments)]
fn spawn_animals(world: &mut World, entries: Vec<(&'static str, i32, i32, i32)>, x0: i32, z0: i32, range_x: i32, range_z: i32, random: &JavaRandom) {
    let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Animals);
    if entries.is_empty() {
        return;
    }
    let total: i32 = entries.iter().map(|e| e.1).sum();
    while random.next_float() < 0.1f32 {
        let mut pick = world.random.next_int_bounded(total);
        let &(name, _, min, max) = entries
            .iter()
            .find(|e| {
                pick -= e.1;
                pick < 0
            })
            .expect("a picked entry");
        let count = min + random.next_int_bounded(1 + max - min);
        let mut x = x0 + random.next_int_bounded(range_x);
        let mut z = z0 + random.next_int_bounded(range_z);
        let (gx, gz) = (x, z);
        world.horse_group = None;
        for _ in 0..count {
            let mut placed = false;
            let mut tries = 0;
            while !placed && tries < 4 {
                let y = world.get_surface_height(x, z);
                if creature_can_spawn(world, x, y, z) {
                    let (fx, fy, fz) = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
                    let yaw = random.next_float() * 360.0f32;
                    let extra = if name == "Sheep" { sheep_color(world) } else { -1 };
                    world.spawned_animals.push((name, fx as f64, fy as f64, fz as f64, yaw, extra));
                    world.population_spawn(name, fx as f64, fy as f64, fz as f64, yaw, extra);
                    placed = true;
                }
                x += random.next_int_bounded(5) - random.next_int_bounded(5);
                z += random.next_int_bounded(5) - random.next_int_bounded(5);
                while x < x0 || x >= x0 + range_x || z < z0 || z >= z0 + range_x {
                    x = gx + random.next_int_bounded(5) - random.next_int_bounded(5);
                    z = gz + random.next_int_bounded(5) - random.next_int_bounded(5);
                }
                tries += 1;
            }
        }
    }
}

/// Extension `worldgen` (chunk blending, WG-C3): whether (x, z) lies in a blended chunk on ground steeper than [`BLEND_CLIFF`] blocks
/// over three (the edge of a cliff the blend left, or a bank of the transition): trees and sand / clay / gravel patches are not placed
/// there. Chunks the plain generator made answer `false` after one flag test, so vanilla worlds are untouched.
fn on_blend_cliff(world: &mut World, x: i32, z: i32) -> bool {
    if !world.chunk(x >> 4, z >> 4).is_some_and(|c| c.gen_blended) {
        return false;
    }
    let h = world.get_surface_height(x, z);
    [(3, 0), (-3, 0), (0, 3), (0, -3)].into_iter().any(|(dx, dz)| (world.get_surface_height(x + dx, z + dz) - h).abs() > BLEND_CLIFF)
}

/// The steepest ground (blocks of height over three blocks) a blended chunk still takes trees and patches on.
pub const BLEND_CLIFF: i32 = 4;

/// `nextInt(max - min) + min`.
fn y_in(rnd: &JavaRandom, r: YRange) -> i32 {
    rnd.next_int_bounded(r.max - r.min) + r.min
}

/// `Biome.decorate` per biome class: the decorator, then the class's extras.
fn biome_decorate(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, biome: i32, x: i32, z: i32) {
    let d = cfg.decorator(biome);
    // FeatureDecorator.decorate(world, random, x, z): throws if this biome's decorator is already decorating
    let fresh = world.source.as_mut().unwrap().decorating.insert(biome);
    assert!(fresh, "RuntimeException: Already decorating!! (biome {biome})");
    if d.kind == BiomeKind::TheEnd {
        // `TheEndBiome.decorator` is an `EndIslandDecorator`: no plants, no biome extras (a superflat world of biome 9 reaches it here)
        end_island_decorate(world, rnd, cfg, x, z);
        world.source.as_mut().unwrap().decorating.remove(&biome);
        return;
    }
    decorate(world, rnd, cfg, d, x, z);
    world.source.as_mut().unwrap().decorating.remove(&biome);
    let _t = crate::gen_timing::scope(crate::gen_timing::Stage::BiomeExtras);
    match d.kind {
        BiomeKind::Desert => {
            if crate::gen_draw::one_in(rnd, cfg.biome_extras.desert_well_chance) {
                let wx = x + rnd.next_int_bounded(16) + 8;
                let wz = z + rnd.next_int_bounded(16) + 8;
                let wy = world.get_height(wx, wz) + 1;
                DesertWellFeature.place(world, rnd, wx, wy, wz);
            }
        }
        BiomeKind::ExtremeHills => {
            let e = &cfg.biome_extras;
            let n = crate::gen_draw::count(rnd, e.emerald_base) + rnd.next_int_bounded(e.emerald_extra);
            for _ in 0..n {
                let ex = x + rnd.next_int_bounded(16);
                let ey = rnd.next_int_bounded(e.emerald_y_span) + e.emerald_y_min;
                let ez = z + rnd.next_int_bounded(16);
                if world.get_block(ex, ey, ez) == STONE {
                    world.set_block_with_metadata(ex, ey, ez, EMERALD_ORE, 0, 2);
                }
            }
            for _ in 0..crate::gen_draw::count(rnd, e.silverfish_count) {
                let vx = x + rnd.next_int_bounded(16);
                let vy = rnd.next_int_bounded(e.silverfish_max_y);
                let vz = z + rnd.next_int_bounded(16);
                VeinFeature::new(MONSTER_EGG, e.silverfish_size).place(world, rnd, vx, vy, vz);
            }
        }
        BiomeKind::Jungle => {
            for _ in 0..crate::gen_draw::count(rnd, cfg.biome_extras.jungle_vines) {
                let vx = x + rnd.next_int_bounded(16) + 8;
                let vz = z + rnd.next_int_bounded(16) + 8;
                VineFeature.place(world, rnd, vx, 64, vz);
            }
        }
        _ => {}
    }
    // (WG-BF1) the feature rules of the band biomes whose cells lie in the area, after everything the chunk's biome drew
    run_band_rules(world, rnd, cfg, x >> 4, z >> 4);
}

/// A tree picked by `Biome.pickTree`.
enum TreePick {
    Oak,
    BigOak,
    Birch,
    Swamp,
    Pine,
    Spruce,
    JungleBush,
    Giant(i32),
    Jungle(i32),
}

/// `pickTree(random)` per biome class.
fn pick_tree(kind: BiomeKind, rnd: &JavaRandom) -> TreePick {
    match kind {
        BiomeKind::Forest => {
            if rnd.next_int_bounded(5) == 0 {
                TreePick::Birch
            } else if rnd.next_int_bounded(10) == 0 {
                TreePick::BigOak
            } else {
                TreePick::Oak
            }
        }
        BiomeKind::Jungle => {
            if rnd.next_int_bounded(10) == 0 {
                TreePick::BigOak
            } else if rnd.next_int_bounded(2) == 0 {
                TreePick::JungleBush
            } else if rnd.next_int_bounded(3) == 0 {
                TreePick::Giant(10 + rnd.next_int_bounded(20))
            } else {
                TreePick::Jungle(4 + rnd.next_int_bounded(7))
            }
        }
        BiomeKind::Swamp => TreePick::Swamp,
        BiomeKind::Taiga => {
            if rnd.next_int_bounded(3) == 0 {
                TreePick::Pine
            } else {
                TreePick::Spruce
            }
        }
        _ => {
            if rnd.next_int_bounded(10) == 0 {
                TreePick::BigOak
            } else {
                TreePick::Oak
            }
        }
    }
}

/// A custom biome's tree mix: the vanilla entries (WG-F4) and the custom trees (WG-TREES), in this order.
#[derive(Clone, Copy)]
struct Mix<'a> {
    trees: &'a [TreeWeight],
    custom: &'a [CustomTree],
}

impl Mix<'_> {
    fn is_empty(&self) -> bool {
        self.trees.is_empty() && self.custom.is_empty()
    }
}

/// What a mix draw chose.
enum Picked {
    Vanilla(TreePick),
    Custom(usize),
}

/// WG-F4: a tree of a custom biome's mix: one `nextInt(total)` draw picks the entry by weight; the jungle trees then draw their size as
/// `pickTree` does. (WG-TREES) The custom trees follow the vanilla entries in the same draw; one of them draws its own numbers when placed.
fn pick_mixed(mix: Mix, rnd: &JavaRandom) -> Picked {
    let n = mix.trees.len();
    let weight = |i: usize| if i < n { mix.trees[i].weight } else { mix.custom[i - n].weight };
    let all = n + mix.custom.len();
    let total: i64 = (0..all).map(|i| i64::from(weight(i))).sum();
    let mut r = rnd.next_int_bounded(total.clamp(1, i64::from(i32::MAX)) as i32);
    let mut chosen = all - 1;
    for i in 0..all {
        r -= weight(i) as i32;
        if r < 0 {
            chosen = i;
            break;
        }
    }
    if chosen >= n {
        return Picked::Custom(chosen - n);
    }
    Picked::Vanilla(match mix.trees[chosen].tree {
        TreeKind::Oak => TreePick::Oak,
        TreeKind::BigOak => TreePick::BigOak,
        TreeKind::Birch => TreePick::Birch,
        TreeKind::Spruce => TreePick::Spruce,
        TreeKind::Pine => TreePick::Pine,
        TreeKind::Swamp => TreePick::Swamp,
        TreeKind::JungleBush => TreePick::JungleBush,
        TreeKind::GiantJungle => TreePick::Giant(10 + rnd.next_int_bounded(20)),
        TreeKind::Jungle => TreePick::Jungle(4 + rnd.next_int_bounded(7)),
    })
}

/// The tree mix of a custom biome (empty: its class's `pickTree`).
fn mix_of(cfg: &GenConfig, biome: i32) -> Mix<'_> {
    if biome <= 22 {
        return Mix { trees: &[], custom: &[] };
    }
    cfg.band_biome(biome).and_then(|b| b.decoration.as_ref()).map_or(Mix { trees: &[], custom: &[] }, |d| Mix { trees: &d.trees[..], custom: &d.custom_trees[..] })
}

/// `pickTree(random)`, `prepare(1, 1, 1)` and `place` at `getHeight` (or at `ground`, a cave floor). The big oak is the biome's persistent
/// instance (taken out of the source while it places: re-entering the same biome cannot happen, the decorator
/// would have thrown first).
#[allow(clippy::too_many_arguments)]
fn place_tree(world: &mut World, rnd: &JavaRandom, biome: i32, kind: BiomeKind, mix: Mix, ground: Option<i32>, tx: i32, tz: i32) {
    let pick = if mix.is_empty() { Picked::Vanilla(pick_tree(kind, rnd)) } else { pick_mixed(mix, rnd) };
    let ty = ground.unwrap_or_else(|| world.get_height(tx, tz));
    let pick = match pick {
        Picked::Custom(i) => {
            crate::tree_custom::place_custom(world, rnd, &mix.custom[i], tx, ty, tz);
            return;
        }
        Picked::Vanilla(p) => p,
    };
    match pick {
        TreePick::Oak => {
            TreeFeature::oak().place(world, rnd, tx, ty, tz);
        }
        TreePick::BigOak => {
            let mut f = world.source.as_mut().unwrap().big_oaks.remove(&biome).unwrap_or_default();
            f.prepare(1.0, 1.0, 1.0);
            f.place(world, rnd, tx, ty, tz);
            world.source.as_mut().unwrap().big_oaks.insert(biome, f);
        }
        TreePick::Birch => {
            BirchTreeFeature.place(world, rnd, tx, ty, tz);
        }
        TreePick::Swamp => {
            SwampTreeFeature.place(world, rnd, tx, ty, tz);
        }
        TreePick::Pine => {
            PineTreeFeature.place(world, rnd, tx, ty, tz);
        }
        TreePick::Spruce => {
            SpruceTreeFeature.place(world, rnd, tx, ty, tz);
        }
        TreePick::JungleBush => {
            BushFeature { log_variant: 3, leaves_variant: 0 }.place(world, rnd, tx, ty, tz);
        }
        TreePick::Giant(size) => {
            GiantTreeFeature { size, log_variant: 3, leaves_variant: 3 }.place(world, rnd, tx, ty, tz);
        }
        TreePick::Jungle(base) => {
            TreeFeature { base_height: base, log_variant: 3, leaves_variant: 3, place_vines: true }.place(world, rnd, tx, ty, tz);
        }
    }
}

/// `pickPlant(random)`: tall grass (variant 1); in jungles a quarter are ferns (variant 2).
fn pick_plant(kind: BiomeKind, rnd: &JavaRandom) -> TallPlantFeature {
    let variant = if kind == BiomeKind::Jungle && rnd.next_int_bounded(4) == 0 { 2 } else { 1 };
    TallPlantFeature { block: 31, variant }
}

/// `FeatureDecorator.placeVeinLinear`.
#[allow(clippy::too_many_arguments)]
fn veins_linear(world: &mut World, rnd: &JavaRandom, x: i32, z: i32, count: f64, block: i32, size: i32, min: i32, max: i32) {
    for _ in 0..crate::gen_draw::count(rnd, count) {
        let vx = x + rnd.next_int_bounded(16);
        let vy = rnd.next_int_bounded(max - min) + min;
        let vz = z + rnd.next_int_bounded(16);
        VeinFeature::new(block, size).place(world, rnd, vx, vy, vz);
    }
}

/// Vertical biomes (WG-E1): whether a decoration attempt at (x, y, z) runs. Where the cell is a band biome, only if the band's own count for the
/// feature is above 0; the attempt's coordinates are drawn either way, so the stream of a chunk does not depend on the bands. Without band rules
/// (every vanilla config) always true.
fn band_allows(world: &World, cfg: &GenConfig, x: i32, y: i32, z: i32, count: impl Fn(&BiomeDecorator) -> f64) -> bool {
    if cfg.bands.is_empty() {
        return true;
    }
    match world.band_id_at(x, y, z).and_then(|id| cfg.band_biome(i32::from(id))) {
        Some(b) => count(&b.decorator) > 0.0,
        None => true,
    }
}

/// `FeatureDecorator.decorate()`, in vanilla's order.
#[allow(clippy::too_many_arguments)]
fn decorate(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, d: &BiomeDecorator, x: i32, z: i32) {
    place_veins(world, rnd, cfg, x, z);
    decorate_after_veins(world, rnd, cfg, d, x, z);
}

/// `FeatureDecorator.placeVeins()`: dirt, gravel, coal, iron, gold, redstone, diamond (linear heights), lapis
/// (triangular), all replacing stone.
fn place_veins(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, x: i32, z: i32) {
    let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Ores);
    for ore in &cfg.ores {
        if ore.is_extended() {
            place_ore_g1(world, rnd, x, z, ore);
            continue;
        }
        match ore.dist {
            OreDist::Linear => veins_linear(world, rnd, x, z, ore.count, ore.block, ore.size, ore.min_y, ore.max_y),
            // placeVeinTriangular(count, block, size, minHeight, maxHeight); vanilla's lapis: 1, minHeight 16, maxHeight 16
            OreDist::Triangular => {
                let (min, max) = (ore.min_y, ore.max_y);
                for _ in 0..crate::gen_draw::count(rnd, ore.count) {
                    let vx = x + rnd.next_int_bounded(16);
                    let vy = rnd.next_int_bounded(max) + rnd.next_int_bounded(max) + (min - max);
                    let vz = z + rnd.next_int_bounded(16);
                    VeinFeature::new(ore.block, ore.size).place(world, rnd, vx, vy, vz);
                }
            }
        }
    }
}

/// WG-G1: an ore with a height curve and / or air exposure multipliers (an ore without them never comes here, so its draws are vanilla's). Attempts are
/// `count * max(exposed, hidden)`; the height comes from the curve (one `nextDouble`, inverse CDF) or from the ore's `dist`; the blocks of the vein
/// are kept by their exposure (`VeinFeature::place_exposed`).
fn place_ore_g1(world: &mut World, rnd: &JavaRandom, x: i32, z: i32, ore: &crate::gen_config::OreSpec) {
    let table = ore.curve_table();
    let vein = VeinFeature::new(ore.block, ore.size);
    for _ in 0..crate::gen_draw::count(rnd, ore.attempts()) {
        let vx = x + rnd.next_int_bounded(16);
        let vy = match &table {
            Some(t) => t.draw(rnd.next_double()),
            None => match ore.dist {
                OreDist::Linear => rnd.next_int_bounded(ore.max_y - ore.min_y) + ore.min_y,
                OreDist::Triangular => rnd.next_int_bounded(ore.max_y) + rnd.next_int_bounded(ore.max_y) + (ore.min_y - ore.max_y),
            },
        };
        let vz = z + rnd.next_int_bounded(16);
        match &ore.exposure {
            Some(e) => vein.place_exposed(world, rnd, vx, vy, vz, e),
            None => vein.place(world, rnd, vx, vy, vz),
        };
    }
}

/// The rest of `FeatureDecorator.decorate()` after `placeVeins`.
fn decorate_after_veins(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, d: &BiomeDecorator, x: i32, z: i32) {
    let r = &cfg.decoration;
    let mut stage = crate::gen_timing::scope(crate::gen_timing::Stage::Plants);
    let sand_patch = BlockPatchFeature { block: 12, size: r.sand_size };
    for _ in 0..crate::gen_draw::count(rnd, d.sand_patch_attempts) {
        let px = x + rnd.next_int_bounded(16) + 8;
        let pz = z + rnd.next_int_bounded(16) + 8;
        let py = world.get_surface_height(px, pz);
        if on_blend_cliff(world, px, pz) {
            continue;
        }
        if !band_allows(world, cfg, px, py, pz, |d| d.sand_patch_attempts) {
            continue;
        }
        sand_patch.place(world, rnd, px, py, pz);
    }
    for _ in 0..crate::gen_draw::count(rnd, d.clay_patch_attempts) {
        let px = x + rnd.next_int_bounded(16) + 8;
        let pz = z + rnd.next_int_bounded(16) + 8;
        let py = world.get_surface_height(px, pz);
        if on_blend_cliff(world, px, pz) {
            continue;
        }
        if !band_allows(world, cfg, px, py, pz, |d| d.clay_patch_attempts) {
            continue;
        }
        ClayPatchFeature { size: r.clay_size }.place(world, rnd, px, py, pz);
    }
    // vanilla bug: the gravel-patch loop places the sand patch
    let gravel_patch = BlockPatchFeature { block: r.gravel_block, size: r.gravel_size };
    for _ in 0..crate::gen_draw::count(rnd, d.gravel_patch_attempts) {
        let px = x + rnd.next_int_bounded(16) + 8;
        let pz = z + rnd.next_int_bounded(16) + 8;
        let py = world.get_surface_height(px, pz);
        if on_blend_cliff(world, px, pz) {
            continue;
        }
        if !band_allows(world, cfg, px, py, pz, |d| d.gravel_patch_attempts) {
            continue;
        }
        gravel_patch.place(world, rnd, px, py, pz);
    }
    stage.switch(crate::gen_timing::Stage::Trees);
    let mut trees = crate::gen_draw::count(rnd, d.tree_attempts);
    if crate::gen_draw::one_in(rnd, r.extra_tree_chance) {
        trees += 1;
    }
    for _ in 0..trees {
        let tx = x + rnd.next_int_bounded(16) + 8;
        let tz = z + rnd.next_int_bounded(16) + 8;
        if on_blend_cliff(world, tx, tz) {
            continue;
        }
        if cfg.bands.is_empty() {
            place_tree(world, rnd, d.biome, d.kind, mix_of(cfg, d.biome), None, tx, tz);
        } else {
            // (WG-E1) a tree whose ground lies in a band biome: the band's class, and none where the band grows no trees
            let ty = world.get_height(tx, tz);
            match world.band_id_at(tx, ty, tz).and_then(|id| cfg.band_biome(i32::from(id))) {
                Some(b) if b.decorator.tree_attempts > 0.0 => place_tree(world, rnd, b.id, b.decorator.kind, mix_of(cfg, b.id), None, tx, tz),
                Some(_) => {}
                None => place_tree(world, rnd, d.biome, d.kind, mix_of(cfg, d.biome), None, tx, tz),
            }
        }
    }
    stage.switch(crate::gen_timing::Stage::Plants);
    for _ in 0..crate::gen_draw::count(rnd, d.huge_mushroom_attempts) {
        let mx = x + rnd.next_int_bounded(16) + 8;
        let mz = z + rnd.next_int_bounded(16) + 8;
        let my = world.get_height(mx, mz);
        if !band_allows(world, cfg, mx, my, mz, |d| d.huge_mushroom_attempts) {
            continue;
        }
        HugeMushroomFeature.place(world, rnd, mx, my, mz);
    }
    for _ in 0..crate::gen_draw::count(rnd, d.flower_attempts) {
        let fx = x + rnd.next_int_bounded(16) + 8;
        let fy = y_in(rnd, r.flower_y);
        let fz = z + rnd.next_int_bounded(16) + 8;
        if band_allows(world, cfg, fx, fy, fz, |d| d.flower_attempts) {
            PlantFeature { block: 37 }.place(world, rnd, fx, fy, fz);
        }
        if crate::gen_draw::one_in(rnd, r.second_flower_chance) {
            let fx = x + rnd.next_int_bounded(16) + 8;
            let fy = y_in(rnd, r.flower_y);
            let fz = z + rnd.next_int_bounded(16) + 8;
            if band_allows(world, cfg, fx, fy, fz, |d| d.flower_attempts) {
                PlantFeature { block: 38 }.place(world, rnd, fx, fy, fz);
            }
        }
    }
    for _ in 0..crate::gen_draw::count(rnd, d.grass_attempts) {
        let gx = x + rnd.next_int_bounded(16) + 8;
        let gy = y_in(rnd, r.grass_y);
        let gz = z + rnd.next_int_bounded(16) + 8;
        if !band_allows(world, cfg, gx, gy, gz, |d| d.grass_attempts) {
            continue;
        }
        pick_plant(d.kind, rnd).place(world, rnd, gx, gy, gz);
    }
    for _ in 0..crate::gen_draw::count(rnd, d.dead_bush_attempts) {
        let bx = x + rnd.next_int_bounded(16) + 8;
        let by = y_in(rnd, r.dead_bush_y);
        let bz = z + rnd.next_int_bounded(16) + 8;
        if !band_allows(world, cfg, bx, by, bz, |d| d.dead_bush_attempts) {
            continue;
        }
        DeadBushFeature { block: 32 }.place(world, rnd, bx, by, bz);
    }
    for _ in 0..crate::gen_draw::count(rnd, d.lily_pad_attempts) {
        // (x, z, then y)
        let lx = x + rnd.next_int_bounded(16) + 8;
        let lz = z + rnd.next_int_bounded(16) + 8;
        let mut ly = y_in(rnd, r.lily_pad_y);
        while ly > 0 && world.get_block(lx, ly - 1, lz) == 0 {
            ly -= 1;
        }
        if !band_allows(world, cfg, lx, ly, lz, |d| d.lily_pad_attempts) {
            continue;
        }
        LilyPadFeature.place(world, rnd, lx, ly, lz);
    }
    for _ in 0..crate::gen_draw::count(rnd, d.mushroom_attempts) {
        if crate::gen_draw::one_in(rnd, r.brown_mushroom_chance) {
            let mx = x + rnd.next_int_bounded(16) + 8;
            let mz = z + rnd.next_int_bounded(16) + 8;
            let my = world.get_height(mx, mz);
            if band_allows(world, cfg, mx, my, mz, |d| d.mushroom_attempts) {
                PlantFeature { block: 39 }.place(world, rnd, mx, my, mz);
            }
        }
        if crate::gen_draw::one_in(rnd, r.red_mushroom_chance) {
            let mx = x + rnd.next_int_bounded(16) + 8;
            let mz = z + rnd.next_int_bounded(16) + 8;
            let my = y_in(rnd, r.mushroom_y);
            if band_allows(world, cfg, mx, my, mz, |d| d.mushroom_attempts) {
                PlantFeature { block: 40 }.place(world, rnd, mx, my, mz);
            }
        }
    }
    if crate::gen_draw::one_in(rnd, r.brown_mushroom_chance) {
        let mx = x + rnd.next_int_bounded(16) + 8;
        let my = y_in(rnd, r.mushroom_y);
        let mz = z + rnd.next_int_bounded(16) + 8;
        if band_allows(world, cfg, mx, my, mz, |d| d.mushroom_attempts) {
            PlantFeature { block: 39 }.place(world, rnd, mx, my, mz);
        }
    }
    if crate::gen_draw::one_in(rnd, r.red_mushroom_chance) {
        let mx = x + rnd.next_int_bounded(16) + 8;
        let my = y_in(rnd, r.mushroom_y);
        let mz = z + rnd.next_int_bounded(16) + 8;
        if band_allows(world, cfg, mx, my, mz, |d| d.mushroom_attempts) {
            PlantFeature { block: 40 }.place(world, rnd, mx, my, mz);
        }
    }
    for _ in 0..crate::gen_draw::count(rnd, d.sugarcane_attempts) {
        let sx = x + rnd.next_int_bounded(16) + 8;
        let sz = z + rnd.next_int_bounded(16) + 8;
        let sy = y_in(rnd, r.sugarcane_y);
        if !band_allows(world, cfg, sx, sy, sz, |d| d.sugarcane_attempts) {
            continue;
        }
        SugarcaneFeature.place(world, rnd, sx, sy, sz);
    }
    for _ in 0..crate::gen_draw::count(rnd, r.extra_sugarcane_attempts) {
        let sx = x + rnd.next_int_bounded(16) + 8;
        let sy = y_in(rnd, r.sugarcane_y);
        let sz = z + rnd.next_int_bounded(16) + 8;
        if !band_allows(world, cfg, sx, sy, sz, |d| d.sugarcane_attempts) {
            continue;
        }
        SugarcaneFeature.place(world, rnd, sx, sy, sz);
    }
    if crate::gen_draw::one_in(rnd, r.pumpkin_chance) {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = y_in(rnd, r.pumpkin_y);
        let pz = z + rnd.next_int_bounded(16) + 8;
        if band_allows(world, cfg, px, py, pz, |d| d.flower_attempts) {
            PumpkinPatchFeature.place(world, rnd, px, py, pz);
        }
    }
    for _ in 0..crate::gen_draw::count(rnd, d.cactus_attempts) {
        let cx = x + rnd.next_int_bounded(16) + 8;
        let cy = y_in(rnd, r.cactus_y);
        let cz = z + rnd.next_int_bounded(16) + 8;
        if !band_allows(world, cfg, cx, cy, cz, |d| d.cactus_attempts) {
            continue;
        }
        CactusFeature.place(world, rnd, cx, cy, cz);
    }
    stage.switch(crate::gen_timing::Stage::Springs);
    if d.place_lakes {
        let ws = cfg.features.water_spring;
        for _ in 0..crate::gen_draw::count(rnd, ws.count) {
            let fx = x + rnd.next_int_bounded(16) + 8;
            let inner = rnd.next_int_bounded(ws.span) + ws.off;
            let fy = rnd.next_int_bounded(inner);
            let fz = z + rnd.next_int_bounded(16) + 8;
            LiquidFallFeature { liquid: FLOWING_WATER }.place(world, rnd, fx, fy, fz);
        }
        let ls = cfg.features.lava_spring;
        for _ in 0..crate::gen_draw::count(rnd, ls.count) {
            let fx = x + rnd.next_int_bounded(16) + 8;
            let a = rnd.next_int_bounded(ls.span) + ls.off;
            let b = rnd.next_int_bounded(a) + ls.off2;
            let fy = rnd.next_int_bounded(b);
            let fz = z + rnd.next_int_bounded(16) + 8;
            LiquidFallFeature { liquid: FLOWING_LAVA }.place(world, rnd, fx, fy, fz);
        }
    }
    drop(stage);
    // (WG-F4) the feature rules of a custom biome, after everything the biome did before
    if d.biome > 22 {
        if let Some(ext) = cfg.band_biome(d.biome).and_then(|b| b.decoration.as_ref()).filter(|e| !e.features.is_empty()) {
            run_feature_rules(world, rnd, cfg, d, ext, x, z);
        }
    }
}

/// WG-F4: whether a rule's `place` accepts the column (x, z): `Surface` = the top of the column is dry, `Underwater` = it is water.
fn placement_ok(world: &mut World, place: Placement, x: i32, z: i32) -> bool {
    if matches!(place, Placement::Anywhere | Placement::CaveFloor) {
        return true;
    }
    let top = world.get_height(x, z) - 1;
    let wet = matches!(world.get_block(x, top, z), WATER | FLOWING_WATER);
    (place == Placement::Underwater) == wet
}

fn in_range(y: i32, r: Option<YRange>) -> bool {
    r.is_none_or(|r| y >= r.min && y < r.max)
}

/// The vanilla draw range of a feature that draws a height (the config's `decoration.*_y`).
fn default_y(cfg: &GenConfig, f: FeatureKind) -> YRange {
    let r = &cfg.decoration;
    match f {
        FeatureKind::Grass | FeatureKind::Fern => r.grass_y,
        FeatureKind::Flower | FeatureKind::Rose => r.flower_y,
        FeatureKind::BrownMushroom | FeatureKind::RedMushroom => r.mushroom_y,
        FeatureKind::Reeds => r.sugarcane_y,
        FeatureKind::Cactus => r.cactus_y,
        FeatureKind::Pumpkin | FeatureKind::Melon => r.pumpkin_y,
        FeatureKind::LilyPad => r.lily_pad_y,
        FeatureKind::DeadBush => r.dead_bush_y,
        FeatureKind::Ore => YRange::new(0, 64),
        FeatureKind::WaterLake => YRange::new(0, cfg.features.water_lake_y.max(1)),
        FeatureKind::LavaLake => YRange::new(0, cfg.features.lava_lake_surface.max(1)),
        FeatureKind::WaterSpring => YRange::new(0, (cfg.features.water_spring.off + cfg.features.water_spring.span).max(1)),
        FeatureKind::LavaSpring => YRange::new(0, (cfg.features.lava_spring.off + cfg.features.lava_spring.span).max(1)),
        _ => YRange::new(0, 256),
    }
}

/// WG-F4: the rules of a custom biome's `decoration.features`, in order. Each attempt draws its column (x, z, +8 like the decorator's
/// features; ores like `placeVeins` without the 8) and, for a feature that draws a height, the height; `place` and the ground height then judge
/// it, so a rule's stream does not depend on the world around it.
fn run_feature_rules(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, d: &BiomeDecorator, ext: &DecorationExt, x: i32, z: i32) {
    run_rules(world, rnd, cfg, d, ext, x, z, None);
}

/// A band biome the cells of the decorated area name, with the block rows its cells span (`min..max`, the lowest cell bottom to one over the
/// highest cell top): the rules of the band run only in its cells.
#[derive(Clone, Copy)]
struct BandCell {
    id: u8,
    min: i32,
    max: i32,
}

/// WG-BF1: the feature rules of every band biome with cells in the 2x2 chunks the population of chunk (cx, cz) reaches, in id order, after the
/// chunk biome's own decoration. An attempt draws its column and height as a surface biome's rule does (a rule without `y` draws over the rows
/// of the band's cells) and is dropped unless the cell holding it names the band biome; a rule whose `y` misses all the band's cells is skipped
/// whole. A config whose band biomes have no rules (every config before this) or a chunk without cells returns at once: no draw.
fn run_band_rules(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, cx: i32, cz: i32) {
    if !cfg.band_biomes.iter().any(|b| b.decoration.as_ref().is_some_and(|e| !e.features.is_empty())) {
        return;
    }
    for (id, min, max) in world.band_presence(cx, cz) {
        let Some(ext) = cfg.band_biome(i32::from(id)).and_then(|b| b.decoration.as_ref()).filter(|e| !e.features.is_empty()) else { continue };
        run_rules(world, rnd, cfg, cfg.decorator(i32::from(id)), ext, cx * 16, cz * 16, Some(BandCell { id, min, max }));
    }
}

#[allow(clippy::too_many_arguments)]
fn run_rules(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, d: &BiomeDecorator, ext: &DecorationExt, x: i32, z: i32, band: Option<BandCell>) {
    let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Plants);
    let r = &cfg.decoration;
    let mix = Mix { trees: &ext.trees, custom: &ext.custom_trees };
    for rule in &ext.features {
        // (a band rule whose heights miss every cell of the band can place nothing)
        if band.is_some_and(|b| rule.y.is_some_and(|y| y.max <= b.min || y.min >= b.max)) {
            continue;
        }
        for _ in 0..crate::gen_draw::count(rnd, rule.count) {
            run_rule_attempt(world, rnd, cfg, d, mix, rule, r, x, z, band);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_rule_attempt(
    world: &mut World,
    rnd: &JavaRandom,
    cfg: &GenConfig,
    d: &BiomeDecorator,
    mix: Mix,
    rule: &FeatureRule,
    r: &crate::gen_config::DecorationRules,
    x: i32,
    z: i32,
    band: Option<BandCell>,
) {
    use FeatureKind as F;
    // (veins and lakes of a band biome reach down to the band's bottom when it lies in the deep band; everything else keeps the vanilla row 0)
    let floor = band.map_or(0, |b| b.min.min(0));
    let off = if rule.feature == F::Ore { 0 } else { 8 };
    let ax = x + rnd.next_int_bounded(16) + off;
    let az = z + rnd.next_int_bounded(16) + off;
    let cave = rule.place == Placement::CaveFloor;
    let ay = if rule.feature.draws_y() || cave {
        // (a cave floor rule draws a height for every feature; the ground features' default is the rock under the surface)
        let fallback = if rule.feature.draws_y() { default_y(cfg, rule.feature) } else { YRange::new(5, 60) };
        let range = rule.y.or(band.map(|b| YRange::new(b.min, b.max))).unwrap_or(fallback);
        y_in(rnd, range)
    } else {
        0
    };
    if !placement_ok(world, rule.place, ax, az) {
        return;
    }
    if let Some(b) = band {
        // the cell that holds the attempt: at the height drawn, or where the feature starts (the ground of a tree, a mushroom or a patch)
        // (a cave floor rule is judged where its height was drawn, a tree's ground included)
        let probe = match rule.feature {
            F::Tree | F::HugeMushroom if !cave => world.get_height(ax, az),
            F::SandPatch | F::GravelPatch | F::ClayPatch => world.get_surface_height(ax, az),
            _ => ay,
        };
        if world.band_id_at(ax, probe, az) != Some(b.id) {
            return;
        }
    }
    // (WG-TREES) the cave floor the attempt stands on, and the rule's conditions; pure, so no draws change
    let cave_y = if cave {
        match crate::placement_ext::cave_floor(world, ax, ay, az, rule.lava_gap.unwrap_or(0)) {
            Some(f) => Some(f),
            None => return,
        }
    } else {
        None
    };
    if rule.has_gates() {
        let gy = cave_y.unwrap_or_else(|| match rule.feature {
            F::Tree | F::HugeMushroom => world.get_height(ax, az),
            F::SandPatch | F::GravelPatch | F::ClayPatch => world.get_surface_height(ax, az),
            _ => ay,
        });
        let seed = world.source.as_ref().map_or(0, |s| s.seed);
        if !crate::placement_ext::gates_ok(world, rule, seed, ax, gy, az) {
            return;
        }
    }
    let ay = cave_y.unwrap_or(ay);
    // (a cave floor rule places plants in the dark: they need no light there)
    world.plants_ignore_light = cave;
    match rule.feature {
        F::Tree => {
            let ty = cave_y.unwrap_or_else(|| world.get_height(ax, az));
            if (cave || in_range(ty, rule.y)) && !on_blend_cliff(world, ax, az) {
                match rule.tree.as_ref().and_then(|n| mix.custom.iter().find(|t| &t.name == n)) {
                    Some(t) => {
                        crate::tree_custom::place_custom(world, rnd, t, ax, ty, az);
                    }
                    None if rule.tree.is_some() => {}
                    None => place_tree(world, rnd, d.biome, d.kind, mix, cave_y, ax, az),
                }
            }
        }
        F::HugeMushroom => {
            let my = cave_y.unwrap_or_else(|| world.get_height(ax, az));
            if cave || in_range(my, rule.y) {
                HugeMushroomFeature.place(world, rnd, ax, my, az);
            }
        }
        F::Melon => {
            MelonPatchFeature.place(world, rnd, ax, ay, az);
        }
        F::SandPatch | F::GravelPatch | F::ClayPatch => {
            let py = world.get_surface_height(ax, az);
            if !in_range(py, rule.y) || on_blend_cliff(world, ax, az) {
                return;
            }
            match rule.feature {
                F::SandPatch => BlockPatchFeature { block: 12, size: rule.size.unwrap_or(r.sand_size) }.place(world, rnd, ax, py, az),
                F::GravelPatch => BlockPatchFeature { block: 13, size: rule.size.unwrap_or(r.gravel_size) }.place(world, rnd, ax, py, az),
                _ => ClayPatchFeature { size: rule.size.unwrap_or(r.clay_size) }.place(world, rnd, ax, py, az),
            };
        }
        F::Grass => {
            TallPlantFeature { block: 31, variant: 1 }.place(world, rnd, ax, ay, az);
        }
        F::Fern => {
            TallPlantFeature { block: 31, variant: 2 }.place(world, rnd, ax, ay, az);
        }
        F::Flower => {
            PlantFeature { block: 37 }.place(world, rnd, ax, ay, az);
        }
        F::Rose => {
            PlantFeature { block: 38 }.place(world, rnd, ax, ay, az);
        }
        F::BrownMushroom => {
            PlantFeature { block: 39 }.place(world, rnd, ax, ay, az);
        }
        F::RedMushroom => {
            PlantFeature { block: 40 }.place(world, rnd, ax, ay, az);
        }
        F::Reeds => {
            SugarcaneFeature.place(world, rnd, ax, ay, az);
        }
        F::Cactus => {
            CactusFeature.place(world, rnd, ax, ay, az);
        }
        F::Pumpkin => {
            PumpkinPatchFeature.place(world, rnd, ax, ay, az);
        }
        F::DeadBush => {
            DeadBushFeature { block: 32 }.place(world, rnd, ax, ay, az);
        }
        F::LilyPad => {
            let mut ly = ay;
            while ly > 0 && world.get_block(ax, ly - 1, az) == 0 {
                ly -= 1;
            }
            LilyPadFeature.place(world, rnd, ax, ly, az);
        }
        F::Ore => {
            VeinFeature::new(rule.block.unwrap_or(16), rule.size.unwrap_or(8)).place_from(world, rnd, ax, ay, az, floor);
        }
        F::WaterLake => {
            LakeFeature { liquid: WATER }.place_from(world, rnd, ax, ay, az, floor);
        }
        F::LavaLake => {
            LakeFeature { liquid: LAVA }.place_from(world, rnd, ax, ay, az, floor);
        }
        F::WaterSpring => {
            LiquidFallFeature { liquid: FLOWING_WATER }.place(world, rnd, ax, ay, az);
        }
        F::LavaSpring => {
            LiquidFallFeature { liquid: FLOWING_LAVA }.place(world, rnd, ax, ay, az);
        }
    }
    world.plants_ignore_light = false;
}


/// `NetherChunkGenerator.populateChunk(source, chunkX, chunkZ)` with the generator's shared Random (not reseeded here:
/// it is still in the state `getChunk` of the last generated chunk left it - vanilla's).
pub fn populate_nether(world: &mut World, cx: i32, cz: i32) {
    world.fall_immediately = true;
    let x = cx.wrapping_mul(16);
    let z = cz.wrapping_mul(16);
    let random = world.source.as_ref().expect("populate needs the chunk source").nether.as_ref().expect("nether").random.clone();
    let rnd: &JavaRandom = &random;
    // the fortress
    crate::structure::StructureFeature::place_in_chunk(world, 0, rnd, cx, cz);
    for _ in 0..8 {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(120) + 4;
        let pz = z + rnd.next_int_bounded(16) + 8;
        liquid_pocket(world, rnd, FLOWING_LAVA, false, px, py, pz);
    }
    let n = rnd.next_int_bounded(rnd.next_int_bounded(10) + 1) + 1;
    for _ in 0..n {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(120) + 4;
        let pz = z + rnd.next_int_bounded(16) + 8;
        fire_patch(world, rnd, px, py, pz);
    }
    let n = rnd.next_int_bounded(rnd.next_int_bounded(10) + 1);
    for _ in 0..n {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(120) + 4;
        let pz = z + rnd.next_int_bounded(16) + 8;
        glowstone_cluster(world, rnd, px, py, pz);
    }
    for _ in 0..10 {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(128);
        let pz = z + rnd.next_int_bounded(16) + 8;
        glowstone_cluster(world, rnd, px, py, pz);
    }
    if rnd.next_int_bounded(1) == 0 {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(128);
        let pz = z + rnd.next_int_bounded(16) + 8;
        crate::feature::PlantFeature { block: 39 }.place(world, rnd, px, py, pz);
    }
    if rnd.next_int_bounded(1) == 0 {
        let px = x + rnd.next_int_bounded(16) + 8;
        let py = rnd.next_int_bounded(128);
        let pz = z + rnd.next_int_bounded(16) + 8;
        crate::feature::PlantFeature { block: 40 }.place(world, rnd, px, py, pz);
    }
    let quartz = crate::feature::VeinFeature { block: 153, size: 13, replaceable: NETHERRACK };
    for _ in 0..16 {
        let px = x + rnd.next_int_bounded(16);
        let py = rnd.next_int_bounded(108) + 10;
        let pz = z + rnd.next_int_bounded(16);
        quartz.place(world, rnd, px, py, pz);
    }
    for _ in 0..16 {
        let px = x + rnd.next_int_bounded(16);
        let py = rnd.next_int_bounded(108) + 10;
        let pz = z + rnd.next_int_bounded(16);
        liquid_pocket(world, rnd, FLOWING_LAVA, true, px, py, pz);
    }
    world.fall_immediately = false;
}

/// `LiquidPocketFeature(liquid, avoidAir).place`: below netherrack, in air or netherrack, with netherrack on four
/// sides and one open (unless `avoidAir`) or on all five: the liquid, ticked at once with the population Random.
#[allow(clippy::too_many_arguments)]
fn liquid_pocket(world: &mut World, rnd: &JavaRandom, liquid: i32, avoid_air: bool, x: i32, y: i32, z: i32) {
    if world.get_block(x, y + 1, z) != NETHERRACK {
        return;
    }
    let here = world.get_block(x, y, z);
    if here != 0 && here != NETHERRACK {
        return;
    }
    let sides = [(x - 1, y, z), (x + 1, y, z), (x, y, z - 1), (x, y, z + 1), (x, y - 1, z)];
    let mut rock = 0;
    for &(a, b, c) in &sides {
        if world.get_block(a, b, c) == NETHERRACK {
            rock += 1;
        }
    }
    let mut air = 0;
    for &(a, b, c) in &sides {
        if world.get_block(a, b, c) == 0 {
            air += 1;
        }
    }
    if (!avoid_air && rock == 4 && air == 1) || rock == 5 {
        world.set_block_with_metadata(x, y, z, liquid, 0, 2);
        world.do_ticks_immediately = true;
        world.tick_block(liquid, x, y, z, Some(rnd));
        world.do_ticks_immediately = false;
    }
}

/// `FirePatchFeature.place`: 64 tries for fire on top of netherrack.
fn fire_patch(world: &mut World, rnd: &JavaRandom, x: i32, y: i32, z: i32) {
    for _ in 0..64 {
        let px = x + rnd.next_int_bounded(8) - rnd.next_int_bounded(8);
        let py = y + rnd.next_int_bounded(4) - rnd.next_int_bounded(4);
        let pz = z + rnd.next_int_bounded(8) - rnd.next_int_bounded(8);
        if world.get_block(px, py, pz) == 0 && world.get_block(px, py - 1, pz) == NETHERRACK {
            world.set_block_with_metadata(px, py, pz, FIRE, 0, 2);
        }
    }
}

/// `GlowstoneClusterFeature` / `UpsideDownGlowstoneClusterFeature` (the same code): a glowstone under netherrack,
/// then 1500 tries below it for air touching exactly one glowstone.
fn glowstone_cluster(world: &mut World, rnd: &JavaRandom, x: i32, y: i32, z: i32) {
    if world.get_block(x, y, z) != 0 || world.get_block(x, y + 1, z) != NETHERRACK {
        return;
    }
    world.set_block_with_metadata(x, y, z, GLOWSTONE, 0, 2);
    for _ in 0..1500 {
        let px = x + rnd.next_int_bounded(8) - rnd.next_int_bounded(8);
        let py = y - rnd.next_int_bounded(12);
        let pz = z + rnd.next_int_bounded(8) - rnd.next_int_bounded(8);
        if world.get_block(px, py, pz) == 0 {
            let around = [(px - 1, py, pz), (px + 1, py, pz), (px, py - 1, pz), (px, py + 1, pz), (px, py, pz - 1), (px, py, pz + 1)];
            let n = around.iter().filter(|&&(a, b, c)| world.get_block(a, b, c) == GLOWSTONE).count();
            if n == 1 {
                world.set_block_with_metadata(px, py, pz, GLOWSTONE, 0, 2);
            }
        }
    }
}

/// `TheEndChunkGenerator.populateChunk`: the THE_END biome's `EndIslandDecorator.decorate` with `World.random`:
/// `placeVeins` (they find no stone, but draw), then a 1 in 5 obsidian pillar at the surface (with an ender crystal
/// on top: recorded, entities are not ported), and at chunk 0, 0 the ender dragon (recorded, its yaw drawn).
pub fn populate_end(world: &mut World, cx: i32, cz: i32) {
    world.fall_immediately = true;
    let x = cx.wrapping_mul(16);
    let z = cz.wrapping_mul(16);
    let biome = world.get_biome(x + 16, z + 16).id;
    assert_eq!(biome, 9, "the End's biome");
    let random = world.random.clone();
    let rnd: &JavaRandom = &random;
    let fresh = world.source.as_mut().unwrap().decorating.insert(biome);
    assert!(fresh, "RuntimeException: Already decorating!! (biome {biome})");
    let cfg = world.source.as_ref().expect("populate needs the chunk source").config.clone();
    end_island_decorate(world, rnd, &cfg, x, z);
    world.source.as_mut().unwrap().decorating.remove(&biome);
    world.fall_immediately = false;
}

/// `EndIslandDecorator.decorate()` (`TheEndBiome.decorate`): the veins, a 1 in 5 pillar, the dragon at chunk 0, 0. The End's own population
/// and a superflat world of biome 9 with `decoration` (`FlatChunkGenerator.populateChunk` -> `Biome.decorate`) both run it.
fn end_island_decorate(world: &mut World, rnd: &JavaRandom, cfg: &GenConfig, x: i32, z: i32) {
    place_veins(world, rnd, cfg, x, z);
    if rnd.next_int_bounded(5) == 0 {
        let px = x + rnd.next_int_bounded(16) + 8;
        let pz = z + rnd.next_int_bounded(16) + 8;
        let py = world.get_surface_height(px, pz);
        end_pillar(world, rnd, px, py, pz);
    }
    if x == 0 && z == 0 {
        // EnderDragonEntity(world) (the living constructor's Math.random draws), setPositionAndAngles(0, 128, 0, nextFloat * 360, 0)
        let mut d = world.new_animal(crate::entity::MobKind::EnderDragon, 0.0, 0.0, 0.0);
        let yaw = rnd.next_float() * 360.0f32;
        World::set_position_and_angles(&mut d.base, &mut d.living, 0.0, 128.0, 0.0, yaw, 0.0);
        // (recorded where the entity stands: `setPositionAndAngles` adds the eye height)
        world.end_entities.push(("EnderDragon".to_string(), d.base.x, d.base.y, d.base.z, yaw));
        world.add_entity(crate::entity::Entity::PathMob(Box::new(d)));
    }
}

/// `EndPillarFeature(END_STONE).place`: on end stone, a pillar of obsidian (height 6..37, radius 1..4) where the whole
/// disc below is end stone, capped by bedrock with an ender crystal.
fn end_pillar(world: &mut World, rnd: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
    const END_STONE: i32 = 121;
    if !(world.get_block(x, y, z) == 0 && world.get_block(x, y - 1, z) == END_STONE) {
        return false;
    }
    let height = rnd.next_int_bounded(32) + 6;
    let r = rnd.next_int_bounded(4) + 1;
    for bx in x - r..=x + r {
        for bz in z - r..=z + r {
            let (dx, dz) = (bx - x, bz - z);
            if dx * dx + dz * dz <= r * r + 1 && world.get_block(bx, y - 1, bz) != END_STONE {
                return false;
            }
        }
    }
    let mut by = y;
    while by < y + height && by < 128 {
        for bx in x - r..=x + r {
            for bz in z - r..=z + r {
                let (dx, dz) = (bx - x, bz - z);
                if dx * dx + dz * dz <= r * r + 1 {
                    world.set_block_with_metadata(bx, by, bz, 49, 0, 2);
                }
            }
        }
        by += 1;
    }
    // EnderCrystalEntity(world), setPositionAndAngles(x + 0.5F, y + height, z + 0.5F, nextFloat * 360, 0), addEntity
    let mut crystal = crate::entity::CrystalEntity::new(world.entity_randoms);
    let yaw = rnd.next_float() * 360.0f32;
    crystal.place((x as f32 + 0.5f32) as f64, (y + height) as f64, (z as f32 + 0.5f32) as f64, yaw);
    // (recorded where the entity stands: `setPositionAndAngles` adds the eye height)
    world.end_entities.push(("EnderCrystal".to_string(), crystal.base.x, crystal.base.y, crystal.base.z, yaw));
    world.add_entity(crate::entity::Entity::Crystal(crystal));
    world.set_block_with_metadata(x, y + height, z, 7, 0, 2);
    true
}

#[cfg(test)]
mod custom_animal_tests {
    use super::*;

    fn config_with(creatures: &[&str]) -> GenConfig {
        let mut cfg = GenConfig::default();
        let mut b = mc_worldgen_config::BandBiome::frozen_peaks();
        b.name = "crystal_forest".into();
        b.id = 44;
        b.decorator.biome = 44;
        b.spawns.creatures = creatures.iter().map(|n| mc_worldgen_config::SpawnEntry::new(n, 10, 1, 2)).collect();
        cfg.band_biomes.push(b);
        cfg
    }

    /// A surface biome's creature list holding monsters, bats or squid (a config that skipped the validation) reaches only the animals
    /// chunk population can place, and placing a name it cannot place does nothing: a chunk of the biome must populate.
    #[test]
    fn a_creature_list_with_other_mobs_does_not_take_the_chunk_down() {
        let cfg = config_with(&["Bat", "Zombie", "Pig", "Squid", "Sheep"]);
        let names: Vec<_> = creature_entries_in(&cfg, 44).iter().map(|e| e.0).collect();
        assert_eq!(names, ["Pig", "Sheep"]);
        assert!(creature_entries_in(&config_with(&["Bat", "Zombie", "Squid"]), 44).is_empty());
        let mut w = World::new(true);
        w.populate_entities = true;
        w.insert_chunk(crate::chunk::Chunk::empty(0, 0));
        for name in ["Bat", "Zombie", "Squid", "Skeleton", "Nonsense"] {
            w.population_spawn(name, 1.5, 64.0, 1.5, 0.0, -1);
        }
        assert!(w.entity_order.is_empty(), "nothing was made");
        w.population_spawn("Pig", 1.5, 64.0, 1.5, 0.0, -1);
        assert_eq!(w.entity_order.len(), 1, "a pig is");
    }
}

#[cfg(test)]
mod lake_chance_tests {
    use super::*;

    #[test]
    fn unset_is_vanilla_and_a_biome_number_replaces_the_world_one() {
        let mut cfg = GenConfig::default();
        // unset: the world-wide values, and no water lakes in deserts
        assert_eq!(lake_chances(&cfg, 1), (4.0, 8.0));
        assert_eq!(lake_chances(&cfg, DESERT), (0.0, 8.0));
        assert_eq!(lake_chances(&cfg, DESERT_HILLS), (0.0, 8.0));
        // set: the biome's own, a desert included; 0 = none; the other biomes keep the world value
        for d in cfg.decorators.iter_mut() {
            match d.biome {
                1 => d.water_lake_chance = Some(1.0),
                4 => d.water_lake_chance = Some(0.0),
                2 => d.water_lake_chance = Some(2.5),
                3 => d.lava_lake_chance = Some(0.0),
                _ => {}
            }
        }
        assert_eq!(lake_chances(&cfg, 1), (1.0, 8.0));
        assert_eq!(lake_chances(&cfg, 4), (0.0, 8.0));
        assert_eq!(lake_chances(&cfg, DESERT), (2.5, 8.0));
        assert_eq!(lake_chances(&cfg, 3), (4.0, 0.0));
        assert_eq!(lake_chances(&cfg, 5), (4.0, 8.0));
        // world-wide 0 is none for every biome that does not say otherwise
        cfg.features.water_lake_chance = 0.0;
        cfg.features.lava_lake_chance = 0.0;
        assert_eq!(lake_chances(&cfg, 5), (0.0, 0.0));
        assert_eq!(lake_chances(&cfg, 1), (1.0, 0.0));
    }
}
