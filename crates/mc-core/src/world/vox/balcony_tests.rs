//! VOX balcony (user 2026-11-19): a two-storey house whose upper door opens onto a balcony closed by fences (no way down). A villager upstairs whose work is
//! 45 blocks away on the balcony's side used to walk to the balcony (the step of a long walk is the standable cell nearest the target) and stay there.

use super::walk_tests::{at, dist, flat, put, run, vox_of};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

const JOB: [i32; 3] = [45, 61, 2];
const START: i64 = 24_000 + 3200;

fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, ..Default::default() }
}

/// The house: interior x 0..=6, z 0..=4, floors y 61 and 65 (a plank floor at y 64), a roof at y 68; the front door at the west wall (-1, 61, 2) and, when `balcony`,
/// an upper door at the east wall (7, 65, 2) onto a plank balcony x 8..=10 at y 64 closed by fences (y 65) at x 11 and at z -1 / 5. A stair of full blocks at z 0 inside
/// (x 0..=3, standing y 62..=65). Both doors are village doors.
pub(super) fn house(w: &mut World, balcony: bool) {
    for x in -1..=7 {
        for z in -1..=5 {
            for y in 61..=68 {
                let wall = x == -1 || x == 7 || z == -1 || z == 5;
                if y == 64 || y == 68 || wall {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    // the stair, the holes in the upper floor over it
    for (x, top) in [(0, 61), (1, 62), (2, 63)] {
        for y in 61..=top {
            put(w, x, y, 0, 5, 0);
        }
    }
    put(w, 1, 64, 0, 0, 0);
    put(w, 2, 64, 0, 0, 0);
    // front door
    put(w, -1, 61, 2, 64, 0);
    put(w, -1, 62, 2, 64, 8);
    let v = w.villages.new_village();
    let d = w.villages.new_door(crate::village::VillageDoor::new(-1, 61, 2, 1, 0, 0));
    w.villages.village_add_door(v, d);
    if balcony {
        put(w, 7, 65, 2, 64, 0);
        put(w, 7, 66, 2, 64, 8);
        for x in 8..=10 {
            for z in 0..=4 {
                put(w, x, 64, z, 5, 0);
            }
        }
        for z in -1..=5 {
            put(w, 11, 65, z, 85, 0);
        }
        for x in 8..=10 {
            put(w, x, 65, -1, 85, 0);
            put(w, x, 65, 5, 85, 0);
        }
        let d = w.villages.new_door(crate::village::VillageDoor::new(7, 65, 2, -1, 0, 0));
        w.villages.village_add_door(v, d);
    }
    w.villages.list.push(v);
}

fn farmer(w: &mut World, x: f64, y: f64, z: f64) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.level = 1;
    v.locked = true;
    v.job = Some(JOB);
    let mut m = w.new_villager(0, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    m.vil.vox = Some(share(v));
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

/// On the balcony: east of the east wall, on the upper level.
fn on_balcony(p: (f64, f64, f64)) -> bool {
    p.0 > 7.5 && p.1 > 64.5
}

/// Runs the day from `START`; returns (ticks on the balcony, the tick of arrival within 3 blocks of the job or None, a trace).
fn day(balcony: bool, from: (f64, f64, f64), ticks: i64) -> (i64, Option<i64>, String) {
    let mut w = flat(cfg0());
    house(&mut w, balcony);
    put(&mut w, JOB[0], JOB[1], JOB[2], ids::COMPOSTER as i32, 0);
    let id = farmer(&mut w, from.0, from.1, from.2);
    let (mut on, mut arrived, mut trace) = (0, None, String::new());
    for t in 0..ticks {
        run(&mut w, START + t, 1);
        let p = at(&w, id);
        if on_balcony(p) {
            on += 1;
        }
        if arrived.is_none() && dist(p, f64::from(JOB[0]) + 0.5, f64::from(JOB[2]) + 0.5) <= 3.0 {
            arrived = Some(t);
        }
        if t % 150 == 0 {
            trace += &format!("[{t}: {:.1},{:.1},{:.1} ph{}] ", p.0, p.1, p.2, phase(&w, id));
        }
    }
    let v = vox_of(&w, id);
    trace += &format!("{v:?}");
    (on, arrived, trace)
}

/// The control: a house without the balcony; a farmer upstairs walks down the stair, out of the front door and round the house to its work.
#[test]
fn balcony_a_normal_house_sends_the_farmer_upstairs_to_work() {
    let (on, arrived, trace) = day(false, (3.5, 65.0, 2.5), 2400);
    assert_eq!(on, 0);
    assert!(arrived.is_some(), "{trace}");
}

/// The bug: the upper door opens onto a fenced balcony on the side of the work; the farmer upstairs reaches work by the front door and does not park on the balcony.
#[test]
fn balcony_a_farmer_upstairs_leaves_by_the_front_door_not_onto_the_balcony() {
    let (on, arrived, trace) = day(true, (3.5, 65.0, 2.5), 2400);
    assert!(on <= 60, "{on} ticks on the balcony: {trace}");
    assert!(arrived.is_some(), "{trace}");
}

/// A villager already on the balcony (it was put there, or it stepped through the door) goes back in and out by the front door.
#[test]
fn balcony_a_farmer_on_the_balcony_goes_back_in_and_to_work() {
    let (on, arrived, trace) = day(true, (9.5, 65.0, 2.5), 2400);
    assert!(on < 1500, "{on} ticks on the balcony: {trace}");
    assert!(arrived.is_some(), "{trace}");
}
