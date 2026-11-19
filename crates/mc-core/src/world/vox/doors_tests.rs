//! VOX AI-2 (night doors for errands) and AI-7 (fence gates) tests.

use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::entity::{Entity, Goal};
use crate::vox_ext::types::flag;
use crate::vox_ext::VoxVillager;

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
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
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
    w.vox.as_mut().expect("VOX").rt.gates.push(super::gates::OpenGate::new((7, 61, 0), now, 0, 0));
    w.time = 100;
    w.vox_tick();
    assert_eq!(w.get_block_metadata(7, 61, 0) & 4, 0);
    assert_eq!(w.get_block_metadata(13, 61, 0) & 4, 4, "a player's open gate stays");
}

// ---- audit 1116 P1 (gates): the opener closes, mobs in the gateway, the way out of a pen, the cost of a gate, the save

/// A ring of fence (x 18..=24, z 18..=24, y 61, in chunk (1, 1)) with a gate in the west wall (18, 61, 21) and one in the east wall (24, 61, 21).
fn two_gate_pen(w: &mut World) {
    for x in 18..=24 {
        for z in 18..=24 {
            if x == 18 || x == 24 || z == 18 || z == 24 {
                put(w, x, 61, z, 85, 0);
            }
        }
    }
    put(w, 18, 61, 21, 107, 1);
    put(w, 24, 61, 21, 107, 1);
}

fn place(w: &mut World, id: u64, x: f64, z: f64) {
    match w.entity_map.get_mut(&id) {
        Some(Entity::PathMob(m)) => World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0),
        _ => panic!("a mob"),
    }
}

fn add_sheep(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Sheep, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

fn gate_open(w: &mut World, x: i32) -> bool {
    w.get_block_metadata(x, 61, 21) & 4 != 0
}

/// A keeper visits a 2-gate pen 20 times with 4 sheep packed at the gate and a bystander next to it: the gate closes behind the keeper, the bystander does not
/// hold it, and it never shuts on the sheep standing in the gateway (it waits), so no sheep gets out.
#[test]
fn a_gate_closes_behind_its_opener_and_waits_for_the_sheep_in_the_gateway() {
    let mut w = flat(VoxConfig::default());
    two_gate_pen(&mut w);
    let keeper = spawn(&mut w, 16.5, 21.5, VoxVillager::fresh(0));
    let _bystander = spawn(&mut w, 17.5, 22.5, VoxVillager::fresh(0));
    let sheep = [add_sheep(&mut w, 18.5, 21.5), add_sheep(&mut w, 19.5, 21.5), add_sheep(&mut w, 19.5, 20.5), add_sheep(&mut w, 19.5, 22.5)];
    // (the walker: a detached villager that drives the gate walk with the keeper's id)
    let mut k = w.new_villager(0, 16.5, 61.0, 21.5);
    k.base.id = keeper;
    k.nav.can_pass_gates = true;
    let nodes = vec![(16, 61, 21), (17, 61, 21), (18, 61, 21), (19, 61, 21), (20, 61, 21)];
    let mut t = 1000;
    for visit in 0..20 {
        w.time = t;
        k.nav.path = Some(crate::world::ai::Path { nodes: nodes.clone(), current: 0, length: 5 });
        // the sheep stand where the keeper comes: one in the gateway
        for (i, &(x, z)) in [(18.5, 21.5), (19.5, 21.5), (19.5, 20.5), (19.5, 22.5)].iter().enumerate() {
            place(&mut w, sheep[i], x, z);
        }
        place(&mut w, keeper, 16.5, 21.5);
        World::set_position_and_angles(&mut k.base, &mut k.living, 16.5, 61.0, 21.5, 0.0, 0.0);
        w.vox_gate_walk(&k.base, &k.nav);
        assert!(!gate_open(&mut w, 18), "visit {visit}: too far to open");
        // the keeper walks up to the gate, through the sheep's cell, and past it
        for (step, x) in [17.5f64, 18.0, 18.5, 19.2, 19.7, 20.5].into_iter().enumerate() {
            place(&mut w, keeper, x, 21.5);
            World::set_position_and_angles(&mut k.base, &mut k.living, x, 61.0, 21.5, 0.0, 0.0);
            if let Some(p) = k.nav.path.as_mut() {
                // (the node of the cell the keeper stands in)
                p.current = (x as usize - 16).min(4);
            }
            w.vox_gate_walk(&k.base, &k.nav);
            for _ in 0..5 {
                t += 1;
                w.time = t;
                w.vox_gates_close();
            }
            if step < 3 {
                assert!(gate_open(&mut w, 18), "visit {visit} step {step}: the gate is open while the keeper is at it");
            }
        }
        // (the sheep in the gateway keeps it open even when the keeper is well past it)
        assert!(gate_open(&mut w, 18), "visit {visit}: the gate shut on a sheep in the gateway");
        // the sheep in the gateway steps back into the pen: the gate closes, the bystander next to it never held it
        place(&mut w, sheep[0], 20.5, 21.5);
        t += 5;
        w.time = t - t % 5;
        w.vox_gates_close();
        assert!(!gate_open(&mut w, 18), "visit {visit}: the gate closes behind the keeper");
        assert!(w.vox.as_ref().is_some_and(|v| v.rt.gates.is_empty()));
        for &s in &sheep {
            assert!(w.entity_map[&s].base().x >= 19.0, "visit {visit}: a sheep left the pen");
        }
    }
}

/// An open gate whose opener stands in it is not shut on it (no flapping), and one whose opener leaves is closed.
#[test]
fn a_gate_is_not_shut_on_its_opener_standing_in_it() {
    let mut w = flat(VoxConfig::default());
    two_gate_pen(&mut w);
    let keeper = spawn(&mut w, 18.5, 21.5, VoxVillager::fresh(0));
    put(&mut w, 18, 61, 21, 107, 1 | 4);
    w.time = 1000;
    w.vox.as_mut().expect("VOX").rt.gates.push(super::gates::OpenGate::new((18, 61, 21), 1000, keeper, 0));
    for t in (1000..1700).step_by(5) {
        w.time = t;
        w.vox_gates_close();
        assert!(gate_open(&mut w, 18), "tick {t}: shut on the villager in it");
    }
    place(&mut w, keeper, 21.5, 21.5);
    w.time = 1700;
    w.vox_gates_close();
    assert!(!gate_open(&mut w, 18));
}

/// A villager inside a gated pen gets the gate ability without a goal (also after a load) and plans its way out; one in the open has none.
#[test]
fn a_villager_in_a_pen_gets_the_gate_ability_and_plans_its_way_out() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    gated_pen(&mut w);
    let id = spawn(&mut w, 10.5, 1.5, VoxVillager::fresh(0));
    let free = spawn(&mut w, -20.5, 1.5, VoxVillager::fresh(0));
    let mut set = false;
    for t in 5000..5300 {
        run(&mut w, t, 1);
        set |= mob(&w, id).nav.can_pass_gates;
        assert!(!mob(&w, free).nav.can_pass_gates, "no ability in the open");
    }
    assert!(set, "the villager in the pen never got the gate ability");
    // (a walker with that ability, a wander target outside the pen: the way out leads through the gate)
    let mut m = w.new_villager(0, 10.5, 61.0, 1.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 10.5, 61.0, 1.5, 0.0, 0.0);
    m.base.on_ground = true;
    let mut nav = crate::world::ai::Navigation::new();
    nav.can_open_doors = true;
    nav.can_pass_gates = true;
    let p = w.nav_find_path_xyz(&m.base, &m.living, &nav, 3.5, 61.0, 1.5, 3).expect("a path out");
    assert!(p.nodes.last().is_some_and(|n| n.0 < 7), "{:?}", p.nodes);
    nav.can_pass_gates = false;
    let stuck = w.nav_find_path_xyz(&m.base, &m.living, &nav, 3.5, 61.0, 1.5, 3);
    assert!(stuck.is_none_or(|p| p.nodes.last().is_some_and(|n| n.0 >= 7)), "without the ability it stays in");
}

/// A walk past a pen with two gates goes round it when that is at most 8 blocks longer, and through a gate when the way round is longer.
#[test]
fn a_closed_gate_costs_a_walk_eight_blocks() {
    for (half, through) in [(2, false), (6, true)] {
        let mut w = flat(VoxConfig::default());
        for x in 7..=13 {
            for z in -half..=half {
                if x == 7 || x == 13 || z == -half || z == half {
                    put(&mut w, x, 61, z, 85, 0);
                }
            }
        }
        put(&mut w, 7, 61, 0, 107, 1);
        put(&mut w, 13, 61, 0, 107, 1);
        let mut m = w.new_villager(0, 3.5, 61.0, 0.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, 3.5, 61.0, 0.5, 0.0, 0.0);
        m.base.on_ground = true;
        let mut nav = crate::world::ai::Navigation::new();
        nav.can_open_doors = true;
        nav.can_pass_gates = true;
        let p = w.nav_find_path_xyz(&m.base, &m.living, &nav, 17.5, 61.0, 0.5, 3).expect("a path");
        assert_eq!(p.nodes.last().copied(), Some((17, 61, 0)), "half {half}");
        let via_gate = p.nodes.iter().any(|&(x, y, z)| w.get_block(x, y, z) == 107);
        assert_eq!(via_gate, through, "half {half}: {:?}", p.nodes);
    }
}

/// A save (and an unload) closes the gates villagers opened: after a load nothing would. An autosave leaves one with a mob in it on the list.
#[test]
fn a_save_closes_the_gates_a_villager_opened() {
    let mut w = flat(VoxConfig::default());
    two_gate_pen(&mut w);
    put(&mut w, 18, 61, 21, 107, 1 | 4);
    put(&mut w, 24, 61, 21, 107, 1 | 4);
    let _sheep = add_sheep(&mut w, 24.5, 21.5);
    let gates = |w: &mut World| {
        let v = &mut w.vox.as_mut().expect("VOX").rt.gates;
        v.clear();
        v.push(super::gates::OpenGate::new((18, 61, 21), 0, 0, 0));
        v.push(super::gates::OpenGate::new((24, 61, 21), 0, 0, 0));
    };
    gates(&mut w);
    w.autosave_chunks();
    assert!(!gate_open(&mut w, 18), "the free gate is closed by an autosave");
    assert!(gate_open(&mut w, 24), "the gate with a sheep in it is not");
    assert_eq!(w.vox.as_ref().map(|v| v.rt.gates.len()), Some(1));
    w.save_all_chunks().expect("save");
    assert!(!gate_open(&mut w, 24), "a save-all closes every gate");
    gates(&mut w);
    put(&mut w, 18, 61, 21, 107, 1 | 4);
    put(&mut w, 24, 61, 21, 107, 1 | 4);
    w.unload_chunk_for_tests(1, 1);
    assert!(w.vox.as_ref().is_some_and(|v| v.rt.gates.is_empty()), "the unload closed both");
}
