//! VOX-DOOR-WARDEN and VOX-RALLY tests (`warden.rs`, `rally.rs`): the door warden of a house with children during an alarm, the rally of free guards to a guard that
//! stands its ground, the victory pose. The world tests call the 10-tick steps directly (the entity tick would change the fixtures: the tactics records are written by hand)
//! except where the walk or the pose bit is the point (`run`). NOT COMPILED YET (code-only, 2026-11-21): the first compile may need fixture touch-ups.

use super::combat_tests::{guard_at, house, run, village_world, villager_at};
use super::defend_tests::{armed_guard, hold, mob, monster};
use super::menace_tests::NIGHT;
use super::rally::{self, Join};
use super::tactics::{Fight, Stance};
use super::walk_tests::{at, dist, vox_of};
use super::warden::{self, Warden};
use super::*;
use crate::vox_ext::types::flag;
use std::sync::Arc;

// ---------------------------------------------------------------- the pure rules

#[test]
fn a_child_is_inside_a_house_past_the_door_plane_and_in_its_room() {
    // the door (19, 61, 0), the inside to the east
    let d = [19, 61, 0];
    assert!(warden::inside_door(d, (1, 0), [22.5, 61.0, 0.5]));
    assert!(warden::inside_door(d, (1, 0), [20.5, 61.0, 3.0]));
    assert!(!warden::inside_door(d, (1, 0), [17.0, 61.0, 0.5]), "outside the door");
    assert!(!warden::inside_door(d, (1, 0), [19.5, 61.0, 0.5]), "in the doorway is not inside");
    assert!(!warden::inside_door(d, (1, 0), [30.5, 61.0, 0.5]), "too far in");
    assert!(!warden::inside_door(d, (1, 0), [22.5, 66.0, 0.5]), "another floor");
    // the other way round (the inside to the north)
    assert!(warden::inside_door([0, 61, 0], (0, -1), [0.5, 61.0, -2.5]));
    assert!(!warden::inside_door([0, 61, 0], (0, -1), [0.5, 61.0, 2.5]));
}

#[test]
fn the_wardens_head_looks_out_of_the_house() {
    let (x, y, z) = warden::gaze_point([19, 61, 0], (-1.0, 0.0));
    assert!(x < 19.0 - 7.0 && (z - 0.5).abs() < 1e-9, "west of the door: {x} {z}");
    assert!((y - 62.62).abs() < 1e-9, "at eye height");
    let (x, _, z) = warden::gaze_point([0, 61, 0], (0.0, 1.0));
    assert!((x - 0.5).abs() < 1e-9 && z > 7.0);
}

#[test]
fn a_warden_holds_against_a_far_monster_walks_back_when_pulled_away_and_chases_a_near_one() {
    let cell = (19.5, 0.5);
    assert!(!warden::leash_pulls((19.5, 0.5), (24.5, 0.5), cell), "the monster is at the door: the plain fight");
    assert!(warden::leash_pulls((19.5, 0.5), (30.5, 0.5), cell), "a monster far from the door is not chased");
    assert!(warden::leash_pulls((12.0, 0.5), (14.0, 0.5), cell), "the guard was pulled 7.5 blocks off: back");
    assert!(!warden::leash_pulls((14.0, 0.5), (16.0, 0.5), cell), "5.5 off with the monster near the door: still the fight");
}

#[test]
fn the_nearest_free_guard_in_range_is_picked_and_a_tie_goes_to_the_lower_id() {
    let free = [(7u64, [30.5, 61.0, 0.5]), (3, [12.5, 61.0, 0.5]), (9, [12.5, 61.0, 0.5])];
    assert_eq!(warden::pick_guard(&free, [19, 61, 0]), Some(3));
    assert_eq!(warden::pick_guard(&[], [19, 61, 0]), None);
    assert_eq!(warden::pick_guard(&[(1, [100.5, 61.0, 0.5])], [19, 61, 0]), None, "out of range");
}

#[test]
fn the_joiners_stand_to_either_side_of_the_leader_and_a_step_behind() {
    let dir = rally::unit((0.0, 0.0), (10.0, 0.0));
    assert!((dir.0 - 1.0).abs() < 1e-9 && dir.1.abs() < 1e-9);
    assert_eq!(rally::unit((3.0, 3.0), (3.0, 3.0)), (1.0, 0.0), "the same point: east, not NaN");
    let left = rally::side_offsets(dir, 1.0);
    let right = rally::side_offsets(dir, -1.0);
    assert!(left[0].1 > 1.5 && left[0].0.abs() < 1e-9, "beside it");
    assert!(right[0].1 < -1.5);
    assert!(left[1].0 < 0.0 && left[2].0 < 0.0, "the fall-back cells are behind it (away from the enemy)");
}

#[test]
fn the_pose_roll_is_fixed_for_a_victory_and_spreads_over_the_guards() {
    assert_eq!(rally::salute_roll(5, 1020), rally::salute_roll(5, 1020));
    let yes = (0..1000u64).filter(|k| rally::salute_roll(*k, 1020)).count();
    assert!((400..=600).contains(&yes), "about half of the victories: {yes}");
}

// ---------------------------------------------------------------- the door warden

/// A village with the plank house (its door at (19, 61, 0), the inside to the east), `children` children in it and `guards` armed guards outside. No alarm yet.
fn setup(guards: usize, children: usize) -> (World, Vec<u64>, Vec<u64>) {
    let mut w = village_world();
    w.ambient_darkness = 11;
    house(&mut w);
    let kids: Vec<u64> = (0..children).map(|i| villager_at(&mut w, 22.5, 0.5 + i as f64, true, [24, 61, 2])).collect();
    let spots = [(12.5, 0.5), (10.5, 6.5), (-10.5, 0.5), (0.5, -10.5)];
    let gs: Vec<u64> = (0..guards).map(|i| armed_guard(&mut w, spots[i].0, spots[i].1)).collect();
    (w, gs, kids)
}

fn ring(w: &mut World, until: i64) {
    w.vox.as_mut().unwrap().rt.alarm.insert(1, (until, 0));
}

/// One scan of the warden step at world time `t` (a multiple of 10).
fn scan_at(w: &mut World, t: i64) {
    w.time = t;
    w.day_time = t;
    w.vox_warden_tick();
}

fn posts(w: &World) -> Vec<Warden> {
    w.vox.as_ref().unwrap().rt.warden.posts.clone()
}

#[test]
fn an_alarm_gives_the_nearest_free_guard_the_door_of_a_house_with_a_child() {
    let (mut w, gs, _kids) = setup(3, 1);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    let p = posts(&w);
    assert_eq!(p.len(), 1, "one house, one warden");
    assert_eq!((p[0].guard, p[0].door, p[0].vid), (gs[0], [19, 61, 0], 1), "the nearest guard, the house's door");
    assert_eq!(p[0].out, (-1.0, 0.0), "out of the house: west");
    assert_eq!(w.vox_warden_cell(gs[0]), Some((19, 61, 0)), "it stands in the doorway");
    assert_eq!(w.vox_warden_cell(gs[1]), None, "the other guards keep their own pick");
    assert!(w.vox_is_warden(gs[0]) && !w.vox_is_warden(gs[2]));
    // the next looks add nobody: one warden per house
    scan_at(&mut w, NIGHT + 10);
    scan_at(&mut w, NIGHT + 20);
    assert_eq!(posts(&w).len(), 1);
}

#[test]
fn there_is_one_warden_per_house_however_many_children_and_guards() {
    let (mut w, _gs, _kids) = setup(4, 3);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    scan_at(&mut w, NIGHT + 10);
    assert_eq!(posts(&w).len(), 1);
}

#[test]
fn no_alarm_no_child_or_no_spare_guard_means_no_warden() {
    // no alarm
    let (mut w, _, _) = setup(3, 1);
    scan_at(&mut w, NIGHT);
    assert!(posts(&w).is_empty(), "no alarm");
    // an adult in the house is no reason
    let mut w = village_world();
    house(&mut w);
    villager_at(&mut w, 22.5, 0.5, false, [24, 61, 2]);
    for s in [(12.5, 0.5), (10.5, 6.5), (-10.5, 0.5)] {
        armed_guard(&mut w, s.0, s.1);
    }
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert!(posts(&w).is_empty(), "no child inside");
    // a child outside the house
    let mut w = village_world();
    house(&mut w);
    villager_at(&mut w, 12.5, 6.5, true, [24, 61, 2]);
    for s in [(12.5, 0.5), (10.5, 6.5), (-10.5, 0.5)] {
        armed_guard(&mut w, s.0, s.1);
    }
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert!(posts(&w).is_empty(), "the child is outside");
    // a lone guard is the village's fight, two guards: one at the door
    let (mut w, _, _) = setup(1, 1);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert!(posts(&w).is_empty(), "the only guard stays free");
    let (mut w, _, _) = setup(2, 1);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1, "half of two");
}

#[test]
fn a_guard_that_is_fighting_or_standing_is_not_taken_for_the_door() {
    let (mut w, gs, _kids) = setup(3, 1);
    let z = monster(&mut w, MobKind::Zombie, -40.5, 61.0, 0.5, true);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&gs[0]) {
        m.mob.attack_target = Some(z);
    }
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).iter().map(|p| p.guard).collect::<Vec<_>>(), vec![gs[1]], "the nearest free one: not the fighting guard");
    // a guard in a stand
    let (mut w, gs, _kids) = setup(3, 1);
    w.vox.as_mut().unwrap().rt.tactics.fights.insert(gs[0], Fight { stance: Stance::StandGround, target: 99, at: [12, 61, 0], since: NIGHT, until: NIGHT + 80, seen: NIGHT, ..Default::default() });
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).iter().map(|p| p.guard).collect::<Vec<_>>(), vec![gs[1]]);
    // a guard that joined a rally
    let (mut w, gs, _kids) = setup(3, 1);
    w.vox.as_mut().unwrap().rt.rally.joined.insert(gs[0], Join { leader: gs[2], cell: [12, 61, 0], until: NIGHT + 100 });
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).iter().map(|p| p.guard).collect::<Vec<_>>(), vec![gs[1]]);
}

#[test]
fn the_warden_leaves_its_door_when_the_alarm_ends() {
    let (mut w, gs, _kids) = setup(3, 1);
    let _z = monster(&mut w, MobKind::Zombie, 5.5, 61.0, 0.5, true);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1);
    scan_at(&mut w, NIGHT + 590);
    assert_eq!(posts(&w).len(), 1, "still ringing");
    scan_at(&mut w, NIGHT + 600);
    assert!(posts(&w).is_empty(), "the alarm is over");
    assert_eq!(w.vox_warden_cell(gs[0]), None, "the guard's pick is its own again");
}

#[test]
fn a_post_ends_when_the_alarm_rings_on_but_no_monster_is_near_the_door() {
    // a cave zombie far below the village keeps the alarm up for hours: no monster in the scan box
    let (mut w, gs, _kids) = setup(3, 1);
    ring(&mut w, NIGHT + 100_000);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1);
    scan_at(&mut w, NIGHT + warden::QUIET_TICKS);
    assert_eq!(posts(&w).len(), 1, "within the grace");
    scan_at(&mut w, NIGHT + warden::QUIET_TICKS + 10);
    assert!(posts(&w).is_empty(), "the post ended after the grace");
    assert_eq!(w.vox_warden_cell(gs[0]), None);
    // and it is not given again at once
    scan_at(&mut w, NIGHT + warden::QUIET_TICKS + 20);
    assert!(posts(&w).is_empty(), "no monster, no new post at that door");
    // a monster comes: the door may get a guard again
    let _z = monster(&mut w, MobKind::Zombie, 5.5, 61.0, 0.5, true);
    scan_at(&mut w, NIGHT + warden::QUIET_TICKS + 30);
    assert_eq!(posts(&w).len(), 1, "a monster at the village again");
}

#[test]
fn a_monster_near_the_door_keeps_the_post() {
    let (mut w, gs, _kids) = setup(3, 1);
    let _z = monster(&mut w, MobKind::Zombie, 5.5, 61.0, 0.5, true);
    ring(&mut w, NIGHT + 100_000);
    for t in (0..=1000).step_by(10) {
        scan_at(&mut w, NIGHT + t);
    }
    assert_eq!(posts(&w).len(), 1);
    assert_eq!(posts(&w)[0].guard, gs[0]);
    assert_eq!(posts(&w)[0].since, NIGHT, "the same post all along");
}

#[test]
fn a_post_ends_when_its_door_is_gone_or_no_child_is_inside_any_more() {
    // the door leaves the village's door list
    let (mut w, _gs, _kids) = setup(3, 1);
    let _z = monster(&mut w, MobKind::Zombie, 5.5, 61.0, 0.5, true);
    ring(&mut w, NIGHT + 100_000);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1);
    let a = w.villages.list[0];
    w.villages.arena[a].doors.clear();
    scan_at(&mut w, NIGHT + 10);
    assert!(posts(&w).is_empty(), "no door, no post");
    // the child left (it is outside, in the open)
    let (mut w, _gs, kids) = setup(3, 1);
    let _z = monster(&mut w, MobKind::Zombie, 5.5, 61.0, 0.5, true);
    ring(&mut w, NIGHT + 100_000);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&kids[0]) {
        World::set_position_and_angles(&mut m.base, &mut m.living, 12.5, 61.0, 6.5, 0.0, 0.0);
    }
    scan_at(&mut w, NIGHT + warden::LOST_TICKS);
    assert_eq!(posts(&w).len(), 1, "within the grace");
    scan_at(&mut w, NIGHT + warden::LOST_TICKS + 10);
    assert!(posts(&w).is_empty(), "the child is out: the post ended and no house needs one");
}

#[test]
fn a_warden_that_is_gone_is_replaced_after_a_while() {
    let (mut w, gs, _kids) = setup(3, 1);
    ring(&mut w, NIGHT + 1000);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w)[0].guard, gs[0]);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&gs[0]) {
        m.living.health = 0.0;
    }
    for t in (10..=130).step_by(10) {
        scan_at(&mut w, NIGHT + t);
    }
    let p = posts(&w);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].guard, gs[1], "the next nearest free guard holds the door");
}

#[test]
fn the_door_warden_can_be_switched_off_for_the_a_b_run() {
    let (mut w, _, _) = setup(3, 1);
    w.vox.as_mut().unwrap().rt.warden.off = true;
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert!(posts(&w).is_empty());
}

/// The walk: the guard goes to the door of the house, stands in it with its head turned out, and the child stays where it is.
#[test]
fn the_warden_walks_to_the_doorway_and_faces_out() {
    let (mut w, gs, kids) = setup(3, 1);
    ring(&mut w, NIGHT + 600);
    // (no monster near: the post lasts the quiet grace of 200 ticks)
    for t in 0..190 {
        hold(&mut w, kids[0], 22.5, 0.5);
        run(&mut w, NIGHT + t, 1);
    }
    let p = posts(&w);
    assert_eq!(p.len(), 1, "{p:?}");
    let g = p[0].guard;
    let pos = at(&w, g);
    assert!(dist(pos, 19.5, 0.5) <= 1.7 || dist(pos, 20.5, 0.5) <= 1.7, "in or just inside the doorway: {pos:?}");
    let m = mob(&w, g).expect("alive");
    let yaw = f64::from(m.living.head_yaw).rem_euclid(360.0);
    assert!((yaw - 90.0).abs() < 30.0, "looking west, out of the house (yaw 90): {yaw}");
    let _ = gs;
}

// ---------------------------------------------------------------- the rally

/// The leader at the origin stands its ground against a zombie 10 blocks east; a villager is near the zombie; guards 11.7, 13.6, 20.2 and 40 blocks away.
fn stand_scene(with_villager: bool) -> (World, u64, u64, Vec<u64>) {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let leader = armed_guard(&mut w, 0.5, 0.5);
    let z = monster(&mut w, MobKind::Zombie, 10.5, 61.0, 0.5, true);
    if with_villager {
        villager_at(&mut w, 6.5, 2.5, false, [9, 61, 9]);
    }
    let gs = vec![armed_guard(&mut w, -12.5, 4.5), armed_guard(&mut w, -5.5, -9.5), armed_guard(&mut w, 3.5, 20.5), armed_guard(&mut w, 40.5, 0.5)];
    w.time = 1000;
    w.day_time = 1000;
    set_stand(&mut w, leader, z, Stance::StandGround);
    (w, leader, z, gs)
}

fn set_stand(w: &mut World, leader: u64, z: u64, stance: Stance) {
    w.vox.as_mut().unwrap().rt.tactics.fights.insert(leader, Fight { stance, target: z, at: [0, 61, 0], since: 1000, until: 1080, seen: 1000, ..Default::default() });
}

fn joined(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.vox.as_ref().unwrap().rt.rally.joined.keys().copied().collect();
    v.sort_unstable();
    v
}

#[test]
fn free_guards_in_range_join_a_guard_that_stands_its_ground_near_villagers() {
    let (mut w, leader, _z, gs) = stand_scene(true);
    w.vox_rally_tick();
    let mut want = vec![gs[0], gs[1]];
    want.sort_unstable();
    assert_eq!(joined(&w), want, "the two nearest of the free guards within 24 blocks");
    let rt = &w.vox.as_ref().unwrap().rt.rally;
    assert_eq!((rt.rallied, rt.done.get(&leader).copied()), (2, Some(1000)));
    let (a, b) = (rt.joined[&gs[0]], rt.joined[&gs[1]]);
    assert_ne!(a.cell, b.cell, "one on each side");
    for j in [a, b] {
        assert_eq!(j.leader, leader);
        assert!(f64::from(j.cell[0]).hypot(f64::from(j.cell[2])) <= 4.0, "at its side: {:?}", j.cell);
        assert!(j.until > 1000 && j.until <= 1080, "ends with the stand at the latest");
    }
    assert!(a.cell[2] * b.cell[2] < 0, "left and right of an enemy to the east");
    assert!(w.vox_rally_cell(gs[0]).is_some() && w.vox_rally_cell(gs[2]).is_none() && w.vox_rally_cell(leader).is_none());
    // one rally per stand
    w.time = 1010;
    w.vox_rally_tick();
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.rallied, 2);
    assert_eq!(joined(&w).len(), 2);
}

#[test]
fn no_rally_without_villagers_near_the_monster_or_without_a_stand() {
    let (mut w, _leader, _z, _gs) = stand_scene(false);
    w.vox_rally_tick();
    assert!(joined(&w).is_empty(), "nobody to protect near the monster");
    let (mut w, leader, z, _gs) = stand_scene(true);
    for stance in [Stance::Free, Stance::HoldWall, Stance::FallBack, Stance::Watch] {
        set_stand(&mut w, leader, z, stance);
        w.vox_rally_tick();
        assert!(joined(&w).is_empty(), "{stance:?} is no stand");
    }
}

#[test]
fn nobody_is_called_to_a_stand_against_a_creeper() {
    // (an archer stands against a creeper: the side cells would be inside its blast)
    let (mut w, leader, _z, _gs) = stand_scene(true);
    let c = monster(&mut w, MobKind::Creeper, 10.5, 61.0, 0.5, false);
    set_stand(&mut w, leader, c, Stance::StandGround);
    w.vox_rally_tick();
    assert!(joined(&w).is_empty());
}

#[test]
fn busy_guards_and_door_wardens_are_not_called() {
    let (mut w, _leader, z, gs) = stand_scene(true);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&gs[1]) {
        m.mob.attack_target = Some(z);
    }
    w.vox.as_mut().unwrap().rt.warden.posts.push(Warden { guard: gs[0], vid: 1, door: [19, 61, 0], cell: [19, 61, 0], alt: [20, 61, 0], out: (-1.0, 0.0), since: 0, seen: 1000, child_seen: 1000, monster_seen: 1000 });
    w.vox_rally_tick();
    assert_eq!(joined(&w), vec![gs[2]], "the fighting guard and the warden stay out");
}

#[test]
fn the_join_ends_with_the_stand_or_the_leader() {
    let (mut w, leader, z, _gs) = stand_scene(true);
    w.vox_rally_tick();
    assert_eq!(joined(&w).len(), 2);
    // the stand is over (the record is free again)
    set_stand(&mut w, leader, z, Stance::Free);
    w.time = 1010;
    w.vox_rally_tick();
    assert!(joined(&w).is_empty());
    // the leader died
    let (mut w, leader, _z, _gs) = stand_scene(true);
    w.vox_rally_tick();
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&leader) {
        m.living.health = 0.0;
    }
    w.time = 1010;
    w.vox_rally_tick();
    assert!(joined(&w).is_empty(), "a dead leader calls nobody");
    // the time is up
    let (mut w, _leader, _z, gs) = stand_scene(true);
    w.vox_rally_tick();
    w.time = 1090;
    assert_eq!(w.vox_rally_cell(gs[0]), None, "after `until` the pick is the guard's own");
}

// ---------------------------------------------------------------- the victory pose

/// Three guards (two within 16 blocks of the first), a kill by the first at a time whose roll passes (`yes`) or fails.
fn victory(yes: bool) -> (World, Vec<u64>, i64) {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gs = vec![armed_guard(&mut w, 0.5, 0.5), armed_guard(&mut w, 5.5, 3.5), armed_guard(&mut w, 30.5, 0.5)];
    let t0 = (1000i64..).step_by(10).find(|t| rally::salute_roll(gs[0], t + rally::SALUTE_WAIT) == yes).unwrap();
    w.time = t0;
    w.day_time = t0;
    w.vox_guard_kill_by(gs[0], false);
    (w, gs, t0)
}

fn posed(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.vox.as_ref().unwrap().rt.rally.pose.keys().copied().collect();
    v.sort_unstable();
    v
}

fn tick_to(w: &mut World, t: i64) {
    w.time = t;
    w.day_time = t;
    w.vox_rally_tick();
}

#[test]
fn after_the_last_kill_the_guards_near_hold_the_pose_for_one_second() {
    let (mut w, gs, t0) = victory(true);
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.won.len(), 1, "the kill waits");
    tick_to(&mut w, t0 + 10);
    assert!(posed(&w).is_empty(), "not yet");
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    let mut want = vec![gs[0], gs[1]];
    want.sort_unstable();
    assert_eq!(posed(&w), want, "the killer and the guard near it, not the far one");
    assert!(w.vox_rally_posing(gs[0]) && w.vox_rally_posing(gs[1]) && !w.vox_rally_posing(gs[2]));
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.saluted, 2);
    w.time = t0 + rally::SALUTE_WAIT + rally::SALUTE_TICKS;
    assert!(!w.vox_rally_posing(gs[0]), "one second");
    tick_to(&mut w, t0 + rally::SALUTE_WAIT + rally::SALUTE_TICKS + 10);
    assert!(posed(&w).is_empty(), "the pose is forgotten");
    assert!(w.vox.as_ref().unwrap().rt.rally.won.is_empty());
}

#[test]
fn only_some_of_the_victories_get_a_pose_and_a_village_has_a_cooldown() {
    let (mut w, gs, t0) = victory(false);
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert!(posed(&w).is_empty(), "the roll said no");
    assert!(w.vox.as_ref().unwrap().rt.rally.won.is_empty(), "the kill is used up");
    // one that passes
    let (mut w, gs2, t0) = victory(true);
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.saluted, 2);
    // the next victory, inside the cooldown: nothing
    let t1 = (t0 + 100..).step_by(10).find(|t| rally::salute_roll(gs2[0], t + rally::SALUTE_WAIT)).unwrap();
    w.time = t1;
    w.vox_guard_kill_by(gs2[0], false);
    tick_to(&mut w, t1 + rally::SALUTE_WAIT);
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.saluted, 2, "the village had its pose a moment ago");
    // after the cooldown: again
    let t2 = (t0 + rally::SALUTE_COOLDOWN + 100..).step_by(10).find(|t| rally::salute_roll(gs2[0], t + rally::SALUTE_WAIT)).unwrap();
    w.time = t2;
    w.vox_guard_kill_by(gs2[0], false);
    tick_to(&mut w, t2 + rally::SALUTE_WAIT);
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.saluted, 4);
    let _ = gs;
}

#[test]
fn no_pose_while_a_monster_is_near_the_killer_has_a_new_target_or_for_a_warden() {
    // a monster 8 blocks away: the fight goes on
    let (mut w, _gs, t0) = victory(true);
    monster(&mut w, MobKind::Zombie, 8.5, 61.0, 0.5, false);
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert!(posed(&w).is_empty(), "a monster within 16 blocks");
    // a monster far away does not stop it
    let (mut w, _gs, t0) = victory(true);
    monster(&mut w, MobKind::Zombie, 60.5, 61.0, 0.5, false);
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert_eq!(posed(&w).len(), 2);
    // the killer is in the next fight already
    let (mut w, gs, t0) = victory(true);
    let z = monster(&mut w, MobKind::Zombie, 60.5, 61.0, 0.5, false);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&gs[0]) {
        m.mob.attack_target = Some(z);
    }
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert!(posed(&w).is_empty());
    // a door warden holds its door, it does not pose
    let (mut w, gs, t0) = victory(true);
    w.vox.as_mut().unwrap().rt.warden.posts.push(Warden { guard: gs[1], vid: 1, door: [19, 61, 0], cell: [19, 61, 0], alt: [20, 61, 0], out: (-1.0, 0.0), since: 0, seen: t0, child_seen: t0, monster_seen: t0 });
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert_eq!(posed(&w), vec![gs[0]]);
}

#[test]
fn a_dead_killer_gets_no_pose_and_the_steps_survive_empty_worlds() {
    let (mut w, gs, t0) = victory(true);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&gs[0]) {
        m.living.health = 0.0;
    }
    tick_to(&mut w, t0 + rally::SALUTE_WAIT);
    assert!(posed(&w).is_empty());
    // no overhaul: nothing runs, nothing panics
    let mut w = World::new(true);
    assert!(w.vox.is_none());
    w.vox_warden_tick();
    w.vox_rally_tick();
    w.vox_guard_kill_by(1, false);
    assert!(w.vox_warden_cell(1).is_none() && w.vox_rally_cell(1).is_none() && !w.vox_rally_posing(1) && !w.vox_is_warden(1));
    // the overhaul on, but no village and no guard
    let mut w = village_world();
    w.vox_guard_kill_by(77, false);
    tick_to(&mut w, 1020);
    ring(&mut w, 5000);
    scan_at(&mut w, 1030);
    assert!(posed(&w).is_empty() && posts(&w).is_empty());
}

/// The pose bit the clients draw: on while the pose is held, off after; a guard with no pose and no target has none.
#[test]
fn the_pose_is_the_fighting_arms_bit_and_ends_with_the_pose() {
    let mut w = village_world();
    w.ambient_darkness = 4;
    let g = guard_at(&mut w, [6, 61, -6], 0.5, 0.5, 3, None);
    run(&mut w, NIGHT, 10);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW == 0);
    w.vox.as_mut().unwrap().rt.rally.pose.insert(g, NIGHT + 60);
    run(&mut w, NIGHT + 10, 10);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW != 0, "the arms are up");
    run(&mut w, NIGHT + 20, 60);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW == 0, "down again");
}

// ---------------------------------------------------------------- review 1124 lows

fn vox_guard_mut(w: &mut World, id: u64, f: impl FnOnce(&mut VoxVillager)) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        f(Arc::make_mut(m.vil.vox.as_mut().unwrap()));
    }
}

#[test]
fn a_patrol_guard_and_a_squad_guard_are_not_taken_for_a_door() {
    let (mut w, gs, _kids) = setup(3, 1);
    Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.patrols = true;
    // the nearest guard is out with a night patrol, the next one is in a patrol squad's book
    vox_guard_mut(&mut w, gs[0], |v| {
        let g = v.guard.as_mut().unwrap();
        g.patrol = 1;
        g.garrison = false;
    });
    w.vox.as_mut().unwrap().rt.assign.insert(gs[1], 99);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    let p = posts(&w);
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(p[0].guard, gs[2], "the patrol guard and the squad guard are left alone");
}

#[test]
fn a_guard_that_gave_up_a_door_is_not_picked_for_it_again_until_the_alarm_ends() {
    let (mut w, gs, _kids) = setup(3, 1);
    ring(&mut w, NIGHT + 600);
    w.vox.as_mut().unwrap().rt.warden.gave_up.push((1, gs[0], [19, 61, 0]));
    scan_at(&mut w, NIGHT);
    let p = posts(&w);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].guard, gs[1], "the next nearest guard, not the one that gave up");
    // the alarm ends: the book is cleared
    scan_at(&mut w, NIGHT + 600);
    assert!(w.vox.as_ref().unwrap().rt.warden.gave_up.is_empty());
}

#[test]
fn switching_the_guards_part_off_clears_the_posts() {
    let (mut w, _gs, _kids) = setup(3, 1);
    ring(&mut w, NIGHT + 600);
    scan_at(&mut w, NIGHT);
    assert_eq!(posts(&w).len(), 1);
    Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.guards = false;
    scan_at(&mut w, NIGHT + 10);
    assert!(posts(&w).is_empty(), "no stale post to come back with the part");
}

#[test]
fn a_stand_nobody_is_called_to_gets_its_one_try_and_is_not_scanned_again() {
    // no villager near the monster: the stand is marked done, so it does not hold one of the four places any more
    let (mut w, leader, _z, _gs) = stand_scene(false);
    w.vox_rally_tick();
    assert_eq!(w.vox.as_ref().unwrap().rt.rally.done.get(&leader).copied(), Some(1000), "one try per stand");
    assert!(joined(&w).is_empty());
    // a villager walking up later does not start a rally for the same stand
    villager_at(&mut w, 6.5, 2.5, false, [9, 61, 9]);
    w.time = 1010;
    w.vox_rally_tick();
    assert!(joined(&w).is_empty());
}
