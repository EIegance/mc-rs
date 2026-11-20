//! Regression tests of the alpha 5 audit 2026-11-16 (the two medium findings; the butcher's is in `pens_tests.rs`).

use super::*;
use crate::chunk::{Chunk, Section};
use crate::entity::{ItemEntity, PathMob};
use crate::item::ItemStack;
use crate::vox_ext::{VoxVillage, VoxWorld};
use std::sync::Arc;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
}

fn world() -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -32..32 {
        for z in -32..32 {
            for y in 0..=60 {
                put(&mut w, x, y, z, 1);
            }
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
    w
}

fn spawn(w: &mut World, x: f64, z: f64, make: impl FnOnce(&mut PathMob)) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    make(&mut m);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn item_count(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if !i.base.removed)).count()
}

/// A5 audit 1: the thrown show item of a hand-out never merges into a player's dropped food (which would make it unpickable), and an ordinary pair still merges.
#[test]
fn a_show_item_does_not_merge_with_a_dropped_stack() {
    let run = |show: bool| {
        let mut w = world();
        for x in [5.0, 5.1] {
            let mut it = ItemEntity::new(x, 61.0, 5.0, ItemStack::new(297, 1, 0));
            it.velocity_set = true;
            it.base.velocity_x = 0.0;
            it.base.velocity_y = 0.0;
            it.base.velocity_z = 0.0;
            if show && x == 5.1 {
                it.pickup_delay = crate::entity::SHOW_PICKUP_DELAY;
                it.age = 0;
                assert!(it.is_show());
            }
            w.add_entity(Entity::Item(it));
        }
        for t in 1..=60 {
            w.time = t;
            w.day_time = t;
            w.tick_entities();
        }
        item_count(&w)
    };
    assert_eq!(run(false), 1, "two ordinary stacks merge");
    assert_eq!(run(true), 2, "the show item stays apart");
}

/// A5 audit 2: a world loaded in the middle of a day (no dawn pass to come) rebuilds the guard watch list and the other runtime fields at its first village pass.
#[test]
fn a_mid_day_load_rebuilds_the_guard_watch_list() {
    let mut w = world();
    let v = w.villages.new_village();
    w.villages.arena[v].center = (5, 61, 5);
    w.villages.arena[v].radius = 20;
    w.villages.list.push(v);
    // (the day's pass already ran before the save: `last_day` is the day)
    w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, happiness: 3, last_day: 1, last_cycle: -1, center: (5, 61, 5), radius: 20, ..Default::default() });
    for x in [5.5, 6.5] {
        spawn(&mut w, x, 5.5, |m| {
            let mut g = VoxVillager::fresh(-1);
            g.prof = Prof::Guard;
            m.vil.vox = Some(Arc::new(g));
        });
    }
    w.time = 24000 + 8000;
    w.day_time = 24000 + 8000;
    assert!(w.vox.as_ref().unwrap().villages[0].guard_watch.is_empty());
    w.vox_tick();
    let vox = w.vox.as_ref().unwrap();
    assert_eq!(vox.villages[0].guard_watch.len(), 2, "both guards are on the rota");
    assert_eq!((vox.villages[0].happiness, vox.villages[0].last_day), (3, 1), "no history changed");
    assert!(vox.rt_synced);
}
