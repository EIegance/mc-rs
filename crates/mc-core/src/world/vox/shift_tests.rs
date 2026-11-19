//! VOX guard shifts (user 2026-11-19, `shifts.rs`): the night watch patrols at night and sleeps from the dawn to about midday, the day watch holds the day and sleeps at night;
//! a guard without a bed naps at its post; an alert wakes both watches. Days 2 and 3 of these worlds are ordinary days (day 0 is a full moon: no shifts).

use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::{act, duty, flag};

/// 12000 of day 2 (day 2 and 3 are ordinary days, the moon of day 0 is full, day 4 is a rest day).
const D2: i64 = 48000;

fn phase_num(w: &World, id: u64) -> Option<u8> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.active.iter().find_map(|&i| if let Goal::VoxSchedule { phase, .. } = &m.goals.goals[i].1 { Some(*phase) } else { None }),
        _ => None,
    }
}

fn village_world() -> World {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 30;
    w
}

/// A guard with a post (and a bed when `bed_at`), off duty, standing at (x, z).
fn guard(w: &mut World, post: [i32; 3], x: f64, z: f64, bed_at: Option<[i32; 3]>) -> u64 {
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    put(w, post[0], post[1], post[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(post);
    v.locked = true;
    v.bell = Some([0, 61, 0]);
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    if let Some(b) = bed_at {
        bed(w, b[0], b[2]);
        v.bed = Some(b);
    }
    let id = spawn(w, x, z, v);
    // (the test world gives every villager the same uuid: distinct ones, as the game's random ones are)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.base.uuid = (0x1234_5678 + (id as i64) * 7919, 0x9e37_79b9 ^ (id as i64) * 104_729);
    }
    id
}

/// `n` guards with posts at z -12 and beds at z 12; the village's guard list is set as the dawn pass makes it. Returns (ids, beds) in spawn order.
fn town(w: &mut World, n: i32, with_beds: bool) -> (Vec<u64>, Vec<Option<[i32; 3]>>) {
    let mut ids = Vec::new();
    let mut beds = Vec::new();
    for i in 0..n {
        let b = with_beds.then_some([-8 + 4 * i, 61, 12]);
        ids.push(guard(w, [-10 + 4 * i, 61, -12], 8.5 + f64::from(i), 8.5, b));
        beds.push(b);
    }
    let mut hashes: Vec<u64> = ids.iter().map(|&g| crate::vox_ext::beats::uuid_hash(w.entity_map[&g].base().uuid)).collect();
    hashes.sort_unstable();
    w.vox.as_mut().unwrap().villages[0].guard_watch = hashes;
    (ids, beds)
}

/// (night watch, day watch) among `ids`: the even / odd places of the sorted hashes.
fn watches(w: &World, ids: &[u64]) -> (Vec<u64>, Vec<u64>) {
    let list = w.vox.as_ref().unwrap().villages[0].guard_watch.clone();
    let place = |g: u64| list.iter().position(|h| *h == crate::vox_ext::beats::uuid_hash(w.entity_map[&g].base().uuid)).unwrap();
    (ids.iter().copied().filter(|&g| place(g) % 2 == 0).collect(), ids.iter().copied().filter(|&g| place(g) % 2 == 1).collect())
}

fn in_bed(w: &World, g: u64, b: [i32; 3]) -> bool {
    vox_of(w, g).flags & flag::SLEEPING_NOW != 0 && dist(at(w, g), f64::from(b[0]) + 0.5, f64::from(b[2]) - 0.5) < 1.6
}

fn bed_of(ids: &[u64], beds: &[Option<[i32; 3]>], g: u64) -> [i32; 3] {
    beds[ids.iter().position(|&x| x == g).unwrap()].unwrap()
}

/// 4 guards: the 2 of the night watch gear up and patrol at night while the 2 of the day watch sleep in their beds; at the dawn the night watch ungears, walks home and sleeps,
/// the day watch gets up and takes the day; about midday the night watch is up again (off duty, the plain day).
#[test]
fn voxshift_four_guards_two_patrol_the_night_two_sleep_and_the_watches_change_at_the_dawn() {
    let mut w = village_world();
    let (ids, beds) = town(&mut w, 4, true);
    let (night, day) = watches(&w, &ids);
    assert_eq!((night.len(), day.len()), (2, 2));
    // the night, 16000 of day 2: the night watch is out, the day watch in bed
    run(&mut w, D2 + 11990, 4600);
    for &g in &night {
        let v = vox_of(&w, g);
        assert_eq!(v.duty, duty::ON, "the night watch is geared");
        assert_eq!(v.flags & flag::SLEEPING_NOW, 0, "and not asleep");
        assert!(matches!(phase_num(&w, g), Some(super::schedule::PHASE_PATROL | super::schedule::PHASE_MUSTER)), "on patrol: {:?}", phase_num(&w, g));
    }
    for &g in &day {
        let v = vox_of(&w, g);
        assert_eq!(v.duty, duty::OFF, "the day watch is not geared");
        assert!(in_bed(&w, g, bed_of(&ids, &beds, g)), "the day watch sleeps in its own bed: {:?} {:?}", at(&w, g), phase_num(&w, g));
    }
    // the dawn: the patrol ends at 23000 (day 2), the watches change; 1500 ticks later the night watch is in its beds
    run(&mut w, D2 + 16590, 9610);
    for &g in &night {
        assert_eq!(vox_of(&w, g).duty, duty::OFF, "the night watch ungeared at the post");
        assert!(in_bed(&w, g, bed_of(&ids, &beds, g)), "the night watch sleeps in its own bed at dawn: {:?} {:?}", at(&w, g), phase_num(&w, g));
    }
    for &g in &day {
        assert_eq!(vox_of(&w, g).flags & flag::SLEEPING_NOW, 0, "the day watch is up");
    }
    // 6500 of day 3: the night watch has got up
    run(&mut w, D2 + 26200, 5300);
    for &g in &night {
        assert_eq!(vox_of(&w, g).flags & flag::SLEEPING_NOW, 0, "the night watch is up at midday");
        assert_ne!(vox_of(&w, g).duty, duty::ON, "and off duty");
    }
}

/// A village with one guard: it is the night watch (patrols the night) and naps in its bed by day.
#[test]
fn voxshift_a_lone_guard_keeps_the_night_and_sleeps_in_the_morning() {
    let mut w = village_world();
    let (ids, beds) = town(&mut w, 1, true);
    let g = ids[0];
    run(&mut w, D2 + 11990, 3000);
    assert_eq!(vox_of(&w, g).duty, duty::ON, "geared for the night");
    assert_eq!(vox_of(&w, g).flags & flag::SLEEPING_NOW, 0);
    let mut trace = vec![];
    for k in 0..118 {
        run(&mut w, D2 + 14990 + k * 100, 100);
        let v = vox_of(&w, g);
        let dbg = match &w.entity_map[&g] {
            Entity::PathMob(m) => format!("hp{} act{:?} task{:?} path{}", m.living.health, m.goals.active, m.goals.active.iter().find_map(|&i| if let Goal::VoxSchedule { task, target, .. } = &m.goals.goals[i].1 { Some((*task, *target)) } else { None }), m.nav.path.is_some()) + &format!(" inchunk{} ticks{} removed{} loaded{} chunk{:?}", m.base.in_chunk, m.base.ticks, m.base.removed, w.is_area_loaded_box(m.base.x as i32 - 32, 0, m.base.z as i32 - 32, m.base.x as i32 + 32, 0, m.base.z as i32 + 32), w.chunks.contains_key(&((m.base.x as i32) >> 4, (m.base.z as i32) >> 4))),
            _ => String::new(),
        };
        let line = format!("ph{:?} duty{} flags{:x} ({:.0},{:.0}) {dbg}", phase_num(&w, g), v.duty, v.flags, at(&w, g).0, at(&w, g).2);
        if k % 6 == 0 || k == 117 {
            trace.push(format!("t{}: {line}", D2 + 14990 + k * 100 + 100));
        }
    }
    assert!(in_bed(&w, g, beds[0].unwrap()), "asleep in the morning: {:?} {:?}
{}", at(&w, g), phase_num(&w, g), trace.join("
"));
    assert_eq!(vox_of(&w, g).duty, duty::OFF);
}

/// A guard without a bed naps at its post in its rest window: ungeared, seated, at the post (the day watch at night, the night watch in the morning).
#[test]
fn voxshift_a_guard_without_a_bed_naps_at_its_post() {
    let mut w = village_world();
    let (ids, _) = town(&mut w, 2, false);
    let (night, day) = watches(&w, &ids);
    let post_of = |w: &World, g: u64| vox_of(w, g).job.unwrap();
    run(&mut w, D2 + 11990, 2500);
    let d = day[0];
    let p = post_of(&w, d);
    assert_eq!(vox_of(&w, d).duty, duty::OFF);
    assert_eq!(phase_num(&w, d), Some(super::schedule::PHASE_POST), "napping at the post");
    assert!(dist(at(&w, d), f64::from(p[0]) + 0.5, f64::from(p[2]) + 0.5) < 3.0, "at its post: {:?} {:?}", at(&w, d), p);
    assert_eq!(vox_of(&w, d).activity, act::SIT, "seated");
    assert_eq!(vox_of(&w, night[0]).duty, duty::ON, "the night watch is out");
    run(&mut w, D2 + 14490, 11710);
    let n = night[0];
    let p = post_of(&w, n);
    assert_eq!(vox_of(&w, n).duty, duty::OFF);
    assert!(dist(at(&w, n), f64::from(p[0]) + 0.5, f64::from(p[2]) + 0.5) < 3.0, "the night watch naps at its post in the morning: {:?} {:?}", at(&w, n), p);
    assert_eq!(vox_of(&w, n).activity, act::SIT);
}

/// An alert (a monster hit a villager, a siege, a ringing alarm) wakes the resting watch: both watches arm and defend.
#[test]
fn voxshift_an_alert_wakes_the_resting_watch() {
    let mut w = village_world();
    let (ids, beds) = town(&mut w, 4, true);
    let (_, day) = watches(&w, &ids);
    run(&mut w, D2 + 11990, 4600);
    for &g in &day {
        assert!(in_bed(&w, g, bed_of(&ids, &beds, g)), "asleep first");
    }
    let arena = w.villages.list[0];
    w.vox_guard_alert(arena, (-20, 61, -20));
    run(&mut w, D2 + 16590, 200);
    for &g in &day {
        let v = vox_of(&w, g);
        assert_eq!(v.flags & flag::SLEEPING_NOW, 0, "woken by the alert");
        assert_eq!(v.duty, duty::ON, "armed");
    }
}

/// A full-moon night has no shifts: every guard is out (day 0 is a full moon), and the morning after they all sleep in.
#[test]
fn voxshift_a_full_moon_night_sends_every_guard_out() {
    let mut w = village_world();
    let (ids, _) = town(&mut w, 4, true);
    run(&mut w, 11990, 3000);
    assert!(ids.iter().all(|&g| vox_of(&w, g).duty == duty::ON), "all four are geared on the full moon");
}

#[test]
fn voxshift_the_pure_rules() {
    let c = VoxConfig::default();
    let list = [10u64, 20, 30, 40];
    assert!(super::shifts::is_night_watch(&c, 2, 15000, &list, 10));
    assert!(!super::shifts::is_night_watch(&c, 2, 15000, &list, 20));
    assert!(super::shifts::is_night_watch(&c, 2, 15000, &list, 30));
    assert!(super::shifts::is_night_watch(&c, 2, 15000, &list, 99), "not on the list: the night watch");
    assert!(super::shifts::is_night_watch(&c, 2, 15000, &[], 5), "an empty list: the night watch");
    assert!(super::shifts::is_night_watch(&c, 0, 15000, &list, 20), "a full-moon night: everybody");
    assert!(!super::shifts::is_night_watch(&c, 0, 3000, &list, 20), "(the full moon is the night's, not the morning's)");
    assert_eq!(super::shifts::day_watch(&list), vec![20, 40]);
    assert!(super::shifts::day_watch(&[10]).is_empty());
    // the rest windows
    assert!(super::shifts::resting(&c, true, 23000, false) && super::shifts::resting(&c, true, 3000, false) && super::shifts::resting(&c, true, 5999, false));
    assert!(!super::shifts::resting(&c, true, 6000, false) && !super::shifts::resting(&c, true, 12000, false) && !super::shifts::resting(&c, true, 20000, false));
    assert!(super::shifts::resting(&c, false, 12000, false) && super::shifts::resting(&c, false, 22999, false));
    assert!(!super::shifts::resting(&c, false, 23000, false) && !super::shifts::resting(&c, false, 3000, false));
    assert!(super::shifts::resting(&c, false, 3000, true), "the morning after a full moon: all sleep in");
}
