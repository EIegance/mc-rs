//! DISPENSER-BONEMEAL: 1.6.4's dispenser already uses bone meal like a modern one (`BehaviorDispenseDye`: the same `fertilize` as the player's
//! right-click; crops, stems, cocoa, saplings, mushrooms, grass; the world event 2005; the stack shrinks by one; a target that cannot grow keeps
//! the stack and the dispenser clicks with the fail sound). No backport row: these tests pin the behaviour.

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::Entity;
use crate::item::ItemStack;

/// A dispenser at (2, 64, 1) facing west holding `n` bone meal; (1, 63, 1) is farmland, (1, 64, 1) is `target` with `meta`.
fn rig(target: i32, meta: i32, n: i32) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.log_sounds = true;
    w.seed_unpinned(7);
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w.set_block_with_metadata(1, 63, 1, 60, 7, 0);
    w.set_block_with_metadata(1, 64, 1, target, meta, 0);
    w.set_block_with_metadata(2, 64, 1, 23, 4, 0);
    w.set_block_metadata(2, 64, 1, 4, 0);
    w.dispenser_set_item(2, 64, 1, 0, ItemStack::new(351, n, 15));
    w.pin_dispenser_random(2, 64, 1, 42);
    w.heard.clear();
    w
}

fn left(w: &mut World) -> i32 {
    match w.get_block_entity(2, 64, 1) {
        Some(BlockEntity::Dispenser(d)) => d.inventory[0].as_ref().map_or(0, |s| s.size),
        other => panic!("no dispenser ({other:?})"),
    }
}

fn event_ids(w: &World) -> Vec<i32> {
    w.heard.iter().filter_map(|e| if let EntityEvent::WorldEvent { event, .. } = e { Some(*event) } else { None }).collect()
}

#[test]
fn a_dispenser_grows_wheat_with_bone_meal_and_shows_the_particles() {
    let mut w = rig(59, 0, 3);
    w.dispenser_tick(23, 2, 64, 1);
    assert!(w.get_block_metadata(1, 64, 1) >= 2, "wheat grew by 2..5 stages");
    assert_eq!(left(&mut w), 2);
    let ev = event_ids(&w);
    assert!(ev.contains(&2005) && ev.contains(&1000), "the growth particles and the dispenser click: {ev:?}");
    assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Item(_))), "nothing was shot out");
}

#[test]
fn a_full_grown_crop_keeps_the_bone_meal_and_clicks_with_the_fail_sound() {
    let mut w = rig(59, 7, 3);
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(w.get_block_metadata(1, 64, 1), 7);
    assert_eq!(left(&mut w), 3);
    let ev = event_ids(&w);
    assert!(ev.contains(&1001) && !ev.contains(&2005), "{ev:?}");
}

#[test]
fn a_dispenser_treats_a_sapling_and_grass_like_the_player_does() {
    // grass block target: bone meal spreads grass / flowers on top (consumes one)
    let mut w = rig(2, 0, 2);
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(left(&mut w), 1);
    assert!(event_ids(&w).contains(&2005));
    // a sapling: one bone meal used, whether or not it grew this time
    let mut w = rig(6, 0, 2);
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(left(&mut w), 1);
}
