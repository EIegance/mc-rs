//! `bp_hopper_bowl` on a server world: the drops of mobs killed in a 1x1 chamber over a hopper stay in the hopper (and go on into the chest it feeds)
//! instead of being pushed out through its sides; with the switch off 1.6.4's push-out is what happens. Nothing outside the bowl changes.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, EntityBase};
use crate::item::ItemStack;
use crate::math_helper::floor_d;
use mc_backports::{Backports, Feature};

const STONE: i32 = 1;

fn on() -> Backports {
    Backports::none().with(Feature::HopperBowl, true)
}

/// Stone up to y 63; a hopper at (8, 64, 8) pointing east into a chest at (9, 64, 8), stone west, north and south of it, and a 1x1 shaft of air
/// (8, 65..=69, 8) with stone around it.
fn chamber(b: Backports) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = b;
    w.chunks.insert((0, 0), Chunk::empty(0, 0));
    for x in 4..13 {
        for z in 4..13 {
            for y in 0..64 {
                w.set_block_with_metadata(x, y, z, STONE, 0, 0);
            }
        }
    }
    for y in 64..70 {
        for (x, z) in [(7, 8), (8, 7), (8, 9), (7, 7), (9, 9), (7, 9), (9, 7)] {
            w.set_block_with_metadata(x, y, z, STONE, 0, 0);
        }
    }
    w.set_block_with_metadata(9, 64, 8, 54, 2, 0);
    w.set_block_with_metadata(8, 64, 8, 154, 5, 0);
    w.get_block_entity(8, 64, 8);
    w.get_block_entity(9, 64, 8);
    w.hopper_update_enabled(8, 64, 8);
    for y in 65..70 {
        w.set_block_with_metadata(9, y, 8, STONE, 0, 0);
    }
    w
}

fn contents(w: &mut World, at: (i32, i32, i32)) -> i32 {
    w.simple_container_contents(at.0, at.1, at.2).map_or(0, |v| v.into_iter().flatten().map(|s| s.size).sum())
}

fn tick(w: &mut World, n: i32) {
    for _ in 0..n {
        w.time += 1;
        w.tick_entities();
    }
}

/// Drops `n` diamonds, one every 10 ticks, at the feet of a mob in the bowl (x and z in 0.3..0.7 of the cell, feet on the bowl's floor), then runs
/// on. Returns (taken by the hopper or the chest, still lying inside the shaft, lying anywhere else).
fn run(w: &mut World, n: i32, wait: i32) -> (i32, i32, i32) {
    for k in 0..n {
        let mut b = EntityBase::new();
        b.x = 8.3 + 0.4 * ((k * 7) % 10) as f64 / 10.0;
        b.z = 8.3 + 0.4 * ((k * 3) % 10) as f64 / 10.0;
        b.y = 64.625;
        w.entity_drop_stack_id(&b, ItemStack::new(264, 1, 0), 0.0).expect("dropped");
        tick(w, 10);
    }
    tick(w, wait);
    let taken = contents(w, (8, 64, 8)) + contents(w, (9, 64, 8));
    let (mut inside, mut outside) = (0, 0);
    for e in w.entity_map.values() {
        if let Entity::Item(i) = e {
            if i.base.removed {
                continue;
            }
            if (floor_d(i.base.x), floor_d(i.base.z)) == (8, 8) {
                inside += i.stack.size;
            } else {
                outside += i.stack.size;
            }
        }
    }
    (taken, inside, outside)
}

#[test]
fn drops_over_a_hopper_are_taken_with_the_switch_on() {
    let mut w = chamber(on());
    let (taken, inside, outside) = run(&mut w, 20, 400);
    assert_eq!((taken, inside, outside), (20, 0, 0), "every drop ends in the hopper or the chest");
}

#[test]
fn drops_over_a_hopper_are_pushed_out_with_the_switch_off() {
    let mut w = chamber(Backports::none());
    let (taken, inside, outside) = run(&mut w, 20, 400);
    eprintln!("off: taken {taken} inside {inside} outside {outside}");
    assert_eq!(taken + inside + outside, 20);
    assert!(taken < 20, "1.6.4's push-out keeps some from the hopper");
}

#[test]
fn a_multiplayer_world_keeps_vanilla_with_the_switch_on() {
    let mut w = chamber(on());
    w.is_multiplayer = true;
    assert!(!w.hopper_bowl_on());
}

#[test]
fn a_hopper_takes_an_item_lying_in_its_bowl() {
    let mut w = chamber(on());
    let mut it = crate::entity::ItemEntity::new(8.5, 64.75, 8.5, ItemStack::new(264, 1, 0));
    it.pickup_delay = 0;
    w.add_entity(Entity::Item(it));
    tick(&mut w, 30);
    assert_eq!(contents(&mut w, (8, 64, 8)) + contents(&mut w, (9, 64, 8)), 1);
}

#[test]
fn an_item_in_a_hopper_with_nothing_around_does_not_crash() {
    // no neighbours at all: the push-out reads air on every side
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = on();
    w.chunks.insert((0, 0), Chunk::empty(0, 0));
    w.set_block_with_metadata(0, 64, 0, 154, 0, 0);
    w.get_block_entity(0, 64, 0);
    let mut it = crate::entity::ItemEntity::new(0.5, 64.625, 0.5, ItemStack::new(264, 1, 0));
    it.pickup_delay = 0;
    w.add_entity(Entity::Item(it));
    tick(&mut w, 50);
}
