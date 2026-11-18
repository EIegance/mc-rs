//! The dedicated server's start-up up to the saved spawn area (`ServerWorld.initSpawnPoint`,
//! `MinecraftServer.prepareWorlds`), bug-for-bug, for a fresh world. The tick loop is not ported.

use crate::biome_layer::WorldGeneratorType;
use crate::world::{ChunkSource, World};
use mc_jvm::JavaRandom;

/// A freshly started server's overworld: the world and its spawn point.
pub struct StartedWorld {
    pub world: World,
    pub spawn: (i32, i32, i32),
}

/// `World.getSurfaceBlock(x, z)`: from y 63 up to the first block with air above it.
fn surface_block(world: &mut World, x: i32, z: i32) -> i32 {
    let mut y = 63;
    while !world.is_air(x, y + 1, z) {
        y += 1;
    }
    world.get_block(x, y, z)
}

/// `ServerWorld.initSpawnPoint` (overworld; the bonus chest is [`place_bonus_chest`], the caller's step after it): `findBiome(0, 0, 256, spawn biomes, new Random(seed))`,
/// then random steps (`nextInt(64) - nextInt(64)`) until the surface block is grass (at most 1000), y 64. Every
/// probe of the surface loads (generates and possibly populates) chunks.
pub fn init_spawn_point(world: &mut World, seed: i64) -> (i32, i32, i32) {
    // Dimension.getMinSpawnY: 4 in a superflat world, else 64
    let spawn_y = world.min_spawn_y();
    let random = JavaRandom::new(seed);
    let found = {
        let source = world.source.as_mut().expect("chunk source");
        // (vanilla's forest, plains, taiga, taiga hills, forest hills, jungle, jungle hills, and the config's custom land biomes)
        let allowed = source.generator.spawn_biomes();
        source.generator.biome_source.find_biome(0, 0, 256, &allowed, &random)
    };
    // vanilla logs "Unable to find spawn biome" and starts at 0, 0
    let (mut x, mut z) = found.unwrap_or((0, 0));
    let mut tries = 0;
    while surface_block(world, x, z) != 2 {
        x += random.next_int_bounded(64) - random.next_int_bounded(64);
        z += random.next_int_bounded(64) - random.next_int_bounded(64);
        tries += 1;
        if tries == 1000 {
            break;
        }
    }
    (x, spawn_y, z)
}

/// `ServerWorld.placeBonusChest`: up to ten tries around the spawn point (`World.random`: `nextInt(6) - nextInt(6)` for x then z)
/// at the surface height + 1, each a `BonusChestFeature` of the bonus loot table with 10 picks, the first that places ends it.
/// Returns the number of tries made (1 to 10; 10 also when none placed the chest).
pub fn place_bonus_chest(world: &mut World, spawn: (i32, i32, i32)) -> usize {
    let feature = crate::feature::BonusChestFeature { loot: crate::feature::bonus_chest_loot(), amount: 10 };
    let random = world.random.clone();
    let mut tries = 0;
    for _ in 0..10 {
        tries += 1;
        let x = spawn.0 + random.next_int_bounded(6) - random.next_int_bounded(6);
        let z = spawn.2 + random.next_int_bounded(6) - random.next_int_bounded(6);
        let y = world.get_surface_height(x, z) + 1;
        if feature.place(world, &random, x, y, z) {
            break;
        }
    }
    tries
}

/// `MinecraftServer.prepareWorlds`: load the 25x25 chunks around the spawn point, x outer, z inner.
pub fn prepare_spawn_area(world: &mut World, spawn: (i32, i32, i32)) {
    // the performance layer: the area (and the ring its population may generate), in loading order
    let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
    let mut keys: Vec<(i32, i32)> = (-192..=192).step_by(16).flat_map(|dx| (-192..=192).step_by(16).map(move |dz| ((spawn.0 + dx) >> 4, (spawn.2 + dz) >> 4))).collect();
    for dx in -13..=13 {
        for dz in -13..=13 {
            if dx == -13 || dx == 13 || dz == -13 || dz == 13 {
                keys.push((sx + dx, sz + dz));
            }
        }
    }
    world.prefetch_chunks(&keys);
    let mut dx = -192;
    while dx <= 192 {
        let mut dz = -192;
        while dz <= 192 {
            world.load_chunk((spawn.0 + dx) >> 4, (spawn.2 + dz) >> 4);
            dz += 16;
        }
        dx += 16;
    }
}

/// [`start_with`] for a superflat world (`level-type=FLAT`, `generator-settings` = `options`).
pub fn start_flat(seed: i64, options: &str, structures: bool) -> StartedWorld {
    start_flat_bonus(seed, options, structures, false)
}

/// [`start_flat`] with the bonus chest of `WorldSettings.enableBonusChest` (`ServerWorld.initSpawnPoint`: placed right after the
/// spawn search, before the spawn area is prepared).
pub fn start_flat_bonus(seed: i64, options: &str, structures: bool, bonus_chest: bool) -> StartedWorld {
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(seed, options, structures)));
    let spawn = init_spawn_point(&mut world, seed);
    if bonus_chest {
        place_bonus_chest(&mut world, spawn);
    }
    prepare_spawn_area(&mut world, spawn);
    world.spawn_point = spawn;
    StartedWorld { world, spawn }
}

/// A dedicated server's first start of a world with `generate-structures=false`: the spawn search, then the spawn
/// area (generated and populated), as saved on shutdown.
pub fn start(seed: i64, generator_type: WorldGeneratorType) -> StartedWorld {
    start_with(seed, generator_type, false)
}

/// [`start`] with `generate-structures` given.
pub fn start_with(seed: i64, generator_type: WorldGeneratorType, structures: bool) -> StartedWorld {
    start_with_bonus(seed, generator_type, structures, false)
}

/// [`start_with`] with the bonus chest (see [`start_flat_bonus`]).
pub fn start_with_bonus(seed: i64, generator_type: WorldGeneratorType, structures: bool, bonus_chest: bool) -> StartedWorld {
    start_with_config(seed, generator_type, structures, bonus_chest, crate::gen_config::for_world(generator_type), None)
}

/// [`start_with_bonus`] with the world's generator config and, for the extension `worldgen`, the stamp its chunks get (`None` = vanilla,
/// unstamped: the default).
pub fn start_with_config(
    seed: i64,
    generator_type: WorldGeneratorType,
    structures: bool,
    bonus_chest: bool,
    config: std::sync::Arc<crate::gen_config::GenConfig>,
    stamp: Option<crate::chunk::GenStamp>,
) -> StartedWorld {
    start_with_bounds(seed, generator_type, structures, bonus_chest, config, stamp, mc_worldgen_config::WorldBounds::VANILLA)
}

/// [`start_with_config`] for a world with vertical bounds (WG-D2, the extension `worldgen`): the bounds are set before the spawn area is
/// generated, so its terrain is as tall as the config asks for (WG-D7) and its chunks have their bands.
pub fn start_with_bounds(
    seed: i64,
    generator_type: WorldGeneratorType,
    structures: bool,
    bonus_chest: bool,
    config: std::sync::Arc<crate::gen_config::GenConfig>,
    stamp: Option<crate::chunk::GenStamp>,
    bounds: mc_worldgen_config::WorldBounds,
) -> StartedWorld {
    start_with_custom(seed, generator_type, structures, bonus_chest, config, stamp, bounds, None)
}

/// [`start_with_bounds`] with the custom structures of the world's content packs (ST-4; `None` = vanilla): they are set before the spawn area is
/// generated, so villages and structures in it have them too.
#[allow(clippy::too_many_arguments)]
pub fn start_with_custom(
    seed: i64,
    generator_type: WorldGeneratorType,
    structures: bool,
    bonus_chest: bool,
    config: std::sync::Arc<crate::gen_config::GenConfig>,
    stamp: Option<crate::chunk::GenStamp>,
    bounds: mc_worldgen_config::WorldBounds,
    custom: Option<std::sync::Arc<crate::structure::custom::CustomStructures>>,
) -> StartedWorld {
    start_with_content(seed, generator_type, structures, bonus_chest, config, stamp, bounds, custom, None)
}

/// [`start_with_custom`] with the loot tables of the world's content packs (ST-6; `None` = vanilla), set before the spawn area is generated, so the
/// chests of its structures and the bonus chest use them.
#[allow(clippy::too_many_arguments)]
pub fn start_with_content(
    seed: i64,
    generator_type: WorldGeneratorType,
    structures: bool,
    bonus_chest: bool,
    config: std::sync::Arc<crate::gen_config::GenConfig>,
    stamp: Option<crate::chunk::GenStamp>,
    bounds: mc_worldgen_config::WorldBounds,
    custom: Option<std::sync::Arc<crate::structure::custom::CustomStructures>>,
    loot: Option<std::sync::Arc<crate::loot::LootRegistry>>,
) -> StartedWorld {
    let mut world = World::new(true);
    world.set_loot(loot);
    let mut source = ChunkSource::with_config(seed, generator_type, structures, config);
    source.gen_stamp = stamp;
    source.set_custom_structures(custom);
    world.source = Some(Box::new(source));
    world.set_bounds(bounds);
    if bounds.min_y < 0 {
        world.enable_deep_generation();
    }
    let spawn = init_spawn_point(&mut world, seed);
    if bonus_chest {
        place_bonus_chest(&mut world, spawn);
    }
    prepare_spawn_area(&mut world, spawn);
    world.spawn_point = spawn;
    StartedWorld { world, spawn }
}
