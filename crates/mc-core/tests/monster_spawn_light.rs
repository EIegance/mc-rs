//! The extension `monster-spawn-max-light` (PT3): `MonsterEntity.canSpawnAtLightLevel` keeps vanilla's two draws (the sky light against
//! `nextInt(32)`, then the brightness against `nextInt(8)`) and only caps the second threshold. At 7 (the default) nothing changes.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::MobKind;
use mc_core::server;
use mc_core::world::LightType;
use mc_jvm::JavaRandom;

/// A sealed stone corridor of air (9 blocks along x, one row high, dark: no sky), with a torch at its west end: the brightness
/// 8 blocks east of the torch is 14 - 8 = 6. Returns the world and the mob's feet block.
fn dark_corridor() -> (mc_core::world::World, (i32, i32, i32)) {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let (sx, _, sz) = world.spawn_point;
    let (x0, y0, z0) = (sx + 40, 10, sz + 40);
    for x in x0 - 1..=x0 + 10 {
        for y in y0 - 1..=y0 + 2 {
            for z in z0 - 1..=z0 + 1 {
                let air = y == y0 && z == z0 && x >= x0 && x <= x0 + 9;
                world.set_block_with_metadata(x, y, z, if air { 0 } else { 1 }, 0, 2);
            }
        }
    }
    world.set_block_with_metadata(x0, y0, z0, 50, 0, 2);
    (world, (x0 + 8, y0, z0))
}

/// `MonsterEntity.canSpawnAtLightLevel` as vanilla computes it, from the same Random stream.
fn vanilla_says(seed: i64, brightness: i32) -> bool {
    let r = JavaRandom::new(seed);
    let _sky_draw = r.next_int_bounded(32); // sky 0 is never above it, but the draw is made
    brightness <= r.next_int_bounded(8)
}

#[test]
fn the_default_is_vanilla_and_the_threshold_is_the_same_random_draw() {
    assert_eq!(mc_core::world::VANILLA_MONSTER_SPAWN_MAX_LIGHT, 7);
    assert_eq!(mc_core::world::World::new(true).monster_spawn_max_light, 7);
    let (mut world, (x, y, z)) = dark_corridor();
    assert_eq!(world.get_light(LightType::Sky, x, y, z), 0, "no sky in the corridor");
    let level = world.get_raw_brightness(x, y, z);
    assert_eq!(level, 6, "the torch's 14 less 8 blocks");
    for seed in 0..300i64 {
        let mut mob = world.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
        mob.living.random = JavaRandom::new(seed);
        assert_eq!(world.monster_light_ok(&mob.base, &mob.living), vanilla_says(seed, level), "seed {seed}: vanilla at 7");
    }
}

#[test]
fn a_lower_cap_refuses_the_brightness_it_refuses_and_keeps_the_draws() {
    let (mut world, (x, y, z)) = dark_corridor();
    let level = world.get_raw_brightness(x, y, z);
    for cap in [0, 5] {
        world.monster_spawn_max_light = cap;
        let mut spawned = 0;
        for seed in 0..300i64 {
            let mut mob = world.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
            mob.living.random = JavaRandom::new(seed);
            let ok = world.monster_light_ok(&mob.base, &mob.living);
            // the cap is the vanilla threshold's minimum: the same draw, the same sky check
            assert_eq!(ok, level <= vanilla_threshold(seed).min(cap), "cap {cap} seed {seed}");
            spawned += ok as i32;
            // the draws advanced exactly as vanilla's: the next value is the one a fresh stream gives after the two draws
            let r = JavaRandom::new(seed);
            r.next_int_bounded(32);
            r.next_int_bounded(8);
            assert_eq!(mob.living.random.next_int_bounded(1000), r.next_int_bounded(1000), "cap {cap} seed {seed}: draws");
        }
        assert_eq!(spawned, 0, "brightness {level} is above the cap {cap}: never spawns");
    }
}

/// The second draw of vanilla's `canSpawnAtLightLevel` for a seed (after the sky draw).
fn vanilla_threshold(seed: i64) -> i32 {
    let r = JavaRandom::new(seed);
    r.next_int_bounded(32);
    r.next_int_bounded(8)
}
