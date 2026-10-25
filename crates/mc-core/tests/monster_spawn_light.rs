//! The extension `monster-spawn-max-light` (PT3, reworked 2026-10-25): `MonsterEntity.canSpawnAtLightLevel` keeps vanilla's two draws
//! (the sky light against `nextInt(32)`, then the brightness against `nextInt(8)`) and vanilla's rule on the combined, sky-darkened
//! brightness; the limit applies to the BLOCK light alone (as 1.18+ does), so the sky at night no longer stops the surface spawns.
//! At 7 (the default) nothing changes.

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
    assert_eq!(mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT, 7);
    assert_eq!(mc_core::world::World::new(true).monster_spawn_block_light_limit, 7);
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
        world.monster_spawn_block_light_limit = cap;
        let mut spawned = 0;
        for seed in 0..300i64 {
            let mut mob = world.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
            mob.living.random = JavaRandom::new(seed);
            let ok = world.monster_light_ok(&mob.base, &mob.living);
            // vanilla's rule, and the block light (6 here) within the limit: never, for these limits
            assert_eq!(ok, level <= vanilla_threshold(seed) && 6 <= cap, "cap {cap} seed {seed}");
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

/// A slab on the surface (stone floor at y 199, open sky above) with the sky darkened as at night (ambient darkness 11: sky light 15
/// gives brightness 4); returns the world and the mob's feet block. A torch goes `torch_dx` blocks east of it when given.
fn night_surface(torch_dx: Option<i32>) -> (mc_core::world::World, (i32, i32, i32)) {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let (sx, _, sz) = world.spawn_point;
    let (x0, z0) = (sx + 40, sz + 40);
    let y0 = 200;
    for x in x0 - 3..=x0 + 13 {
        for z in z0 - 3..=z0 + 3 {
            world.set_block_with_metadata(x, y0 - 1, z, 1, 0, 2);
        }
    }
    if let Some(dx) = torch_dx {
        world.set_block_with_metadata(x0 + dx, y0, z0, 50, 0, 2);
    }
    world.ambient_darkness = 11;
    (world, (x0, y0, z0))
}

/// `canSpawnAtLightLevel` as vanilla computes it for a sky light of 15 and a darkened brightness of `brightness`.
fn vanilla_says_open_sky(seed: i64, brightness: i32) -> bool {
    let r = JavaRandom::new(seed);
    if 15 > r.next_int_bounded(32) {
        return false;
    }
    brightness <= r.next_int_bounded(8)
}

/// How many of 400 seeds let a zombie at the feet block spawn.
fn spawning_seeds(world: &mut mc_core::world::World, (x, y, z): (i32, i32, i32)) -> usize {
    (0..400i64)
        .filter(|seed| {
            let mut mob = world.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
            mob.living.random = JavaRandom::new(*seed);
            world.monster_light_ok(&mob.base, &mob.living)
        })
        .count()
}

#[test]
fn the_night_surface_spawns_with_the_limit_at_zero() {
    let (mut world, (x, y, z)) = night_surface(None);
    assert_eq!(world.get_light(LightType::Sky, x, y, z), 15, "open sky");
    assert_eq!(world.get_raw_brightness(x, y, z), 4, "the night sky darkened to 4");
    assert_eq!(world.get_raw_block_light(x, y, z), 0, "no block light");
    let mut vanilla_yes = 0;
    for limit in [7, 0] {
        world.monster_spawn_block_light_limit = limit;
        let mut yes = 0;
        for seed in 0..400i64 {
            let mut mob = world.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
            mob.living.random = JavaRandom::new(seed);
            let ok = world.monster_light_ok(&mob.base, &mob.living);
            assert_eq!(ok, vanilla_says_open_sky(seed, 4), "limit {limit} seed {seed}: the night surface is vanilla's answer");
            // the draws: exactly vanilla's two
            let r = JavaRandom::new(seed);
            r.next_int_bounded(32);
            r.next_int_bounded(8);
            assert_eq!(mob.living.random.next_int_bounded(1000), r.next_int_bounded(1000), "limit {limit} seed {seed}: draws");
            yes += ok as i32;
        }
        assert!(yes > 20, "limit {limit}: some seeds spawn on the night surface ({yes})");
        if limit == 7 {
            vanilla_yes = yes;
        } else {
            assert_eq!(yes, vanilla_yes, "limit 0 equals vanilla on a surface without block light");
        }
    }
}

#[test]
fn a_torch_still_stops_the_night_surface_spawn_at_limit_zero() {
    // a torch beside the feet block: block light 13, combined 13 > nextInt(8): vanilla refuses it too
    let (mut world, pos) = night_surface(Some(1));
    assert_eq!(world.get_raw_block_light(pos.0, pos.1, pos.2), 13);
    assert_eq!(spawning_seeds(&mut world, pos), 0, "vanilla: a torch next to the spot");
    world.monster_spawn_block_light_limit = 0;
    assert_eq!(spawning_seeds(&mut world, pos), 0, "limit 0");
    // a torch 11 blocks away: block light 3, below the night sky's 4, so vanilla's rule is the sky's; only the limit can refuse it
    let (mut world, pos) = night_surface(Some(11));
    assert_eq!(world.get_raw_block_light(pos.0, pos.1, pos.2), 3);
    assert_eq!(world.get_raw_brightness(pos.0, pos.1, pos.2), 4, "the combined brightness is the sky's");
    let vanilla = spawning_seeds(&mut world, pos);
    assert!(vanilla > 20, "vanilla spawns here ({vanilla})");
    world.monster_spawn_block_light_limit = 3;
    assert_eq!(spawning_seeds(&mut world, pos), vanilla, "a limit equal to the block light allows it");
    world.monster_spawn_block_light_limit = 2;
    assert_eq!(spawning_seeds(&mut world, pos), 0, "a limit below the block light refuses it");
}
