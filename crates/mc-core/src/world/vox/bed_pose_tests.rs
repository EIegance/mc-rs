//! VOX, playtest 1118: a villager lies on the TOP of its bed, in the middle of the two bed blocks, in each of the four directions; and a sleeper is not pushed
//! (by an entity or by the flow of water): it stays where it lies until it wakes.

use super::sleep::BED_YAW;
use super::walk_tests::{at, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::vox_ext::types::flag;

/// The offset from the foot of a bed to its head by the bed's direction (`BedBlock.BED_OFFSETS`).
const OFFSETS: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

/// A bed of `facing` whose head block is at `(hx, 61, hz)` (the foot one block back).
fn bed_of(w: &mut World, hx: i32, hz: i32, facing: usize) {
    put(w, hx, 61, hz, 26, 8 | facing as i32);
    put(w, hx - OFFSETS[facing][0], 61, hz - OFFSETS[facing][1], 26, facing as i32);
}

fn sleeper_in(w: &mut World, hx: i32, hz: i32) -> u64 {
    // (beside the head, where a walk ends; the villager snaps onto the bed)
    spawn(w, f64::from(hx) + 0.5 - 2.0, f64::from(hz) + 0.5, with_bed(hx, hz))
}

fn mob_of(w: &World, id: u64) -> &crate::entity::PathMob {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m,
        _ => panic!("a mob"),
    }
}

#[test]
fn a_sleeper_lies_on_the_bed_top_in_the_middle_in_all_four_directions() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    let heads = [(10, 10), (22, 10), (34, 10), (46, 10)];
    let ids: Vec<u64> = heads
        .iter()
        .enumerate()
        .map(|(f, &(hx, hz))| {
            bed_of(&mut w, hx, hz, f);
            sleeper_in(&mut w, hx, hz)
        })
        .collect();
    run(&mut w, 12000, 400);
    for (f, (&id, &(hx, hz))) in ids.iter().zip(&heads).enumerate() {
        assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0, "facing {f}: asleep");
        let p = at(&w, id);
        // the middle of the two blocks: the head's centre less half the way to the foot's
        let (mx, mz) = (f64::from(hx) + 0.5 - f64::from(OFFSETS[f][0]) * 0.5, f64::from(hz) + 0.5 - f64::from(OFFSETS[f][1]) * 0.5);
        assert!((p.0 - mx).abs() < 0.01 && (p.2 - mz).abs() < 0.01, "facing {f}: at {p:?}, the middle of the bed is ({mx}, {mz})");
        // on the top of the bed (9/16 of the block), not above it
        assert!((p.1 - 61.5625).abs() < 0.001, "facing {f}: y {}", p.1);
        assert_eq!(w.entity_map[&id].base().yaw, BED_YAW[f], "facing {f}: the yaw of the bed");
        assert_eq!(mob_of(&w, id).living.head_yaw, BED_YAW[f], "facing {f}: the head yaw the client lies down by");
    }
}

/// An awake mob next to (inside the box of) a sleeper pushes it by neither push path, and the sleeper's own push does not move the other either; an awake pair pushes.
#[test]
fn a_sleeper_is_not_pushed_by_an_entity() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed_of(&mut w, 3, 3, 0);
    let sleeper = sleeper_in(&mut w, 3, 3);
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, sleeper).flags & flag::SLEEPING_NOW != 0);
    let lie = at(&w, sleeper);
    // a plain villager (no overhaul state) standing against it, and another one far away of the pair as a control
    let mk = |w: &mut World, x: f64, y: f64, z: f64| {
        let m = w.new_villager(0, x, y, z);
        w.add_loaded_entity(Entity::PathMob(m));
        w.next_entity_id
    };
    let pusher = mk(&mut w, lie.0 + 0.3, lie.1, lie.2);
    let (c1, c2) = (mk(&mut w, 30.5, 61.0, 30.5), mk(&mut w, 30.8, 61.0, 30.5));
    for fused in [true, false] {
        w.push_fused = fused;
        for id in [pusher, c1] {
            let (mut e, mut l) = match &w.entity_map[&id] {
                Entity::PathMob(m) => (m.base.clone(), m.living.clone()),
                _ => panic!("a mob"),
            };
            w.push_away_colliding(&mut e, &mut l);
            if id == pusher {
                assert_eq!((e.velocity_x, e.velocity_z), (0.0, 0.0), "fused {fused}: the sleeper pushes nobody back");
            } else {
                assert!(e.velocity_x != 0.0, "fused {fused}: an awake neighbour is pushed ({})", e.velocity_x);
            }
        }
        let s = w.entity_map[&sleeper].base();
        assert_eq!((s.velocity_x, s.velocity_y, s.velocity_z, s.velocity_dirty), (0.0, 0.0, 0.0, false), "fused {fused}: no push on the sleeper");
        let other = w.entity_map[&c2].base();
        assert!(other.velocity_x != 0.0, "fused {fused}: the control pair pushed (and the push call really ran)");
    }
    assert!(!w.entity_map[&sleeper].is_pushable());
    assert!(w.entity_map[&pusher].is_pushable());
    // and over whole ticks (the villager next to it walks about, the sleeper stays where it lies, with no velocity to tell the clients)
    for t in 12300..12400 {
        run(&mut w, t, 1);
        let b = w.entity_map[&sleeper].base();
        assert_eq!((b.x, b.y, b.z), lie, "tick {t}: pinned");
        assert_eq!((b.velocity_x, b.velocity_z, b.velocity_dirty), (0.0, 0.0, false), "tick {t}: no velocity at the end of the tick");
    }
    assert!(!mob_of(&w, sleeper).living.pushes, "a sleeper does not push others");
}

/// Flowing water over the bed does not move the sleeper; the same water moves an awake villager.
#[test]
fn a_sleeper_is_not_moved_by_flowing_water() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed_of(&mut w, 3, 3, 0);
    // water at the head and beside it, two levels (the flow's vector is not zero in the cell above the bed)
    for (x, z, meta) in [(4, 3, 0), (3, 3, 1), (4, 2, 0), (3, 2, 1)] {
        put(&mut w, x, 62, z, 9, meta);
    }
    let sleeper = sleeper_in(&mut w, 3, 3);
    // the control: an awake villager in a same pool, away from the bed
    for (x, z, meta) in [(20, 20, 0), (21, 20, 1)] {
        for y in [61, 62] {
            put(&mut w, x, y, z, 9, meta);
        }
    }
    let mut m = w.new_villager(0, 21.5, 61.0, 20.5);
    m.base.on_ground = true;
    w.add_loaded_entity(Entity::PathMob(m));
    let control = w.next_entity_id;
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, sleeper).flags & flag::SLEEPING_NOW != 0);
    let lie = at(&w, sleeper);
    let (mut wet, mut control_wet) = (false, false);
    for t in 12300..12340 {
        run(&mut w, t, 1);
        let b = w.entity_map[&sleeper].base();
        assert_eq!((b.x, b.y, b.z), lie, "tick {t}: pinned in the water");
        assert_eq!((b.velocity_x, b.velocity_z, b.velocity_dirty), (0.0, 0.0, false), "tick {t}: no flow velocity");
        wet |= mob_of(&w, sleeper).living.in_water;
        control_wet |= mob_of(&w, control).living.in_water;
    }
    // (the water really reaches both: the sleeper is held against a flow that is there)
    assert!(wet && control_wet, "the test's water touches the sleeper ({wet}) and the awake villager ({control_wet})");
}

/// A sleeper that is woken by a hit is an ordinary mob again: pushable, and it pushes.
#[test]
fn a_woken_villager_is_pushable_again() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed_of(&mut w, 3, 3, 0);
    let id = sleeper_in(&mut w, 3, 3);
    run(&mut w, 12000, 300);
    assert!(!w.entity_map[&id].is_pushable());
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.damaged_timer = 10;
    }
    run(&mut w, 12300, 3);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0);
    assert!(w.entity_map[&id].is_pushable());
    assert!(mob_of(&w, id).living.pushes);
}
