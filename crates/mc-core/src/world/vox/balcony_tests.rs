//! VOX balcony (user 2026-11-19): a two-storey house whose upper door opens onto a balcony closed by fences (no way down). A villager upstairs whose work is
//! 45 blocks away on the balcony's side used to walk to the balcony (the step of a long walk is the standable cell nearest the target) and stay there, six of
//! them in the user's screenshot. `detour.rs` leads a stuck walker the walkable way to the real exit.
//!
//! The `SNAP` lines (the villagers and the blocks of the house at the end of a run) are the pictures of `tools/scripts/voxbalc_shots.py`.

use super::detour::OFF;
use super::walk_tests::{at, dist, flat, put, run};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

const START: i64 = 24_000 + 3200;
/// The east wall of the house (the interior is x 0..EAST, 14 blocks long: the stair at the west end is far from the balcony at the east end).
const EAST: i32 = 14;
const UPSTAIRS: [(f64, f64); 6] = [(10.5, 1.5), (11.5, 1.5), (12.5, 1.5), (10.5, 3.5), (11.5, 3.5), (12.5, 3.5)];

fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, ..Default::default() }
}

/// The work of villager `i`: a composter 45 blocks east of the house.
fn job(i: usize) -> [i32; 3] {
    [45, 61, 2 + 2 * i as i32]
}

/// The house: interior x 0..EAST, z 0..=4, floors y 61 and 65 (a plank floor at y 64), a roof at y 68; the front door in the west wall (-1, 61, 2) or, with
/// `front_east`, in the east wall (EAST, 61, 2); when `balcony`, an upper door in the east wall (EAST, 65, 2) onto a plank balcony x EAST+1..=EAST+3 at y 64 closed by
/// fences (y 65) at x EAST+4 and at z -1 / 5. A stair of full blocks at z 0 inside (x 0..=2, standing y 62..=64, then the floor), a hole in the upper floor over it (x 0..=2). Every door is a village door.
pub(super) fn house(w: &mut World, balcony: bool, front_east: bool) {
    for x in -1..=EAST {
        for z in -1..=5 {
            for y in 61..=68 {
                let wall = x == -1 || x == EAST || z == -1 || z == 5;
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
    for x in 0..=2 {
        put(w, x, 64, 0, 0, 0);
    }
    let v = w.villages.new_village();
    let (fx, off) = if front_east { (EAST, -1) } else { (-1, 1) };
    put(w, fx, 61, 2, 64, 0);
    put(w, fx, 62, 2, 64, 8);
    let d = w.villages.new_door(crate::village::VillageDoor::new(fx, 61, 2, off, 0, 0));
    w.villages.village_add_door(v, d);
    if balcony {
        put(w, EAST, 65, 2, 64, 0);
        put(w, EAST, 66, 2, 64, 8);
        for x in EAST + 1..=EAST + 3 {
            for z in 0..=4 {
                put(w, x, 64, z, 5, 0);
            }
        }
        for z in -1..=5 {
            put(w, EAST + 4, 65, z, 85, 0);
        }
        for x in EAST + 1..=EAST + 3 {
            put(w, x, 65, -1, 85, 0);
            put(w, x, 65, 5, 85, 0);
        }
        let d = w.villages.new_door(crate::village::VillageDoor::new(EAST, 65, 2, -1, 0, 0));
        w.villages.village_add_door(v, d);
    }
    w.villages.list.push(v);
}

fn farmer(w: &mut World, x: f64, y: f64, z: f64, job: [i32; 3]) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.level = 1;
    v.locked = true;
    v.job = Some(job);
    let mut m = w.new_villager(0, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    m.vil.vox = Some(share(v));
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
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
    p.0 > f64::from(EAST) + 0.5 && p.1 > 64.5
}

struct Day {
    /// Ticks each villager spent on the balcony.
    on: Vec<i64>,
    /// The tick each reached its composter (within 4 blocks).
    arrived: Vec<Option<i64>>,
    /// Detours each walk made (0 when its walk is gone).
    detours: Vec<u8>,
    trace: String,
}

/// Runs the day from `START` with a farmer for each spawn `(x, y, z)`; prints the `SNAP <name>` line of the end.
fn day(name: &str, balcony: bool, front_east: bool, detour: bool, spawns: &[(f64, f64, f64)], ticks: i64) -> Day {
    OFF.with(|o| o.set(!detour));
    let mut w = flat(cfg0());
    house(&mut w, balcony, front_east);
    let mut ids = Vec::new();
    for (i, s) in spawns.iter().enumerate() {
        let j = job(i);
        put(&mut w, j[0], j[1], j[2], ids::COMPOSTER as i32, 0);
        ids.push(farmer(&mut w, s.0, s.1, s.2, j));
    }
    let mut d = Day { on: vec![0; ids.len()], arrived: vec![None; ids.len()], detours: vec![0; ids.len()], trace: String::new() };
    for t in 0..ticks {
        run(&mut w, START + t, 1);
        for (i, &id) in ids.iter().enumerate() {
            let p = at(&w, id);
            if on_balcony(p) {
                d.on[i] += 1;
            }
            let j = job(i);
            if d.arrived[i].is_none() && dist(p, f64::from(j[0]) + 0.5, f64::from(j[2]) + 0.5) <= 4.0 {
                d.arrived[i] = Some(t);
            }
            if let Some(wk) = w.vox.as_ref().and_then(|v| v.rt.walks.get(&id)) {
                d.detours[i] = d.detours[i].max(wk.detours);
            }
            if i == 0 && t % 60 == 0 && t < 900 || i == 0 && t % 300 == 0 {
                let wk = w.vox.as_ref().and_then(|v| v.rt.walks.get(&id)).map(|k| (k.detours, k.dead.len(), k.route.len(), k.gave_up));
                d.trace += &format!("[{t}: {:.1},{:.1},{:.1} ph{} {wk:?}] ", p.0, p.1, p.2, phase(&w, id));
            }
        }
    }
    snap(&mut w, name, &ids);
    OFF.with(|o| o.set(false));
    d
}

/// `SNAP <name> {"vill":[[x,y,z]..],"blocks":[[x,y,z,id,meta]..]}`: the house, the fence and the composters, and where the farmers stand.
fn snap(w: &mut World, name: &str, ids: &[u64]) {
    let mut cells = Vec::new();
    for x in -3..=EAST + 6 {
        for z in -3..=7 {
            for y in 61..=68 {
                let b = w.get_block(x, y, z);
                if b != 0 {
                    cells.push(format!("[{x},{y},{z},{b},{}]", w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    for i in 0..ids.len() {
        let j = job(i);
        cells.push(format!("[{},{},{},{},0]", j[0], j[1], j[2], ids::COMPOSTER));
    }
    let v: Vec<String> = ids.iter().map(|&id| at(w, id)).map(|p| format!("[{:.3},{:.3},{:.3}]", p.0, p.1, p.2)).collect();
    eprintln!("SNAP {name} {{\"vill\":[{}],\"blocks\":[{}]}}", v.join(","), cells.join(","));
}

fn upstairs(n: usize) -> Vec<(f64, f64, f64)> {
    UPSTAIRS.iter().take(n).map(|&(x, z)| (x, 65.0, z)).collect()
}

/// The bug, as it was: with the detour off six farmers upstairs walk onto the balcony (it is the cell nearest their work); the stair is behind them, out of
/// reach of the steps, and at least half never get to work.
#[test]
fn balcony_before_six_farmers_stand_on_the_balcony_and_never_get_to_work() {
    let d = day("before", true, false, false, &upstairs(6), 2400);
    let stuck = d.arrived.iter().filter(|a| a.is_none()).count();
    assert!(stuck >= 3, "{stuck} of 6 never got to work: {:?} on the balcony {:?} {}", d.arrived, d.on, d.trace);
}

/// The fix: the same six reach their work by the stair and the front door; none stays on the balcony.
#[test]
fn balcony_six_farmers_upstairs_leave_by_the_front_door_and_reach_work() {
    let d = day("after", true, false, true, &upstairs(6), 3000);
    assert!(d.arrived.iter().all(Option::is_some), "{:?} on {:?} {}", d.arrived, d.on, d.trace);
    assert!(d.on.iter().all(|&t| t <= 500), "on the balcony {:?}: {}", d.on, d.trace);
    assert!(d.detours.iter().all(|&n| n <= 3), "{:?}", d.detours);
}

/// One farmer, no crowd: the same.
#[test]
fn balcony_a_farmer_upstairs_is_led_out_and_does_not_loop_on_the_balcony() {
    let d = day("one", true, false, true, &upstairs(1), 2400);
    assert!(d.arrived[0].is_some(), "{} {}", d.on[0], d.trace);
    assert!(d.on[0] <= 500, "{} ticks on the balcony: {}", d.on[0], d.trace);
}

/// A villager put on the balcony (or one that stepped through the door) goes back in and out by the front door.
#[test]
fn balcony_a_farmer_on_the_balcony_goes_back_in_and_to_work() {
    let d = day("on", true, false, true, &[(f64::from(EAST) + 2.5, 65.0, 2.5)], 2400);
    assert!(d.arrived[0].is_some(), "{} {}", d.on[0], d.trace);
    assert!(d.on[0] <= 500, "{} ticks on the balcony: {}", d.on[0], d.trace);
}

/// A house without a balcony whose front door faces away from the work: the nearest cell to the work is the inside of the east wall, the same dead end.
#[test]
fn balcony_a_house_without_a_balcony_is_left_by_its_door_too() {
    let d = day("plain", false, false, true, &upstairs(1), 2400);
    assert!(d.arrived[0].is_some(), "{}", d.trace);
}

/// A normal house (the front door on the side of the work, the villager on the ground floor): it gets to work, never goes near the balcony, and no later than
/// with the old walk (the detour only acts on a walk that makes no progress for 100 ticks).
#[test]
fn balcony_a_normal_house_with_its_door_towards_the_work_is_no_slower_than_before() {
    let off = day("normal_off", true, true, false, &[(3.5, 61.0, 2.5)], 2400);
    let on = day("normal", true, true, true, &[(3.5, 61.0, 2.5)], 2400);
    assert!(on.arrived[0].is_some(), "{}", on.trace);
    assert_eq!(on.on[0], 0, "{}", on.trace);
    let (a, b) = (on.arrived[0].unwrap_or(i64::MAX), off.arrived[0].unwrap_or(i64::MAX));
    assert!(a <= b + 100, "with the detour {a}, without {b}: {} / {}", on.trace, off.trace);
}
