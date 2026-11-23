//! VOX AI-5 tests (`stand.rs`, M6 of the AI report): stand cells (a crowd at the bell, the sides of a station, claims that expire) and giving way (two
//! villagers in one doorway, a walker and a villager standing in its way), with no to-and-fro.

use super::schedule::{PHASE_GATHER, PHASE_WORK};
use super::places::{AnchorKey, Ask, Claim, Kind, Prio, TTL};
use super::stand::{beside_order, ring_order, RING_MAX2, RING_MIN};
use super::walk_tests::{at, flat, put, run, spawn};
use super::*;
use crate::entity::Goal;
use mc_backports::ids;
use std::collections::HashSet;

/// Day 1: day 0 is a full moon, which moves everybody's clock.
const DAY1: i64 = 24_000;

/// No meeting area, no beats, no day shift: the plain schedule (the gathering walks to the bell, the work to the station).
fn cfg_plain() -> VoxConfig {
    let mut c = VoxConfig { schedule_offset: 0, ..Default::default() };
    c.parts.work = false;
    c.parts.village_life = false;
    c
}

fn bell_world() -> World {
    let mut w = flat(cfg_plain());
    put(&mut w, 0, 62, 0, 1, 0);
    put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
    w
}

fn gatherer(w: &mut World, x: f64, z: f64) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.bell = Some([0, 61, 0]);
    spawn(w, x, z, v)
}

fn worker(w: &mut World, prof: Prof, job: [i32; 3], x: f64, z: f64) -> u64 {
    put(w, job[0], job[1], job[2], i32::from(prof.workstation().expect("a workstation")), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = prof;
    v.level = 1;
    v.locked = true;
    v.job = Some(job);
    spawn(w, x, z, v)
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

fn nav_done(w: &World, id: u64) -> bool {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.nav.is_done(),
        _ => true,
    }
}

/// Direction changes of a sampled coordinate (steps under 0.3 blocks are standing still, not a turn).
fn reversals(xs: &[f64]) -> usize {
    let mut last = 0.0f64;
    let mut n = 0;
    for p in xs.windows(2) {
        let d = p[1] - p[0];
        if d.abs() < 0.3 {
            continue;
        }
        if last != 0.0 && d.signum() != last.signum() {
            n += 1;
        }
        last = d;
    }
    n
}

/// A villager's base for the claim calls (its place in the world stays: a hold of a villager that is not in the world is free).
fn base_of(w: &World, id: u64) -> EntityBase {
    let b = w.entity_map[&id].base();
    let mut e = EntityBase::new();
    e.id = b.id;
    e.uuid = b.uuid;
    e.x = b.x;
    e.y = b.y;
    e.z = b.z;
    e
}

/// The station claim of the schedule's goto: nearest cell beside the block first.
fn station(w: &mut World, id: u64, p: [i32; 3]) -> Claim {
    let e = base_of(w, id);
    w.place_ask(i32::MIN, id, AnchorKey { kind: Kind::Station, at: p }, Prio::Social, 0, 0, Ask { near: Some((e.x, e.z)), ..Ask::default() })
}

fn cell_of(c: Claim) -> (i32, i32, i32) {
    match c {
        Claim::Seat { cell, .. } | Claim::Queue { cell, .. } => (cell[0], cell[1], cell[2]),
        c => panic!("{c:?}"),
    }
}

// ---- the claim rules -------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_ring_has_room_for_twenty_even_cells_within_the_gathering_reach() {
    let order = ring_order((0, 61, 0), 12.5, 0.5);
    let even: Vec<_> = order.iter().filter(|c| (c.1 + c.2) & 1 == 0).collect();
    assert!(even.len() >= 20, "{}", even.len());
    for (_, dx, dz) in &order {
        assert!(dx.abs().max(dz.abs()) >= RING_MIN, "({dx}, {dz}) is beside the bell");
        // (the cell's middle within 4.5 blocks: with one block of height the gathering's reach of 5 holds)
        assert!(dx * dx + dz * dz <= RING_MAX2, "({dx}, {dz})");
    }
    // the first cells are even and on the walker's side (east)
    assert!(order[..8].iter().all(|c| (c.1 + c.2) & 1 == 0), "{:?}", &order[..8]);
    assert!(order[0].1 > 0, "{:?}", order[0]);
}

#[test]
fn six_villagers_at_one_station_take_the_four_sides_then_the_diagonals() {
    let mut w = flat(cfg_plain());
    put(&mut w, 0, 61, 0, i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    let ids: Vec<_> = (0..6).map(|i| spawn(&mut w, 10.5, 0.5 + f64::from(i) * 0.1, VoxVillager::fresh(0))).collect();
    w.time = 100;
    let got: Vec<_> = ids.iter().map(|id| cell_of(station(&mut w, *id, [0, 61, 0]))).collect();
    let set: HashSet<_> = got.iter().copied().collect();
    assert_eq!(set.len(), 6, "distinct: {got:?}");
    assert_eq!(got[0], (1, 61, 0), "the side nearest the walker first");
    let sides: HashSet<_> = got[..4].iter().copied().collect();
    assert_eq!(sides, HashSet::from([(1, 61, 0), (-1, 61, 0), (0, 61, 1), (0, 61, -1)]), "{got:?}");
    assert!(got[4..].iter().all(|c| c.0.abs() == 1 && c.2.abs() == 1), "then the diagonals: {got:?}");
    // the same villager asking again keeps its own cell
    assert_eq!(w.place_of(ids[0]).map(|(_, c)| cell_of(c)), Some((1, 61, 0)));
    assert_eq!(cell_of(station(&mut w, ids[0], [0, 61, 0])), (1, 61, 0));
}

#[test]
fn a_claim_not_refreshed_goes_stale_and_a_release_frees_it_at_once() {
    let mut w = flat(cfg_plain());
    put(&mut w, 0, 61, 0, i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    let a = spawn(&mut w, 10.5, 0.5, VoxVillager::fresh(0));
    let b = spawn(&mut w, 10.5, 0.5, VoxVillager::fresh(0));
    w.time = 100;
    assert_eq!(cell_of(station(&mut w, a, [0, 61, 0])), (1, 61, 0));
    assert_ne!(cell_of(station(&mut w, b, [0, 61, 0])), (1, 61, 0), "taken");
    w.place_release(b);
    // a refresh keeps it past the time to live
    w.time = 100 + TTL - 10;
    assert!(w.place_refresh(a).is_some());
    w.time = 100 + TTL + 20;
    assert_ne!(cell_of(station(&mut w, b, [0, 61, 0])), (1, 61, 0), "refreshed: still a's");
    w.place_release(b);
    // not refreshed: free for the next one
    w.time = 100 + 2 * TTL + 30;
    assert_eq!(cell_of(station(&mut w, b, [0, 61, 0])), (1, 61, 0), "stale: b takes it");
    assert_eq!(w.place_of(a), None);
    w.place_release(b);
    assert!(w.place_cell_free(a, [1, 61, 0]), "released");
}

#[test]
fn beside_order_is_sides_then_diagonals_then_two_out() {
    let o = beside_order((0, 61, 0), -10.5, 0.5);
    assert_eq!(o.len(), 24);
    assert_eq!(o[0], (-1, 0), "the side towards the walker");
    assert!(o[..4].iter().all(|c| c.0 == 0 || c.1 == 0));
    assert!(o[4..8].iter().all(|c| c.0.abs() == 1 && c.1.abs() == 1));
    assert!(o[8..].iter().all(|c| c.0.abs().max(c.1.abs()) == 2));
}

// ---- in the world ------------------------------------------------------------------------------------------------------------------------------------------------

/// The report's F8: twenty villagers walking to the bell for the gathering each end on a cell of their own (the old walk put them all on the bell's first
/// side and the random loiter piled them up).
#[test]
fn twenty_villagers_gathering_at_the_bell_stand_on_distinct_cells() {
    let mut w = bell_world();
    let mut vs = Vec::new();
    for i in 0..20 {
        let a = f64::from(i) * std::f64::consts::TAU / 20.0;
        vs.push(gatherer(&mut w, 0.5 + 12.0 * a.cos(), 0.5 + 12.0 * a.sin()));
    }
    run(&mut w, DAY1 + 9000, 700);
    // (the crowd takes its time to settle: the last ones step in as the first ones are standing)
    let mut t = DAY1 + 9700;
    while vs.iter().filter(|&&id| nav_done(&w, id)).count() < 16 && t < DAY1 + 10100 {
        run(&mut w, t, 100);
        t += 100;
    }
    let mut claims = HashSet::new();
    for &id in &vs {
        assert_eq!(phase(&w, id), PHASE_GATHER, "{id} gathers");
        let (k, c) = w.place_of(id).expect("a stand cell");
        assert_eq!(k.kind, Kind::Ring);
        let c = cell_of(c);
        assert!(c.0.abs().max(c.2.abs()) >= RING_MIN && c.0 * c.0 + c.2 * c.2 <= RING_MAX2, "{c:?} is on the ring");
        assert!(claims.insert(c), "two villagers hold {c:?}");
    }
    let (mut cells, mut standing, mut home) = (HashSet::new(), 0, 0);
    for &id in &vs {
        if !nav_done(&w, id) {
            // (a step inside the crowd)
            continue;
        }
        standing += 1;
        let p = at(&w, id);
        let c = (floor_d(p.0), floor_d(p.2));
        assert!(cells.insert(c), "two villagers stand in {c:?}");
        let own = cell_of(w.place_of(id).expect("a cell").1);
        home += i32::from((own.0, own.2) == c);
    }
    assert!(standing >= 16, "{standing} of 20 standing");
    assert!(home >= 16, "{home} of {standing} on their own cell");
    // nobody inside another's cell
    for (i, &a) in vs.iter().enumerate() {
        for &b in &vs[i + 1..] {
            let (pa, pb) = (at(&w, a), at(&w, b));
            let d = ((pa.0 - pb.0).powi(2) + (pa.2 - pb.2).powi(2)).sqrt();
            if nav_done(&w, a) && nav_done(&w, b) {
                assert!(d >= 0.7, "{a} and {b} are {d} apart");
            }
        }
    }
}

/// Two workers through one doorway in opposite directions: the lower uuid hash goes on, the higher steps off and waits; both are through in time and stand
/// still at their places afterwards (no to-and-fro).
#[test]
fn a_doorway_with_two_villagers_resolves_and_nobody_goes_to_and_fro() {
    let mut w = flat(cfg_plain());
    // a stone wall along x = 0 with a doorway two blocks high at z = 0
    for z in -8..=8 {
        for y in 61..=63 {
            if !(z == 0 && y < 63) {
                put(&mut w, 0, y, z, 1, 0);
            }
        }
    }
    let a = worker(&mut w, Prof::Librarian, [8, 61, 0], -5.5, 0.5);
    let b = worker(&mut w, Prof::Armorer, [-8, 61, 0], 5.5, 0.5);
    let start = DAY1 + 2500;
    let (mut xa, mut xb) = (Vec::new(), Vec::new());
    let mut through = None;
    let mut last = Vec::new();
    for t in 0..700 {
        run(&mut w, start + t, 1);
        let (pa, pb) = (at(&w, a), at(&w, b));
        if t % 10 == 0 {
            xa.push(pa.0);
            xb.push(pb.0);
        }
        if through.is_none() && pa.0 > 4.0 && pb.0 < -4.0 {
            through = Some(t);
        }
        if t >= 500 {
            last.push((pa, pb));
        }
    }
    let through = through.unwrap_or_else(|| panic!("not both through: a {:?} b {:?}", at(&w, a), at(&w, b)));
    assert!(through <= 400, "both through after {through} ticks");
    assert_eq!(phase(&w, a), PHASE_WORK);
    assert_eq!(phase(&w, b), PHASE_WORK);
    // one step back and on again at most twice each
    assert!(reversals(&xa) <= 4, "a: {xa:?}");
    assert!(reversals(&xb) <= 4, "b: {xb:?}");
    // the last 200 ticks: both still at their places
    let (fa, fb) = *last.last().expect("samples");
    for (pa, pb) in &last {
        assert!((pa.0 - fa.0).abs() + (pa.2 - fa.2).abs() < 0.5, "a moved: {pa:?} -> {fa:?}");
        assert!((pb.0 - fb.0).abs() + (pb.2 - fb.2).abs() < 0.5, "b moved: {pb:?} -> {fb:?}");
    }
    assert!(fa.0 > 6.0 && fb.0 < -6.0, "at their stations: {fa:?} {fb:?}");
}

/// A walker whose way leads through a worker standing at its station: the worker steps aside (or the walker around it), the walker gets by, and the worker
/// is back on its cell and stays there.
#[test]
fn a_standing_villager_gives_way_and_steps_back() {
    let mut w = flat(cfg_plain());
    // the stander's cell: (0, 61, 2), beside its kiln at (0, 61, 3)
    let s = worker(&mut w, Prof::Armorer, [0, 61, 3], 0.5, 2.5);
    let v = worker(&mut w, Prof::Librarian, [7, 61, 2], -6.5, 2.5);
    let start = DAY1 + 2500;
    let mut arrived = None;
    let (mut away, mut was_away, mut far) = (0, false, 0.0f64);
    let mut last = Vec::new();
    for t in 0..500 {
        run(&mut w, start + t, 1);
        let (ps, pv) = (at(&w, s), at(&w, v));
        let d = ((ps.0 - 0.5).powi(2) + (ps.2 - 2.5).powi(2)).sqrt();
        far = far.max(d);
        if d > 0.8 && !was_away {
            away += 1;
        }
        was_away = d > 0.8 || (was_away && d > 0.5);
        if arrived.is_none() && pv.0 > 5.5 {
            arrived = Some(t);
        }
        if t >= 300 {
            last.push(ps);
        }
    }
    let arrived = arrived.unwrap_or_else(|| panic!("the walker never got by: {:?}", at(&w, v)));
    assert!(arrived <= 250, "got by after {arrived} ticks");
    assert!(far <= 3.0, "the stander went {far} blocks off");
    assert!(away <= 2, "the stander stepped aside {away} times");
    for p in &last {
        assert!(((p.0 - 0.5).powi(2) + (p.2 - 2.5).powi(2)).sqrt() <= 0.5, "the stander is not back on its cell: {p:?}");
    }
    assert_eq!(phase(&w, s), PHASE_WORK);
}
