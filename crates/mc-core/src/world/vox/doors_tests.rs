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

/// A fence ring (x 7..=13, z -3..=3, y 61) round a pen with the only way in a closed fence gate at (7, 61, 0), a bed inside at (10, 61, 1).
fn gated_pen(w: &mut World) {
    for x in 7..=13 {
        for z in -3..=3 {
            if x == 7 || x == 13 || z == -3 || z == 3 {
                put(w, x, 61, z, 85, 0);
            }
        }
    }
    put(w, 7, 61, 0, 107, 1);
    bed(w, 10, 1);
}

fn last_node(w: &mut World, m: &crate::entity::PathMob, nav: &crate::world::ai::Navigation) -> Option<(i32, i32, i32)> {
    let p = w.nav_find_path_xyz(&m.base, &m.living, nav, 10.5, 61.0, 1.5, 3)?;
    p.nodes.last().copied()
}

/// The search: a vanilla mob stops at the fence; a VOX walker (the flag) goes through the closed gate.
#[test]
fn only_a_walker_with_the_gate_flag_plans_through_a_closed_fence_gate() {
    let mut w = flat(VoxConfig::default());
    gated_pen(&mut w);
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 61.0, 0.5, 0.0, 0.0);
    m.base.on_ground = true;
    let mut nav = crate::world::ai::Navigation::new();
    nav.can_open_doors = true;
    let outside = last_node(&mut w, &m, &nav);
    let in_pen = |n: (i32, i32, i32)| (8..=12).contains(&n.0) && (-2..=2).contains(&n.2);
    assert!(outside.is_some_and(|n| !in_pen(n)), "{outside:?}");
    nav.can_pass_gates = true;
    let inside = last_node(&mut w, &m, &nav);
    assert!(inside.is_some_and(in_pen), "{inside:?}");
}

/// A VOX villager walks to its bed in a pen whose only entrance is a gate: the gate opens for it and is shut again behind it (no animal gets out).
#[test]
fn a_vox_villager_opens_a_fence_gate_and_closes_it_behind_itself() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    gated_pen(&mut w);
    let id = spawn(&mut w, 0.5, 0.5, with_bed(10, 1));
    let mut opened = false;
    for t in 13000..13700 {
        run(&mut w, t, 1);
        opened |= w.get_block_metadata(7, 61, 0) & 4 != 0;
    }
    let v = vox_of(&w, id);
    assert!(dist(at(&w, id), 10.5, 0.5) <= 2.5, "{:?} {v:?}", at(&w, id));
    assert!(opened, "the gate never opened");
    assert_eq!(w.get_block_metadata(7, 61, 0) & 4, 0, "the gate is shut again");
    assert_eq!(w.get_block(7, 61, 0), 107);
    assert!(w.vox.as_ref().is_some_and(|v| v.rt.gates.is_empty()), "no gate is left on the list");
}

/// A gate with no villager near it is closed within a few ticks (also one a villager abandoned), and a vanilla-world gate someone else opened is left alone.
#[test]
fn an_abandoned_open_gate_is_closed_and_a_foreign_gate_is_not_touched() {
    let mut w = flat(VoxConfig::default());
    gated_pen(&mut w);
    put(&mut w, 7, 61, 0, 107, 1 | 4);
    put(&mut w, 13, 61, 0, 107, 1 | 4);
    let now = 100;
    w.vox.as_mut().expect("VOX").rt.gates.push((7, 61, 0, now));
    w.time = 100;
    w.vox_tick();
    assert_eq!(w.get_block_metadata(7, 61, 0) & 4, 0);
    assert_eq!(w.get_block_metadata(13, 61, 0) & 4, 4, "a player's open gate stays");
}
