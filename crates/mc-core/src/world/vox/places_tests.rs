//! VOX places (slice P1) tests: the seat lists of the heart, the rope and the stalls, the claims (no two villagers on one seat, spacing, a full place), the release on death and
//! unload, the stalls shared by trade, the queue, and the same answer on every run.

use super::super::places::{AnchorKey, Claim, Kind, Prio, QUEUE_WAIT, STALL_GROUP, TTL};
use super::super::schedule::PHASE_NONE;
use super::super::walk_tests::flat;
use super::big_tests::{bell, cfg0, villager};
use super::spread_tests::{crowd, house, lane_world, picks, place_bell, spaced, vox_and_base, Placing, PLACINGS};
use super::*;

const BELL: [i32; 3] = [0, 61, 0];

fn seat_of(w: &World, id: u64) -> Option<(i32, i32, i32)> {
    match w.place_of(id) {
        Some((_, Claim::Seat { cell, .. })) => Some((cell[0], cell[1], cell[2])),
        _ => None,
    }
}

fn lane_houses(w: &mut World) {
    house(w, -15, -11, 2, 8, false, None);
    house(w, -8, -4, 2, 8, true, Some((-6, 2)));
    house(w, -1, 4, 2, 8, false, None);
    house(w, 7, 12, 2, 8, false, None);
    house(w, -14, -10, -8, -2, false, None);
    house(w, -7, -3, -8, -2, false, None);
    house(w, 0, 5, -8, -2, false, None);
    house(w, 8, 13, -8, -2, false, None);
}

/// A world with a bell in the open and the area built for day 0.
fn open_world() -> (World, i32) {
    let mut w = flat(cfg0());
    bell(&mut w);
    // (a villager so that the area counts a gatherer)
    villager(&mut w, -6.5, 14.5, Prof::Unemployed);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    w.time = 9300;
    w.day_time = 9300;
    w.plaza_ensure(&cfg, BELL, 0);
    (w, plaza_key(BELL))
}

#[test]
fn places_no_seat_is_the_anchor_or_the_floor() {
    for lane in [false, true] {
        for p in PLACINGS {
            let mut w = flat(cfg0());
            if lane {
                lane_houses(&mut w);
            } else {
                house(&mut w, 4, 10, -3, 3, false, None);
            }
            let by = place_bell(&mut w, p);
            let ids = crowd(&mut w, by, 20);
            picks(&mut w, &ids);
            let floor = w.vox_bell_floor((0, by, 0));
            let mut n = 0;
            for id in &ids {
                let Some(c) = seat_of(&w, *id) else { continue };
                n += 1;
                assert!(c != (0, by, 0) && c != floor, "{p:?} lane {lane}: seat {c:?} is the bell or its floor");
                assert!(c.0.pow(2) + c.2.pow(2) >= 9, "{p:?} lane {lane}: seat {c:?} is within 3 blocks of the bell column");
            }
            assert_eq!(n, 20, "{p:?} lane {lane}");
        }
    }
}

#[test]
fn places_two_held_seats_are_never_adjacent_across_groups() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let ids = crowd(&mut w, 61, 40);
    let r = picks(&mut w, &ids);
    let cells: Vec<_> = r.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    assert_eq!(cells.len(), 40, "{r:?}");
    let distinct: std::collections::HashSet<_> = cells.iter().collect();
    assert_eq!(distinct.len(), 40, "no two villagers on one seat");
    for (i, a) in cells.iter().enumerate() {
        for b in &cells[..i] {
            assert!((a.0 - b.0).abs().max((a.2 - b.2).abs()) >= 2, "{a:?} and {b:?} are side by side");
        }
    }
    // the village's occupancy grid holds exactly those seats
    let vp = w.vox.as_ref().unwrap().rt.places.villages.values().next().unwrap();
    assert_eq!(vp.taken.len(), 40);
}

#[test]
fn places_full_heart_returns_full_and_the_villager_keeps_its_day() {
    // a closed lane: far fewer seats than villagers
    let mut w = flat(cfg0());
    bell(&mut w);
    house(&mut w, -14, 14, 2, 8, false, None);
    house(&mut w, -14, 14, -8, -2, false, None);
    house(&mut w, 4, 6, -1, 1, false, None);
    house(&mut w, -6, -4, -1, 1, false, None);
    let ids: Vec<u64> = (0..20).map(|i| villager(&mut w, -22.5 + i as f64 * 1.5, 18.5, Prof::Unemployed)).collect();
    picks(&mut w, &ids);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let full: Vec<u64> = ids.iter().copied().filter(|id| w.place_of(*id).is_none()).collect();
    assert!(full.len() >= 10, "{} villagers found the heart full", full.len());
    let vk = plaza_key(BELL);
    let heart = AnchorKey { kind: Kind::Heart, at: BELL };
    for id in &full {
        assert_eq!(w.place_claim(vk, *id, heart, Prio::Social, 0, 0), Claim::Full);
        // ... and the pick leaves it to its own schedule, never the bell
        let (e, v) = vox_and_base(&w, *id);
        let r = w.vox_plaza_gather(&cfg, &e, &v).unwrap();
        assert_eq!(r.0, PHASE_NONE, "{r:?}");
    }
    // the seats held are all valid cells, none on the bell's column
    for id in ids.iter().filter(|id| !full.contains(id)) {
        let c = seat_of(&w, *id).expect("a seat");
        assert!(c.0.pow(2) + c.2.pow(2) >= 9, "{c:?}");
    }
}

#[test]
fn places_third_food_role_gets_a_seat_near_the_stall_and_the_stalls_are_shared_by_trade() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let trades = [Prof::Farmer, Prof::Butcher, Prof::Fisherman, Prof::Farmer, Prof::Farmer, Prof::Butcher];
    let food: Vec<u64> = trades.iter().enumerate().map(|(i, p)| villager(&mut w, -6.5 + i as f64 * 1.5, 14.5, *p)).collect();
    let others: Vec<u64> = (0..8).map(|i| villager(&mut w, -6.5 + i as f64 * 1.5, 17.5, Prof::Unemployed)).collect();
    let mut ids = food.clone();
    ids.extend(others.iter().copied());
    picks(&mut w, &ids);
    let stalls = w.vox.as_ref().unwrap().rt.plazas.values().next().unwrap().stalls.clone();
    assert_eq!(stalls.len(), 2);
    let seats: Vec<_> = food.iter().map(|id| seat_of(&w, *id).expect("every food role has a place")).collect();
    let at_stall = |c: &(i32, i32, i32)| stalls.iter().any(|s| (s[0], s[1], s[2]) == *c);
    assert_eq!(seats.iter().filter(|c| at_stall(c)).count(), 2, "one keeper at each stall, whatever its trade: {seats:?} {stalls:?}");
    let distinct: std::collections::HashSet<_> = seats.iter().collect();
    assert_eq!(distinct.len(), seats.len(), "no two on one cell");
    for c in seats.iter().filter(|c| !at_stall(c)) {
        let d = stalls.iter().map(|s| (f64::from(s[0] - c.0).powi(2) + f64::from(s[2] - c.2).powi(2)).sqrt()).fold(f64::MAX, f64::min);
        assert!(d <= 9.0, "{c:?} is {d:.1} blocks from the nearest stall");
    }
    // the gatherers are on their own seats, none on a stall's cell
    for id in &others {
        let c = seat_of(&w, *id).expect("a seat");
        assert!(!at_stall(&c), "{c:?}");
    }
    // each keeper keeps its stall at the next pick
    let before = seats.clone();
    picks(&mut w, &ids);
    let after: Vec<_> = food.iter().map(|id| seat_of(&w, *id).unwrap()).collect();
    assert_eq!(before, after);
}

#[test]
fn places_claim_order_is_the_same_on_two_runs() {
    let run_once = || {
        let (mut w, ids) = lane_world(20);
        picks(&mut w, &ids)
    };
    assert_eq!(run_once(), run_once());
}

#[test]
fn places_rebuilt_after_reload() {
    let (mut w, ids) = lane_world(20);
    let before = picks(&mut w, &ids);
    // a reload: the runtime tables are gone, the villagers ask again
    {
        let v = w.vox.as_mut().unwrap();
        v.rt.places = Default::default();
        v.rt.plazas.clear();
    }
    let after = picks(&mut w, &ids);
    let cells: Vec<_> = after.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    assert_eq!(cells.len(), 20, "{after:?}");
    spaced(&cells);
    // the first come keeps the seat it would have had: the same villagers, the same order, the same seats
    assert_eq!(before, after);
}

#[test]
fn places_claims_are_released_on_death_unload_goal_end_and_timeout() {
    let (mut w, vk) = open_world();
    let heart = AnchorKey { kind: Kind::Heart, at: BELL };
    // 40 villagers fill an open bell's lattice only partly; claim until a villager is refused by taking every seat
    let ids: Vec<u64> = (0..6).map(|i| villager(&mut w, -6.5 + i as f64, 14.5, Prof::Unemployed)).collect();
    let cells: Vec<_> = ids.iter().map(|id| match w.place_claim(vk, *id, heart, Prio::Social, 0, 0) { Claim::Seat { cell, .. } => cell, c => panic!("{c:?}") }).collect();
    // the first in the order gets the first seat; a villager that died frees it for the next asker
    let first = ids[0];
    assert_eq!(w.place_of(first).map(|p| p.0), Some(heart));
    w.entity_map.remove(&first);
    let newcomer = villager(&mut w, 8.5, 14.5, Prof::Unemployed);
    match w.place_claim(vk, newcomer, heart, Prio::Social, 0, 0) {
        Claim::Seat { cell, .. } => assert_eq!(cell, cells[0], "the seat of the dead villager is free at once"),
        c => panic!("{c:?}"),
    }
    // the goal's end lets go of it
    w.place_release(ids[1]);
    assert!(w.place_of(ids[1]).is_none());
    let again = villager(&mut w, 9.5, 14.5, Prof::Unemployed);
    match w.place_claim(vk, again, heart, Prio::Social, 0, 0) {
        Claim::Seat { cell, .. } => assert_eq!(cell, cells[1]),
        c => panic!("{c:?}"),
    }
    // a hold nobody keeps alive runs out
    w.time += TTL + 1;
    let late = villager(&mut w, 10.5, 14.5, Prof::Unemployed);
    match w.place_claim(vk, late, heart, Prio::Social, 0, 0) {
        Claim::Seat { cell, .. } => assert_eq!(cell, cells[0], "the first seat again: every old hold ran out"),
        c => panic!("{c:?}"),
    }
    assert!(w.place_refresh(ids[2]).is_none(), "an expired hold is lost");
}

#[test]
fn places_the_rope_is_one_seat_beside_the_floor_and_a_higher_priority_takes_it() {
    let (mut w, vk) = open_world();
    let rope = AnchorKey { kind: Kind::Rope, at: BELL };
    let a = villager(&mut w, 3.5, 14.5, Prof::Unemployed);
    let b = villager(&mut w, 4.5, 14.5, Prof::Unemployed);
    let c = villager(&mut w, 5.5, 14.5, Prof::Unemployed);
    let Claim::Seat { cell, face } = w.place_claim(vk, a, rope, Prio::Social, 0, 0) else { panic!("a rope seat") };
    assert!(cell != [0, 61, 0] && (cell[0].abs() <= 1 && cell[2].abs() <= 1), "{cell:?} is beside the floor, not on it");
    assert_eq!(face, super::super::places::Face::Anchor);
    assert_eq!(w.place_claim(vk, b, rope, Prio::Social, 0, 0), Claim::Full, "one at the rope");
    // the ringer takes it, the one that had it is left without
    assert!(matches!(w.place_claim(vk, c, rope, Prio::Role, 0, 0), Claim::Seat { .. }));
    assert!(w.place_refresh(a).is_none(), "its hold was taken");
    assert!(seat_of(&w, c).is_some());
    // the face of a standing holder is the bell
    let (e, _) = vox_and_base(&w, c);
    assert_eq!(w.place_face(&e, c), Some([0, 61, 0]));
}

#[test]
fn places_a_full_stall_queues_nearby_and_the_head_takes_the_freed_seat() {
    let (mut w, vk) = open_world();
    let stall = {
        let p = w.vox.as_ref().unwrap().rt.plazas.values().next().unwrap();
        AnchorKey { kind: Kind::Stall(0), at: p.stalls[0] }
    };
    let g = STALL_GROUP;
    let ids: Vec<u64> = (0..9).map(|i| villager(&mut w, -6.5 + i as f64, 17.5, Prof::Farmer)).collect();
    // the keeper, then the near seats (centre 1), then the queue (2 cells); the rest is full
    let keeper = w.place_claim(vk, ids[0], stall, Prio::Owner, g, 0);
    assert!(matches!(keeper, Claim::Seat { cell, .. } if cell == stall.at), "{keeper:?}");
    let mut seats = 0;
    let mut queued = Vec::new();
    let mut full = 0;
    for id in &ids[1..] {
        match w.place_claim(vk, *id, stall, Prio::Social, g, 1) {
            Claim::Seat { cell, .. } => {
                seats += 1;
                assert!(cell != stall.at && cell != [0, 61, 0]);
            }
            Claim::Queue { cell, n } => {
                assert!(cell != stall.at && cell != [0, 61, 0] && (cell[0] - stall.at[0]).abs().max((cell[2] - stall.at[2]).abs()) >= 2, "queue cell {cell:?}");
                queued.push((*id, n));
            }
            Claim::Full => full += 1,
            Claim::Later => panic!("later"),
        }
    }
    assert_eq!((seats, queued.len(), full), (4, 2, 2), "4 seats near the stall, 2 queue cells, then full");
    // a seat comes free: the head of the queue takes it at its refresh, the second moves up
    let near = ids[1..].iter().copied().find(|id| seat_of(&w, *id).is_some()).unwrap();
    w.place_release(near);
    let (head, second) = (queued[0].0, queued[1].0);
    assert!(matches!(w.place_refresh(head), Some(Claim::Seat { .. })), "the head is promoted");
    assert!(seat_of(&w, head).is_some());
    assert!(matches!(w.place_refresh(second), Some(Claim::Queue { n: 0, .. })), "the second is the head now");
    // a queue wait past QUEUE_WAIT gives up: the villager's own schedule
    w.time += QUEUE_WAIT + 1;
    assert_eq!(w.place_claim(vk, second, stall, Prio::Social, g, 1), Claim::Full);
    assert!(w.place_of(second).is_none());
    assert!(w.vox_unreach_mask(second) & (1 << super::super::walk::unreach::SPOT) != 0, "this kind of target is left alone for a while");
}

#[test]
fn places_a_big_village_has_several_centres_and_the_rope_leaves_the_hearts_seats_alone() {
    // 40 villagers: 2 centres
    let mut w = flat(cfg0());
    bell(&mut w);
    let ids = crowd(&mut w, 61, 40);
    picks(&mut w, &ids);
    let p = w.vox.as_ref().unwrap().rt.plazas.values().next().unwrap();
    assert!(p.centres.len() >= 2, "{:?}", p.centres);
    let before: Vec<_> = ids.iter().map(|id| seat_of(&w, *id)).collect();
    let (vk, rope) = (plaza_key(BELL), AnchorKey { kind: Kind::Rope, at: BELL });
    let ringer = ids[0];
    let c = w.place_claim(vk, ringer, rope, Prio::Role, 0, 0);
    assert!(matches!(c, Claim::Seat { .. }), "{c:?}");
    // (a villager holds one place at a time: the ringer left its heart seat)
    assert!(w.place_of(ringer).unwrap().0 == rope);
    let after: Vec<_> = ids.iter().skip(1).map(|id| seat_of(&w, *id)).collect();
    assert_eq!(before[1..], after[..]);
}

/// The positions of a crowd at a hung bell between houses, for the pictures (`tools/scripts/voxplaces_shots.py`): inert unless the marker file `crates/mc-core/.places_probe`
/// exists (never committed); then it fails on purpose and prints `PROBE {json}` in its panic message (the VM test summary shows it). The gathering is one world from 9300, the
/// meal another that starts at the meal hour with hungry villagers (the first one at the chest, the others queue; P2).
#[test]
fn places_probe_positions() {
    if !std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.places_probe")).exists() {
        return;
    }
    let scene = |n: usize| -> (World, Vec<u64>, i32) {
        let mut w = flat(VoxConfig { hours_late_start: 2000, moon_full_watch: false, ..cfg0() });
        lane_houses(&mut w);
        let by = place_bell(&mut w, Placing::Hung(63));
        super::big_tests::chest_with_bread(&mut w, [3, 61, 1]);
        let ids: Vec<u64> = (0..n).map(|i| villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5, if i % 5 == 4 { Prof::Nitwit } else { Prof::Unemployed })).collect();
        for id in &ids {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) {
                if let Some(v) = m.vil.vox.as_mut() {
                    let v = std::sync::Arc::make_mut(v);
                    v.bell = Some([0, by, 0]);
                    // (hungry: the meal walks to the bell's chest)
                    v.inventory.clear();
                }
            }
        }
        (w, ids, by)
    };
    let sample = |w: &World, ids: &[u64]| -> String {
        let rows: Vec<String> = ids
            .iter()
            .map(|id| {
                let b = w.entity_map[id].base();
                format!("[{:.2},{:.2},{:.0}]", b.x, b.z, b.yaw)
            })
            .collect();
        format!("[{}]", rows.join(","))
    };
    let phases = |w: &World, ids: &[u64]| -> String { ids.iter().map(|id| super::big_tests::phase(w, *id).to_string()).collect::<Vec<_>>().join(",") };
    let (mut w, ids, _) = scene(20);
    let mut gather = (String::new(), String::new());
    for t in 9300..10200 {
        super::super::walk_tests::run(&mut w, t, 1);
        if t == 10100 {
            gather = (sample(&w, &ids), phases(&w, &ids));
        }
    }
    let (mut w, ids, _) = scene(20);
    let mut meal = (String::new(), String::new());
    let mut all: Vec<String> = Vec::new();
    for t in 11000..11900 {
        super::super::walk_tests::run(&mut w, t, 1);
        if t % 50 == 0 {
            let ph = phases(&w, &ids);
            all.push(format!("t{t}: {ph}"));
            // (the picture: the moment most villagers walk to or stand at the chest)
            let chest = |p: &str| p.split(',').filter(|x| *x == "11").count();
            if chest(&ph) >= chest(&meal.1) {
                meal = (sample(&w, &ids), ph);
            }
        }
    }
    panic!("PROBE {{\"gather\":{},\"meal\":{},\"gather_phases\":\"{}\",\"meal_phases\":\"{}\"}} PHASES {}", gather.0, meal.0, gather.1, meal.1, all.join(" | "));
}
