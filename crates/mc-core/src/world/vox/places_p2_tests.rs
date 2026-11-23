//! VOX places (slice P2) tests: the chest (two users and a queue of three), a station (the owner takes the place of a visitor), a door (one user, one waiting cell), the foot of
//! a bed (two children), the ring round a bell with no meeting area, and the rule that a full place is never answered with the anchor itself.

use super::super::places::{AnchorKey, Ask, Claim, Kind, Prio, QUEUE_WAIT};
use super::super::schedule::{PHASE_CHEST, PHASE_NONE};
use super::super::walk_tests::{flat, put, run};
use super::big_tests::{bell, cfg0, chest_with_bread, villager};
use super::spread_tests::vox_and_base;
use super::*;
use crate::vox_ext::beats::{Cur, DEAD, K_DOOR, K_SHELTER};

const BELL: [i32; 3] = [0, 61, 0];

fn at_xz(w: &World, id: u64, x: f64, z: f64) -> EntityBase {
    let (mut e, _) = vox_and_base(w, id);
    e.x = x;
    e.z = z;
    e
}

fn cheb(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs().max((a[2] - b[2]).abs())
}

fn villagers(w: &mut World, n: usize, x: f64, z: f64) -> Vec<u64> {
    (0..n).map(|i| villager(w, x + i as f64 * 0.5, z, Prof::Unemployed)).collect()
}

fn chest_claim(w: &mut World, id: u64, chest: [i32; 3], x: f64, z: f64) -> Claim {
    let e = at_xz(w, id, x, z);
    w.vox_chest_claim(&e, Some(BELL), chest, Prio::Need)
}

fn station_claim(w: &mut World, id: u64, p: [i32; 3], prio: Prio) -> Claim {
    let e = at_xz(w, id, 30.5, 0.5);
    w.place_ask(plaza_key(BELL), id, AnchorKey { kind: Kind::Station, at: p }, prio, 0, 0, Ask { near: Some((e.x, e.z)), heart: Some(BELL), ..Ask::default() })
}

#[test]
fn chest_meal_five_hungry_two_at_the_chest_three_queued_none_on_it() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let chest = [6, 61, 0];
    chest_with_bread(&mut w, chest);
    let ids = villagers(&mut w, 8, 14.5, 3.5);
    let claims: Vec<Claim> = ids.iter().map(|id| chest_claim(&mut w, *id, chest, 14.5, 3.5)).collect();
    let seats: Vec<[i32; 3]> = claims.iter().filter_map(|c| if let Claim::Seat { cell, .. } = c { Some(*cell) } else { None }).collect();
    let queue: Vec<[i32; 3]> = claims.iter().filter_map(|c| if let Claim::Queue { cell, .. } = c { Some(*cell) } else { None }).collect();
    let full = claims.iter().filter(|c| **c == Claim::Full).count();
    assert_eq!((seats.len(), queue.len(), full), (2, 3, 3), "two at the chest, three waiting, the others keep their day: {claims:?}");
    // the first two come first, in order; nobody is on the chest or beside it more than the two
    assert!(matches!(claims[0], Claim::Seat { .. }) && matches!(claims[1], Claim::Seat { .. }) && matches!(claims[2], Claim::Queue { n: 0, .. }));
    for s in &seats {
        assert_eq!(cheb(*s, chest), 1, "a seat is beside the chest: {s:?}");
        assert!(*s != chest);
    }
    for (i, q) in queue.iter().enumerate() {
        assert!(*q != chest && !seats.contains(q), "queue cell {q:?}");
        assert!((2..=3).contains(&cheb(*q, chest)), "queue cell {q:?} is nearby");
        assert!(queue[..i].iter().all(|o| cheb(*o, *q) >= 2), "queue cells are two apart: {queue:?}");
        // the queue is on the side of the bell
        assert!(q[0] < chest[0] + 2, "queue cell {q:?} is on the bell's side of the chest");
    }
    // the ones kept out are not on the chest either: no place of theirs at all
    for (id, c) in ids.iter().zip(&claims) {
        if *c == Claim::Full {
            assert!(w.place_of(*id).is_none());
        }
    }
}

#[test]
fn queue_head_takes_the_freed_seat() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let chest = [6, 61, 0];
    chest_with_bread(&mut w, chest);
    let ids = villagers(&mut w, 5, 14.5, 3.5);
    for id in &ids {
        chest_claim(&mut w, *id, chest, 14.5, 3.5);
    }
    // the first user is done: its goal stops and its seat is free; the head of the queue takes it at its refresh, the others move up one cell
    w.place_release(ids[0]);
    assert!(matches!(w.place_refresh(ids[2]), Some(Claim::Seat { .. })), "the head is promoted");
    assert!(matches!(w.place_refresh(ids[3]), Some(Claim::Queue { n: 0, .. })), "the second is the head now");
    assert!(matches!(w.place_refresh(ids[4]), Some(Claim::Queue { n: 1, .. })), "the third moved up");
    // the third waits behind the head: a seat coming free goes to the head first
    w.place_release(ids[1]);
    assert!(matches!(w.place_refresh(ids[4]), Some(Claim::Queue { .. })), "not before the head");
    assert!(matches!(w.place_refresh(ids[3]), Some(Claim::Seat { .. })));
    assert!(matches!(w.place_refresh(ids[4]), Some(Claim::Queue { n: 0, .. })), "both seats are taken again: the last one is the head now");
}

#[test]
fn queue_wait_gives_up_to_own_day() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let chest = [6, 61, 0];
    chest_with_bread(&mut w, chest);
    let ids = villagers(&mut w, 3, 14.5, 3.5);
    for id in &ids {
        chest_claim(&mut w, *id, chest, 14.5, 3.5);
    }
    assert!(matches!(w.place_of(ids[2]), Some((_, Claim::Queue { .. }))));
    w.time += QUEUE_WAIT + 1;
    // (the two at the chest stood there that long without a refresh: they ran out too)
    assert_eq!(chest_claim(&mut w, ids[2], chest, 14.5, 3.5), Claim::Full, "gave up");
    assert!(w.place_of(ids[2]).is_none());
    assert!(w.vox_unreach_mask(ids[2]) != 0, "the chest is left alone for a while");
    // and asking again at once is `Full` (no new wait in line behind the same chest)
    assert_eq!(chest_claim(&mut w, ids[2], chest, 14.5, 3.5), Claim::Full);
}

/// A station with one standable cell: the owner takes it from a visitor, a second visitor does not.
#[test]
fn station_owner_evicts_a_visitor() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let p = [30, 61, 0];
    put(&mut w, p[0], p[1], p[2], i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    // stone on every cell within two blocks but the one east of the station
    for dx in -2..=2 {
        for dz in -2..=2 {
            if (dx, dz) != (0, 0) && (dx, dz) != (1, 0) {
                put(&mut w, p[0] + dx, 61, p[2] + dz, 1, 0);
                put(&mut w, p[0] + dx, 62, p[2] + dz, 1, 0);
            }
        }
    }
    let ids = villagers(&mut w, 3, 40.5, 0.5);
    let visitor = station_claim(&mut w, ids[0], p, Prio::Social);
    assert!(matches!(visitor, Claim::Seat { cell, .. } if cell == [31, 61, 0]), "{visitor:?}");
    assert_eq!(station_claim(&mut w, ids[1], p, Prio::Social), Claim::Full, "equal priority never evicts: first come keeps it");
    let owner = station_claim(&mut w, ids[2], p, Prio::Owner);
    assert!(matches!(owner, Claim::Seat { cell, .. } if cell == [31, 61, 0]), "{owner:?}");
    assert!(w.place_of(ids[0]).is_none(), "the visitor lost its place");
    assert!(w.place_refresh(ids[0]).is_none(), "and finds out at its next refresh");
}

#[test]
fn stations_seat_everyone_on_a_cell_of_their_own_and_never_on_the_block() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let p = [30, 61, 0];
    put(&mut w, p[0], p[1], p[2], i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    let ids = villagers(&mut w, 30, 40.5, 0.5);
    let mut cells = std::collections::HashSet::new();
    let mut full = 0;
    for id in &ids {
        match station_claim(&mut w, *id, p, Prio::Social) {
            Claim::Seat { cell, .. } => {
                assert!(cell != p && cheb(cell, p) <= 2, "{cell:?}");
                assert!(cells.insert(cell), "two on {cell:?}");
            }
            Claim::Full => full += 1,
            c => panic!("{c:?}"),
        }
    }
    assert_eq!((cells.len(), full), (24, 6), "24 cells within two blocks, then full");
}

fn bed(w: &mut World, head: [i32; 3]) {
    // (facing +z: the head is one block to +z of the foot)
    put(w, head[0], head[1], head[2] - 1, 26, 0);
    put(w, head[0], head[1], head[2], 26, 8);
}

#[test]
fn five_kids_one_bed_two_at_the_foot() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let head = [30, 61, 30];
    bed(&mut w, head);
    let ids = villagers(&mut w, 5, 36.5, 30.5);
    let mut seats = Vec::new();
    for id in &ids {
        let e = at_xz(&w, *id, 36.5, 30.5);
        match w.place_ask(plaza_key(BELL), *id, AnchorKey { kind: Kind::BedFoot, at: head }, Prio::Social, 0, 0, Ask { near: Some((e.x, e.z)), ..Ask::default() }) {
            Claim::Seat { cell, .. } => seats.push(cell),
            Claim::Full => {}
            c => panic!("{c:?}"),
        }
    }
    assert_eq!(seats.len(), 2, "two at most: {seats:?}");
    for s in &seats {
        // the foot half is at z 29; the seats are around it, never on a bed block
        assert!(*s != head && *s != [30, 61, 29] && cheb(*s, [30, 61, 29]) <= 1, "{s:?}");
    }
    assert_ne!(seats[0], seats[1]);
}

#[test]
fn a_door_has_one_user_and_one_waiting_cell_never_the_doorway() {
    let mut w = flat(cfg0());
    bell(&mut w);
    // a doorway at (20, 61, 20) in a wall along z: the own cell inside is (20, 61, 22), the street is south (z 19 and less)
    for x in 17..=23 {
        put(&mut w, x, 61, 20, 4, 0);
        put(&mut w, x, 62, 20, 4, 0);
    }
    put(&mut w, 20, 61, 20, 0, 0);
    put(&mut w, 20, 62, 20, 0, 0);
    let inside = [20, 61, 22];
    let street = [20, 61, 19];
    let ids = villagers(&mut w, 3, 26.5, 22.5);
    let key = AnchorKey { kind: Kind::Door, at: inside };
    let ask = Ask { hint: Some(street), ..Ask::default() };
    let a = w.place_ask(plaza_key(BELL), ids[0], key, Prio::Social, 0, 0, ask);
    let b = w.place_ask(plaza_key(BELL), ids[1], key, Prio::Social, 0, 0, ask);
    let c = w.place_ask(plaza_key(BELL), ids[2], key, Prio::Social, 0, 0, ask);
    assert!(matches!(a, Claim::Seat { cell, .. } if cell == inside), "{a:?}");
    let Claim::Queue { cell, .. } = b else { panic!("{b:?}") };
    assert!(cell != inside && cell != [20, 61, 21] && cell != [20, 61, 20] && cheb(cell, inside) <= 2, "waiting cell {cell:?}");
    assert_eq!(c, Claim::Full, "the third goes on");
}

#[test]
fn a_ring_with_no_meeting_area_has_a_seat_each_then_full_and_never_the_bell() {
    let mut cfg = cfg0();
    cfg.parts.work = false;
    let mut w = flat(cfg);
    bell(&mut w);
    let ids = villagers(&mut w, 40, 20.5, 0.5);
    let mut cells = std::collections::HashSet::new();
    let mut full = 0;
    for id in &ids {
        let e = at_xz(&w, *id, 20.5, 0.5);
        match w.vox_ring_claim(&e, (0, 61, 0)) {
            Claim::Seat { cell, .. } => {
                assert!(cell != BELL && cell != [0, 62, 0] && cheb(cell, BELL) >= 2 && (cell[0] + cell[2]) & 1 == 0, "{cell:?}");
                assert!(cells.insert(cell), "two on {cell:?}");
            }
            Claim::Full => full += 1,
            c => panic!("{c:?}"),
        }
    }
    assert!(cells.len() >= 20 && full == 40 - cells.len(), "{} seats, {full} full", cells.len());
}

/// A beat that finds its place full is over: the goto answers `None` (the goal does not start), the beat is dead, the villager keeps its own schedule.
#[test]
fn a_beat_that_finds_its_door_taken_is_over_and_nobody_goes_to_the_same_cell() {
    let mut w = flat(cfg0());
    bell(&mut w);
    for x in 17..=23 {
        put(&mut w, x, 61, 20, 4, 0);
        put(&mut w, x, 62, 20, 4, 0);
    }
    put(&mut w, 20, 61, 20, 0, 0);
    put(&mut w, 20, 62, 20, 0, 0);
    let inside = [20, 61, 22];
    let ids = villagers(&mut w, 4, 26.5, 22.5);
    let mut got = Vec::new();
    for id in &ids {
        let cur = Cur { key: 5, pt: inside, kind: K_DOOR, aim: [20, 61, 19] };
        w.beat_set(*id, cur);
        let (e, v) = vox_and_base(&w, *id);
        let ax = ctx(&w, *id, v, 0);
        got.push(w.vox_beat_goto(&e, &ax, (inside[0], inside[1], inside[2])));
    }
    assert_eq!(got[0], Some((20, 61, 22)));
    assert!(got[1].is_some() && got[1] != got[0], "waits on its own cell: {got:?}");
    assert_eq!(&got[2..], &[None, None], "the others' beat is over");
    assert_eq!(w.beat_cur(ids[0], 5).map(|c| c.pt), Some(inside));
    assert_eq!(w.beat_cur(ids[2], 5).map(|c| c.pt), Some(DEAD));
    // a child waiting out the rain at the foot of a bed: two at most
    let head = [34, 61, 30];
    bed(&mut w, head);
    let kids = villagers(&mut w, 4, 40.5, 30.5);
    let mut got = Vec::new();
    for id in &kids {
        w.beat_set(*id, Cur { key: 6, pt: head, kind: K_SHELTER, aim: DEAD });
        let (e, v) = vox_and_base(&w, *id);
        let ax = ctx(&w, *id, v, -1);
        got.push(w.vox_beat_goto(&e, &ax, (head[0], head[1], head[2])));
    }
    assert_eq!(got.iter().filter(|g| g.is_some()).count(), 2, "{got:?}");
    for g in got.iter().flatten() {
        assert!(*g != (34, 61, 30) && *g != (34, 61, 29), "not on the bed: {g:?}");
    }
}

fn ctx(w: &World, id: u64, v: VoxVillager, age: i32) -> AnimalCtx {
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    let mut vil = m.vil.clone();
    vil.vox = Some(super::super::share(v));
    AnimalCtx { kind: MobKind::Villager, age, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

/// The meal at the bell's chest with a crowd: at no moment are more than two villagers standing at the chest, nobody stands on it, and the others wait on their own cells
/// nearby or are about their own day.
#[test]
fn a_meal_with_a_crowd_at_the_chest_never_piles_up_on_it() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let chest = [3, 61, 1];
    chest_with_bread(&mut w, chest);
    let ids: Vec<u64> = (0..12).map(|i| villager(&mut w, 2.5 + (i % 6) as f64 * 1.5, 9.5 + (i / 6) as f64 * 1.5, Prof::Unemployed)).collect();
    for id in &ids {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) {
            if let Some(v) = m.vil.vox.as_mut() {
                let v = std::sync::Arc::make_mut(v);
                v.bell = Some(BELL);
                v.inventory.clear();
            }
        }
    }
    let (mut max_at, mut at_chest_phase) = (0usize, 0usize);
    for t in 11100..11700 {
        run(&mut w, t, 1);
        let mut standing = 0;
        for id in &ids {
            let b = w.entity_map[id].base();
            let (dx, dz) = (b.x - (f64::from(chest[0]) + 0.5), b.z - (f64::from(chest[2]) + 0.5));
            let on = (b.x.floor() as i32, b.z.floor() as i32) == (chest[0], chest[2]);
            assert!(!on, "tick {t}: villager {id} stands on the chest");
            let nav_done = matches!(&w.entity_map[id], Entity::PathMob(m) if m.nav.is_done());
            if nav_done && super::big_tests::phase(&w, *id) == PHASE_CHEST && dx * dx + dz * dz <= 1.8 * 1.8 {
                standing += 1;
            }
        }
        max_at = max_at.max(standing);
        at_chest_phase = at_chest_phase.max(ids.iter().filter(|id| super::big_tests::phase(&w, **id) == PHASE_CHEST).count());
    }
    assert!(max_at <= 2, "{max_at} standing at the chest at once");
    assert!(at_chest_phase >= 3, "the hungry walk to the chest: {at_chest_phase} at most at once");
    let _ = PHASE_NONE;
}
