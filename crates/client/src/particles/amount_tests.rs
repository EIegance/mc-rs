//! VK-P: the particle amounts (`particle_amount_<group>`), `potion_particles` and `far_block_particles`. A dropped particle is still
//! made, so every draw of its construction happens and the world's and the particles' Random streams are the same at any amount; the
//! keep draws come from the manager's own Random; the defaults change nothing.

use super::*;
use crate::gfx_options::{ParticleOptions, PARTICLE_GROUPS};
use crate::render_world::Colormaps;
use mc_core::chunk::Chunk;
use mc_core::world::World;

/// Particles of every factory path that draws: the groups of the amounts all appear in them.
const NAMES: [&str; 13] = ["smoke", "flame", "reddust", "crit", "spell", "portal", "splash", "bubble", "lava", "largesmoke", "mobSpell", "witchMagic", "heart"];

fn manager(seed: i64, amount: u8) -> ParticleManager {
    let mut pm = ParticleManager::new(seed);
    pm.settings.camera = (0.0, 0.0, 0.0);
    pm.settings.particles = 0;
    pm.opts = ParticleOptions { amounts: [amount; PARTICLE_GROUPS.len()], ..ParticleOptions::default() };
    pm
}

/// The position of the i-th make: a few blocks from the camera (inside the cull).
fn at(i: usize) -> (f64, f64, f64) {
    ((i % 9) as f64 * 0.7 - 3.0, (i % 5) as f64 * 0.4 + 0.5, (i % 7) as f64 * 0.6 - 2.0)
}

/// Makes `n` rounds of every name in [`NAMES`]; the outcomes in order.
fn make(pm: &mut ParticleManager, w: &mut World, n: usize) -> Vec<Made> {
    let mut out = Vec::new();
    for i in 0..n {
        let (x, y, z) = at(i);
        for name in NAMES {
            out.push(pm.try_make(w, name, x, y, z, 0.01 * i as f64, 0.02, -0.01));
        }
    }
    out
}

/// The states of the streams a make draws from: the particles' own, the tick's, `Math.random`, the seeds of the particles, the world's.
fn streams(pm: &ParticleManager, w: &World) -> [i64; 5] {
    [pm.rnd.internal_seed(), pm.wrnd.internal_seed(), pm.math.internal_seed(), pm.seeder.internal_seed(), w.random.internal_seed()]
}

/// A stone plateau (y 0..=63) over 5 x 5 chunks around the origin (as the event tests').
fn plateau() -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

fn colors() -> Colormaps {
    Colormaps { grass: vec![0xFF48B518; 256 * 256], foliage: vec![0xFF48B518; 256 * 256] }
}

#[test]
fn the_drops_leave_the_world_and_particle_streams_as_vanilla() {
    let mut runs = Vec::new();
    for amount in [100u8, 50, 0] {
        let mut w = World::new(true);
        let mut pm = manager(9, amount);
        let made = make(&mut pm, &mut w, 300);
        let constructed = made.iter().filter(|m| **m != Made::Gone).count();
        let kept = made.iter().filter(|m| matches!(m, Made::Kept(_))).count();
        runs.push((streams(&pm, &w), constructed, kept, pm.keep_rnd.internal_seed()));
    }
    let (full, half, none) = (&runs[0], &runs[1], &runs[2]);
    // every particle is constructed at every amount, and the streams after the same N spawns are the same
    assert_eq!(full.1, 300 * NAMES.len());
    assert_eq!((half.1, none.1), (full.1, full.1));
    assert_eq!(full.0, half.0, "the 50 % streams differ");
    assert_eq!(full.0, none.0, "the 0 % streams differ");
    // the amounts did act: all kept at 100, a share at 50, none at 0
    assert_eq!(full.2, full.1);
    assert!(half.2 > full.1 / 4 && half.2 < full.1 * 3 / 4, "kept {} of {}", half.2, full.1);
    assert_eq!(none.2, 0);
    // no keep draw at 0 or 100 per cent: their keep Random is still the seed's
    let seed = JavaRandom::new(9i64 ^ 0x6B65_6570).internal_seed();
    assert_eq!((full.3, none.3), (seed, seed));
    assert_ne!(half.3, seed);
}

#[test]
fn the_drop_rate_follows_the_amount_with_a_fixed_seed() {
    for amount in [25u8, 80, 99] {
        let mut w = World::new(true);
        let mut pm = manager(31, 100);
        pm.opts.amounts[2] = amount; // smoke
        let (mut kept, mut dropped) = (0i32, 0i32);
        for i in 0..10_000 {
            let (x, y, z) = at(i);
            match pm.try_make(&mut w, "smoke", x, y, z, 0.0, 0.0, 0.0) {
                Made::Kept(_) => kept += 1,
                Made::Dropped => dropped += 1,
                Made::Gone => panic!("smoke is not culled here"),
            }
        }
        let want = 10_000 * amount as i32 / 100;
        // (99 per cent: the tolerance is five standard deviations; 99 of 101 draws would miss it)
        let tol = if amount == 99 { 50 } else { 200 };
        assert!((kept - want).abs() < tol, "{amount} %: kept {kept}, want about {want}");
        assert_eq!(kept + dropped, 10_000);
    }
}

#[test]
fn a_group_at_0_or_100_per_cent_takes_no_keep_draw() {
    let mut w = World::new(true);
    let mut pm = manager(44, 100);
    pm.opts.amounts[2] = 0;
    pm.opts.amounts[5] = 100;
    let seed = pm.keep_rnd.internal_seed();
    let (x, y, z) = at(1);
    for _ in 0..50 {
        assert_eq!(pm.try_make(&mut w, "smoke", x, y, z, 0.0, 0.0, 0.0), Made::Dropped);
        assert!(matches!(pm.try_make(&mut w, "crit", x, y, z, 0.0, 0.0, 0.0), Made::Kept(_)));
    }
    assert_eq!(pm.keep_rnd.internal_seed(), seed);
    assert_eq!(pm.counts().iter().sum::<usize>(), 50);
}

#[test]
fn the_dropped_particles_are_not_in_the_layers_and_the_kept_ones_keep_their_order() {
    let mut w = World::new(true);
    let mut pm = manager(12, 100);
    pm.opts.amounts[2] = 50;
    let made = make(&mut pm, &mut w, 40);
    let kept_names = made.iter().filter(|m| matches!(m, Made::Kept(_))).count();
    assert_eq!(pm.counts().iter().sum::<usize>(), kept_names, "dropped ones are not added");
    assert!(made.contains(&Made::Dropped));
    // the place a kept particle returns holds that particle
    for m in &made {
        if let Made::Kept(place) = m {
            assert!(pm.at_mut(*place).is_some());
        }
    }
}

#[test]
fn potion_particles_off_drops_the_mob_and_witch_swirls_and_nothing_else() {
    let names = ["mobSpell", "spell", "witchMagic", "mobSpellAmbient", "instantSpell"];
    let mut results = Vec::new();
    for on in [true, false] {
        let mut w = World::new(true);
        let mut pm = manager(5, 100);
        pm.opts.potion_particles = on;
        let mut outcomes = Vec::new();
        for i in 0..50 {
            let (x, y, z) = at(i);
            for name in names {
                outcomes.push((name, pm.try_make(&mut w, name, x, y, z, 0.0, 0.0, 0.0)));
            }
        }
        results.push((streams(&pm, &w), outcomes));
    }
    // the same draws either way: the swirls are made and dropped
    assert_eq!(results[0].0, results[1].0);
    for ((name, made), (_, on_made)) in results[1].1.iter().zip(results[0].1.iter()) {
        assert_ne!(*made, Made::Gone, "{name}");
        assert!(on_made != &Made::Dropped, "{name} is dropped with the switch on");
        let swirl = matches!(*name, "mobSpell" | "mobSpellAmbient" | "witchMagic");
        assert_eq!(*made == Made::Dropped, swirl, "{name} with the switch off: {made:?}");
    }
}

#[test]
fn the_potion_splash_draws_the_same_with_its_cloud_dropped() {
    let colors = colors();
    let mut results = Vec::new();
    for amount in [100u8, 0] {
        let mut w = World::new(true);
        let mut pm = manager(17, 100);
        pm.opts.amounts[4] = amount;
        for i in 0..3 {
            pm.world_event(&mut w, &colors, 2002, 3 + i, 2, -2, 5);
        }
        results.push((streams(&pm, &w), pm.counts().iter().sum::<usize>()));
    }
    assert_eq!(results[0].0, results[1].0, "the splash's colour draws changed");
    // 100 spell clouds per event at 100 per cent, none at 0: the rest (the shards) is the same
    assert_eq!(results[0].1 - results[1].1, 3 * 100, "the spell clouds dropped at 0 per cent");
}

#[test]
fn far_block_chips_are_dropped_beyond_eight_blocks_when_the_switch_is_off() {
    let colors = colors();
    let mut results = Vec::new();
    for far in [true, false] {
        let mut w = World::new(true);
        let mut pm = manager(7, 100);
        pm.settings.camera = (50.0, 0.0, 0.0);
        pm.opts.far_block_particles = far;
        pm.handle_block_breaking(&mut w, &colors, 48, 0, 0, 1, 0);
        let near = pm.counts().iter().sum::<usize>();
        pm.handle_block_breaking(&mut w, &colors, 10, 0, 0, 1, 0);
        let total = pm.counts().iter().sum::<usize>();
        results.push((streams(&pm, &w), near, total - near));
    }
    let (on, off) = (&results[0], &results[1]);
    assert_eq!(on.0, off.0, "the far chips are made either way");
    assert_eq!(on.1, 64, "the near block breaks into 64 chips");
    assert_eq!(off.1, 64);
    assert_eq!(on.2, 64, "the far block with the switch on");
    assert_eq!(off.2, 0, "the far block with the switch off");
}

#[test]
fn block_mining_chips_follow_the_far_switch_too() {
    let colors = colors();
    let mut w = plateau();
    let mut pm = manager(3, 100);
    pm.opts.far_block_particles = false;
    // a stone block far away, hit from the top: its chip is beyond 8 blocks
    pm.handle_block_mining(&mut w, &colors, 30, 0, 0, 1, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(pm.counts().iter().sum::<usize>(), 0);
    pm.handle_block_mining(&mut w, &colors, 2, 0, 0, 1, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(pm.counts().iter().sum::<usize>(), 1);
}

#[test]
fn the_names_map_to_the_groups_the_options_name() {
    assert_eq!(group_of("tilecrack_1_0"), Group::BlockBreak);
    assert_eq!(group_of("explode"), Group::Explosion);
    assert_eq!(group_of("largesmoke"), Group::Smoke);
    assert_eq!(group_of("splash"), Group::Water);
    assert_eq!(group_of("mobSpellAmbient"), Group::Potion);
    assert_eq!(group_of("magicCrit"), Group::Crit);
    assert_eq!(group_of("portal"), Group::Portal);
    assert_eq!(group_of("reddust"), Group::Redstone);
    assert_eq!(group_of("lava"), Group::Flame);
    assert_eq!(group_of("heart"), Group::Other);
    assert_eq!(group_of("iconcrack_373_0"), Group::Other);
    // the index of a group is its place in the options' list
    assert_eq!(PARTICLE_GROUPS[Group::BlockBreak as usize], "block_break");
    assert_eq!(PARTICLE_GROUPS[Group::Explosion as usize], "explosion");
    assert_eq!(PARTICLE_GROUPS[Group::Smoke as usize], "smoke");
    assert_eq!(PARTICLE_GROUPS[Group::Water as usize], "water");
    assert_eq!(PARTICLE_GROUPS[Group::Potion as usize], "potion");
    assert_eq!(PARTICLE_GROUPS[Group::Crit as usize], "crit");
    assert_eq!(PARTICLE_GROUPS[Group::Portal as usize], "portal");
    assert_eq!(PARTICLE_GROUPS[Group::Redstone as usize], "redstone");
    assert_eq!(PARTICLE_GROUPS[Group::Flame as usize], "flame");
    assert_eq!(PARTICLE_GROUPS[Group::Other as usize], "other");
}
