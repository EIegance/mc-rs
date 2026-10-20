//! The dedicated server's start-up up to the saved spawn area (`ServerWorld.initSpawnPoint`,
//! `MinecraftServer.prepareWorlds`), bug-for-bug, for a fresh world. The tick loop is not ported.

use crate::biome_layer::WorldGeneratorType;
use crate::world::{ChunkSource, World};
use mc_jvm::JavaRandom;

/// `BiomeSource.biomesForSpawnPoint`: forest, plains, taiga, taiga hills, forest hills, jungle, jungle hills.
const SPAWN_BIOMES: [i32; 7] = [4, 1, 5, 19, 18, 21, 22];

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

/// `ServerWorld.initSpawnPoint` (overworld, no bonus chest): `findBiome(0, 0, 256, spawn biomes, new Random(seed))`,
/// then random steps (`nextInt(64) - nextInt(64)`) until the surface block is grass (at most 1000), y 64. Every
/// probe of the surface loads (generates and possibly populates) chunks.
pub fn init_spawn_point(world: &mut World, seed: i64) -> (i32, i32, i32) {
    // Dimension.getMinSpawnY: 4 in a superflat world, else 64
    let spawn_y = world.min_spawn_y();
    let random = JavaRandom::new(seed);
    let found = {
        let source = world.source.as_mut().expect("chunk source");
        source.generator.biome_source.find_biome(0, 0, 256, &SPAWN_BIOMES, &random)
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
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(seed, options, structures)));
    let spawn = init_spawn_point(&mut world, seed);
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
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::new(seed, generator_type, structures)));
    let spawn = init_spawn_point(&mut world, seed);
    prepare_spawn_area(&mut world, spawn);
    world.spawn_point = spawn;
    StartedWorld { world, spawn }
}
