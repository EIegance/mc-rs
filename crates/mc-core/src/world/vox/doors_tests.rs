//! VOX AI-2 (night doors for errands) and AI-7 (fence gates) tests.

use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::entity::{Entity, Goal};
use crate::vox_ext::types::flag;

/// A closed hut: interior x 0..=3, z 0..=2, floor y 60, walls and roof of planks, a closed door in the west wall at (-1, 61..=62, 1).
fn house(w: &mut World) {
    for x in -1..=4 {
        for z in -1..=3 {
            for y in 61..=64 {
                if y == 64 || x == -1 || x == 4 || z == -1 || z == 3 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, -1, 61, 1, 64, 0);
    put(w, -1, 62, 1, 64, 8);
    // the village of the door: its indoors side is east (the house)
    let v = w.villages.new_village();
    let d = w.villages.new_door(crate::village::VillageDoor::new(-1, 61, 1, 1, 0, 0));
    w.villages.village_add_door(v, d);
    w.villages.list.push(v);
    w.ambient_darkness = 10;
}

fn mob(w: &World, id: u64) -> &crate::entity::PathMob {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m,
        _ => panic!("a mob"),
    }
}

fn running(m: &crate::entity::PathMob, f: impl Fn(&Goal) -> bool) -> bool {
    m.goals.active.iter().any(|&i| f(&m.goals.goals[i].1))
}

/// F5: a villager shut in house A at dusk whose bed is in the open 11 blocks away was held back by the vanilla night door rule (it cannot open the door
/// while it stands indoors). With an errand (the walk to its bed) it opens the door, walks out, and the door is shut behind it.
#[test]
fn a_villager_indoors_at_night_leaves_for_its_bed_and_the_door_closes_behind_it() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    house(&mut w);
    bed(&mut w, -10, 1);
    let id = spawn(&mut w, 1.5, 1.5, with_bed(-10, 1));
    run(&mut w, 13200, 700);
    let v = vox_of(&w, id);
    assert!(dist(at(&w, id), -9.5, 0.5) <= 2.5, "{:?} {v:?}", at(&w, id));
    assert!(v.flags & flag::UNREACH_BED == 0, "{v:?}");
    assert!(v.flags & flag::SLEPT != 0, "{v:?}");
    assert_eq!(w.door_combined_metadata(-1, 61, 1) & 4, 0, "the door is shut again");
}

/// Overhaul off: the same villager keeps the vanilla rule (the night door goal runs, the door stays shut, the villager stays in).
#[test]
fn a_vanilla_villager_indoors_at_night_stays_shut_in() {
    let mut w = flat(VoxConfig::default());
    w.vox = None;
    house(&mut w);
    let id = spawn_plain(&mut w, 1.5, 1.5);
    let mut seen = false;
    for t in 13200..13700 {
        w.time = t;
        w.day_time = t;
        w.tick_entities();
        let m = mob(&w, id);
        seen |= running(m, |g| matches!(g, Goal::RestrictOpenDoor { .. })) && !m.nav.can_open_doors;
        assert!(at(&w, id).0 > -0.5, "left the house: {:?}", at(&w, id));
    }
    assert!(seen, "the vanilla night door goal never ran");
    assert_eq!(w.door_combined_metadata(-1, 61, 1) & 4, 0);
}

fn spawn_plain(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

/// A VOX villager with no errand (a bedless one at night) keeps the vanilla rule too, and the errand flag is on only while the schedule goal runs.
#[test]
fn the_errand_flag_follows_the_schedule_goal() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    house(&mut w);
    bed(&mut w, -10, 1);
    let with = spawn(&mut w, 1.5, 1.5, with_bed(-10, 1));
    let bedless = spawn(&mut w, 2.5, 1.5, crate::vox_ext::VoxVillager::fresh(0));
    let mut errand = false;
    for t in 13200..13320 {
        w.time = t;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
        errand |= mob(&w, with).vil.vox_errand;
        assert!(!mob(&w, bedless).vil.vox_errand, "no errand for the bedless");
    }
    assert!(errand, "the walk to the bed is an errand");
}
