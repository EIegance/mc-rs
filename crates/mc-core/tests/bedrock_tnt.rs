//! The extension `breakable-bedrock` (BEDROCK-TNT): a lot of TNT breaks bedrock. One TNT next to a block does 0.10 damage, ten blasts in a row
//! break it, blasts that go off together add their power (5 at once break it), the cracks heal after 5 minutes, the damage is saved, and with
//! the extension off bedrock is immune (as in 1.6.4).
#![allow(clippy::disallowed_methods)] // a test checking against the platform's math; worldgen itself uses mc_jvm::det_math

use mc_core::bedrock_ext::{BedrockConfig, BedrockTnt};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use std::sync::Arc;

const BEDROCK: i32 = 7;

/// A flat world: stone up to y 59, a bedrock floor at y 60 (x, z in -12..=12), air above; the extension on or off.
fn world(on: bool) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, false)));
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    for x in -12..=12 {
        for z in -12..=12 {
            for y in 0..=59 {
                w.set_block_with_metadata(x, y, z, 1, 0, 2);
            }
            w.set_block_with_metadata(x, 60, z, BEDROCK, 0, 2);
            for y in 61..=75 {
                w.set_block_with_metadata(x, y, z, 0, 0, 2);
            }
        }
    }
    if on {
        w.bedrock_tnt = Some(Box::new(BedrockTnt::new(Arc::new(BedrockConfig::default()))));
    }
    w
}

/// A TNT blast (what a primed TNT does when its fuse runs out) with its centre in the cell above (x, 60, z).
fn tnt(w: &mut World, x: i32, z: i32) {
    w.bedrock_blast_next = w.bedrock_tnt.is_some();
    w.explode(None, x as f64 + 0.5, 61.5, z as f64 + 0.5, 4.0);
}

/// Ticks the world (the groups of blasts resolve once their window has passed).
fn pump(w: &mut World, n: usize) {
    for _ in 0..n {
        w.tick_server();
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn one_tnt_next_to_a_block_does_a_tenth_and_the_blocks_around_it_less() {
    let mut w = world(true);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.10), "{}", w.bedrock_damage_at(0, 60, 0));
    let edge = w.bedrock_damage_at(1, 60, 0);
    let corner = w.bedrock_damage_at(1, 60, 1);
    let two = w.bedrock_damage_at(2, 60, 0);
    assert!(near(edge, 0.10), "within 1.5 blocks of the centre: full: {edge}");
    assert!(corner > 0.0 && corner < 0.10 && two > 0.0 && two < corner, "less with the distance: {corner} {two}");
    assert_eq!(w.bedrock_damage_at(3, 60, 0), 0.0, "past the reach of a power-4 blast");
    assert_eq!(w.get_block(0, 60, 0), BEDROCK);
}

#[test]
fn ten_blasts_one_after_another_break_the_block() {
    let mut w = world(true);
    for i in 1..=10 {
        tnt(&mut w, 0, 0);
        pump(&mut w, 4);
        if i < 10 {
            assert!(near(w.bedrock_damage_at(0, 60, 0), 0.1 * i as f32), "{i} blasts");
            assert_eq!(w.get_block(0, 60, 0), BEDROCK);
        }
    }
    assert_eq!(w.get_block(0, 60, 0), 0, "the tenth blast breaks it (to air, nothing dropped)");
    assert_eq!(w.bedrock_damage_at(0, 60, 0), 0.0);
    assert_eq!(w.get_block(5, 60, 5), BEDROCK, "the rest of the floor stays");
}

#[test]
fn five_blasts_at_once_break_it_and_four_do_not() {
    let mut four = world(true);
    for _ in 0..4 {
        tnt(&mut four, 0, 0);
    }
    pump(&mut four, 4);
    let d = four.bedrock_damage_at(0, 60, 0);
    assert!(near(d, 0.1 * 4f32.powf(1.48)) && d < 1.0, "4 at once: {d}");
    assert_eq!(four.get_block(0, 60, 0), BEDROCK);
    let mut five = world(true);
    for _ in 0..5 {
        tnt(&mut five, 0, 0);
    }
    pump(&mut five, 4);
    assert_eq!(five.get_block(0, 60, 0), 0, "5 at once (more than the 3x rule needs)");
}

#[test]
fn blasts_within_two_ticks_and_four_blocks_count_as_one_and_others_do_not() {
    // 3 ticks apart: two separate events of 0.1
    let mut w = world(true);
    tnt(&mut w, 0, 0);
    pump(&mut w, 3);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.2), "{}", w.bedrock_damage_at(0, 60, 0));
    // 1 tick apart: one event of power 8
    let mut w = world(true);
    tnt(&mut w, 0, 0);
    pump(&mut w, 1);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.1 * 2f32.powf(1.48)), "{}", w.bedrock_damage_at(0, 60, 0));
    // far apart at the same time: two events of power 4
    let mut w = world(true);
    tnt(&mut w, -10, 0);
    tnt(&mut w, 10, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(-10, 60, 0), 0.10) && near(w.bedrock_damage_at(10, 60, 0), 0.10));
}

#[test]
fn every_dimension_breaks_alike_the_end_too() {
    for dim in [-1, 0, 1] {
        let mut w = world(true);
        w.dimension = dim;
        for _ in 0..10 {
            tnt(&mut w, 0, 0);
            pump(&mut w, 4);
        }
        assert_eq!(w.get_block(0, 60, 0), 0, "dimension {dim}");
    }
}

#[test]
fn the_bottom_layer_breaks_too() {
    let mut w = world(true);
    w.set_block_with_metadata(0, 0, 0, BEDROCK, 0, 2);
    for _ in 0..10 {
        w.bedrock_blast_next = true;
        w.explode(None, 0.5, 1.5, 0.5, 4.0);
        pump(&mut w, 4);
    }
    assert_eq!(w.get_block(0, 0, 0), 0);
}

#[test]
fn with_the_extension_off_bedrock_is_immune_and_nothing_is_kept() {
    let mut w = world(false);
    for _ in 0..12 {
        tnt(&mut w, 0, 0);
        pump(&mut w, 4);
    }
    assert_eq!(w.get_block(0, 60, 0), BEDROCK);
    assert!(w.bedrock_tnt.is_none() && !w.bedrock_blast_next);
}

#[test]
fn a_blast_that_is_not_tnt_does_nothing_to_bedrock() {
    let mut w = world(true);
    for _ in 0..12 {
        // (a creeper, a fireball, a bed: they never set the flag)
        w.explode(None, 0.5, 61.5, 0.5, 4.0);
        pump(&mut w, 4);
    }
    assert_eq!(w.get_block(0, 60, 0), BEDROCK);
    assert_eq!(w.bedrock_damage_at(0, 60, 0), 0.0);
}

#[test]
fn damage_heals_after_five_minutes_and_not_before() {
    let mut w = world(true);
    for _ in 0..5 {
        tnt(&mut w, 0, 0);
        pump(&mut w, 4);
    }
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.5));
    pump(&mut w, 200);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.5), "no healing within the window");
    // five minutes without damage (the clock moved forward instead of ticking 6000 times)
    for e in w.bedrock_tnt.as_mut().unwrap().damage.values_mut() {
        e.last_tick -= 6000;
    }
    pump(&mut w, 100);
    let d = w.bedrock_damage_at(0, 60, 0);
    assert!(d < 0.5 && d > 0.0, "healing: {d}");
    pump(&mut w, 700);
    assert_eq!(w.bedrock_damage_at(0, 60, 0), 0.0);
    assert!(w.bedrock_tnt.as_ref().unwrap().damage.is_empty());
    assert_eq!(w.get_block(0, 60, 0), BEDROCK);
}

#[test]
fn new_damage_restarts_the_clock() {
    let mut w = world(true);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    for e in w.bedrock_tnt.as_mut().unwrap().damage.values_mut() {
        e.last_tick -= 5990;
    }
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    pump(&mut w, 100);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.2), "{}", w.bedrock_damage_at(0, 60, 0));
}

#[test]
fn the_damage_is_saved_and_read_back() {
    let dir = std::env::temp_dir().join(format!("bedrock_tnt_test_{}", std::process::id()));
    let file = dir.join("data").join("bedrock-tnt.dat");
    let mut w = world(true);
    w.bedrock_tnt.as_mut().unwrap().file = Some(file.clone());
    for _ in 0..3 {
        tnt(&mut w, 0, 0);
        pump(&mut w, 4);
    }
    pump(&mut w, 40);
    assert!(file.exists(), "written within a second of the change");
    let mut again = BedrockTnt::new(Arc::new(BedrockConfig::default()));
    again.file = Some(file);
    again.load();
    let e = again.damage.get(&(0, 60, 0)).expect("the block's damage is back");
    assert!(near(e.damage, 0.3), "{}", e.damage);
    assert!(again.tick - e.last_tick < 100, "its age is kept: {}", again.tick - e.last_tick);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_block_that_is_gone_is_forgotten_and_unloaded_chunks_are_left_alone() {
    let mut w = world(true);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    // a creative player (or anything else) took the block away
    w.set_block_with_metadata(0, 60, 0, 0, 0, 3);
    pump(&mut w, 40);
    assert!(!w.bedrock_tnt.as_ref().unwrap().damage.contains_key(&(0, 60, 0)));
    // a blast at the edge of the loaded chunks reaches cells in a chunk that is not loaded: no panic, nothing loaded
    assert!(!w.is_chunk_loaded_at(3, 0));
    // (counted directly: the explosion's own rays would load the chunk, as in vanilla)
    w.bedrock_tnt.as_mut().unwrap().add_blast(mc_core::bedrock_ext::Blast { x: 47.5, y: 61.5, z: 0.5, power: 4.0 });
    pump(&mut w, 4);
    assert!(!w.is_chunk_loaded_at(3, 0), "the extension never loads a chunk");
}

/// A config where distance does not matter (full damage to 4 blocks, reach 6): only the shielding changes the damage.
fn flat_world_with_wall(depth: i32) -> World {
    let mut w = world(true);
    let cfg = BedrockConfig { full_distance: 4.0, reach_factor: 3.0, ..BedrockConfig::default() };
    w.bedrock_tnt = Some(Box::new(BedrockTnt::new(Arc::new(cfg))));
    for d in 1..depth {
        w.set_block_with_metadata(0, 60 - d, 0, BEDROCK, 0, 2);
    }
    w
}

#[test]
fn bedrock_behind_bedrock_takes_a_third_then_a_tenth_then_nothing() {
    let mut w = flat_world_with_wall(4);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 60, 0), 0.10), "exposed: {}", w.bedrock_damage_at(0, 60, 0));
    assert!(near(w.bedrock_damage_at(0, 59, 0), 0.03), "behind one: {}", w.bedrock_damage_at(0, 59, 0));
    assert!(near(w.bedrock_damage_at(0, 58, 0), 0.01), "behind two: {}", w.bedrock_damage_at(0, 58, 0));
    assert_eq!(w.bedrock_damage_at(0, 57, 0), 0.0, "behind three: nothing");
}

#[test]
fn only_bedrock_shields_and_the_falloff_factors_are_configurable() {
    // an obsidian block (it survives the blast) in place of the top bedrock does not shield
    let mut w = flat_world_with_wall(3);
    w.set_block_with_metadata(0, 60, 0, 49, 0, 2);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 59, 0), 0.10), "stone does not shield: {}", w.bedrock_damage_at(0, 59, 0));
    assert!(near(w.bedrock_damage_at(0, 58, 0), 0.03), "one bedrock between: {}", w.bedrock_damage_at(0, 58, 0));
    // the factors from the config
    let mut w = flat_world_with_wall(2);
    let cfg = BedrockConfig { full_distance: 4.0, reach_factor: 3.0, shield_one: 0.5, ..BedrockConfig::default() };
    w.bedrock_tnt = Some(Box::new(BedrockTnt::new(Arc::new(cfg))));
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    assert!(near(w.bedrock_damage_at(0, 59, 0), 0.05), "{}", w.bedrock_damage_at(0, 59, 0));
}

#[test]
fn bedrock_beside_the_first_ray_is_damaged_by_its_own_exposure() {
    let mut w = flat_world_with_wall(3);
    tnt(&mut w, 0, 0);
    pump(&mut w, 4);
    // the floor cells beside the wall's column are bare from above: full damage
    for (x, z) in [(1, 0), (0, 2), (2, 1)] {
        assert!(near(w.bedrock_damage_at(x, 60, z), 0.10), "({x},{z}): {}", w.bedrock_damage_at(x, 60, z));
    }
    // a floor cell far to the side is reached, though the blast's first rays hit the cell below the centre
    assert!(w.bedrock_damage_at(4, 60, 0) > 0.0);
}

#[test]
fn a_blast_with_the_extension_on_draws_the_same_randoms_and_breaks_the_same_blocks() {
    type RandomState = (i64, f64, bool);
    fn run(on: bool) -> (RandomState, RandomState, Vec<i32>) {
        let mut w = world(on);
        // a mixed pile: dirt, sand, gravel, planks, glass, tnt, stone, wood around the blast
        for (i, id) in [3, 12, 13, 5, 20, 46, 1, 17].into_iter().enumerate() {
            let i = i as i32;
            w.set_block_with_metadata(-3 + i % 4, 61 + i / 4, -2 + i % 3, id, 0, 2);
        }
        tnt(&mut w, 0, 0);
        let after_blast = w.random.state();
        pump(&mut w, 4);
        let after_ticks = w.random.state();
        let mut blocks = Vec::new();
        for x in -6..=6 {
            for y in 56..=66 {
                for z in -6..=6 {
                    blocks.push(w.get_block(x, y, z));
                }
            }
        }
        (after_blast, after_ticks, blocks)
    }
    let (b_on, t_on, blocks_on) = run(true);
    let (b_off, t_off, blocks_off) = run(false);
    assert_eq!(b_on, b_off, "the Random after the blast");
    assert_eq!(t_on, t_off, "the Random after the bedrock pass");
    assert_eq!(blocks_on, blocks_off, "the same blocks (one blast breaks no bedrock)");
}
