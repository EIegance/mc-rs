//! The extension `enderman-griefing` (ENDER-GRIEF): with it off an enderman neither takes a block nor puts one down, and the
//! `mobGriefing` rule still stops it too; on, it takes grass from its reach as vanilla does (the draws are the vanilla ones).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_core::server;

/// The grass (block 2) left in a 13 x 4 x 13 block around an enderman that ticks 400 times on a stone floor.
fn grass_left(enderman_griefing: bool, mob_griefing: bool) -> usize {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.enderman_griefing = enderman_griefing;
    world.mob_griefing = mob_griefing;
    for x in -6..=6 {
        for z in -6..=6 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
            for y in 200..=203 {
                world.set_block_with_metadata(x, y, z, 2, 0, 3);
            }
        }
    }
    let m = world.new_animal(MobKind::Enderman, 0.5, 200.0, 0.5);
    world.add_entity_id(Entity::PathMob(Box::new(m))).expect("the enderman is added");
    for _ in 0..400 {
        world.tick_entities();
    }
    let mut grass = 0;
    for x in -6..=6 {
        for z in -6..=6 {
            for y in 200..=203 {
                grass += usize::from(world.get_block(x, y, z) == 2);
            }
        }
    }
    grass
}

#[test]
fn an_enderman_takes_grass_with_the_switch_on() {
    let before = 13 * 13 * 4;
    assert!(grass_left(true, true) < before, "the enderman takes blocks as vanilla does");
}

#[test]
fn an_enderman_takes_nothing_with_the_switch_off() {
    let before = 13 * 13 * 4;
    assert_eq!(grass_left(false, true), before, "the switch off: no block is taken");
    assert_eq!(grass_left(false, false), before, "the switch off with mobGriefing off: no block is taken");
    assert_eq!(grass_left(true, false), before, "mobGriefing off still stops it");
}
