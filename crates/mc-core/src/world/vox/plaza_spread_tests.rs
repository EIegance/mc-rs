//! VOX-BELL-SPREAD (playtest 0719 V7) tests: a crowd at a bell between houses stands on its own seats (2 blocks apart, open sky, reachable), a full area keeps the rest at
//! their own schedule, an open bell gets a crowd all round it.

use super::super::schedule::{PHASE_GATHER, PHASE_NONE};
use super::super::walk_tests::{at, flat, put, run};
use super::big_tests::{bell, cfg0, villager};
use super::*;

/// Solid blocks of one house box (x0..=x1, z0..=z1, y 61..=65), hollow inside when `hollow` (roof at y 65), with an open doorway (no door) when given.
pub(super) fn house(w: &mut World, x0: i32, x1: i32, z0: i32, z1: i32, hollow: bool, doorway: Option<(i32, i32)>) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in 61..=65 {
                let wall = x == x0 || x == x1 || z == z0 || z == z1 || y == 65;
                if !hollow || wall {
                    put(w, x, y, z, 4, 0);
                }
            }
        }
    }
    if let Some((dx, dz)) = doorway {
        for y in 61..=62 {
            put(w, dx, y, dz, 0, 0);
        }
    }
}

/// The bell on a 3-wide lane (z -1..=1) between two rows of houses along x (-14..=14); the house at x -8..=-3 south of the lane is hollow with an open doorway.
pub(super) fn lane_world(n: usize) -> (World, Vec<u64>) {
    let mut w = flat(cfg0());
    bell(&mut w);
    house(&mut w, -15, -11, 2, 8, false, None);
    house(&mut w, -8, -4, 2, 8, true, Some((-6, 2)));
    house(&mut w, -1, 4, 2, 8, false, None);
    house(&mut w, 7, 12, 2, 8, false, None);
    house(&mut w, -14, -10, -8, -2, false, None);
    house(&mut w, -7, -3, -8, -2, false, None);
    house(&mut w, 0, 5, -8, -2, false, None);
    house(&mut w, 8, 13, -8, -2, false, None);
    let ids = (0..n).map(|i| villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5 + (i / 30) as f64 * 2.0, Prof::Unemployed)).collect();
    (w, ids)
}

pub(super) fn vox_and_base(w: &World, id: u64) -> (EntityBase, VoxVillager) {
    let b = w.entity_map[&id].base();
    let mut e = EntityBase::new();
    e.id = b.id;
    e.uuid = b.uuid;
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!("a mob") };
    (e, (**m.vil.vox.as_ref().expect("a VOX villager")).clone())
}

/// The gather pick of every villager at the gather hour.
pub(super) fn picks(w: &mut World, ids: &[u64]) -> Vec<(u8, (i32, i32, i32))> {
    w.time = 9300;
    w.day_time = 9300;
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    ids.iter()
        .map(|id| {
            let (e, v) = vox_and_base(w, *id);
            w.vox_plaza_gather(&cfg, &e, &v).expect("an area")
        })
        .collect()
}

pub(super) fn spaced(cells: &[(i32, i32, i32)]) {
    for (i, a) in cells.iter().enumerate() {
        for b in &cells[..i] {
            let d = (f64::from(a.0 - b.0).powi(2) + f64::from(a.2 - b.2).powi(2)).sqrt();
            assert!(d >= 1.5, "{a:?} and {b:?} are {d:.2} blocks apart");
        }
    }
}

#[test]
fn bellspread_a_crowd_in_a_lane_between_houses_stands_on_own_seats_in_the_open() {
    let (mut w, ids) = lane_world(20);
    let r = picks(&mut w, &ids);
    let cells: Vec<_> = r.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    assert_eq!(cells.len(), 20, "the area grows along the lane until every villager has a seat: {r:?}");
    spaced(&cells);
    for c in &cells {
        // none inside the hollow house (x -7..=-4, z 3..=7), none under any roof
        assert!(!((-7..=-5).contains(&c.0) && (3..=7).contains(&c.2)), "{c:?} is inside a house");
        assert!((0..=9).all(|d| w.get_block(c.0, c.1 + 2 + d, c.2) != 4), "{c:?} is under a roof");
        assert!(c.0.pow(2) + c.2.pow(2) >= 4, "{c:?} beside the bell");
    }
    let plaza = w.vox.as_ref().unwrap().rt.plazas.values().next().unwrap();
    assert!(cells.iter().all(|c| plaza.area.contains(&[c.0, c.1, c.2])), "every seat is a cell the flood reached from the bell");
}

#[test]
fn bellspread_a_full_area_sends_the_rest_to_their_own_schedule() {
    // a closed lane (walled in at x -4 and 4): 3 x 7 cells, far fewer seats than villagers
    let mut w = flat(cfg0());
    bell(&mut w);
    house(&mut w, -14, 14, 2, 8, false, None);
    house(&mut w, -14, 14, -8, -2, false, None);
    house(&mut w, 4, 6, -1, 1, false, None);
    house(&mut w, -6, -4, -1, 1, false, None);
    let ids: Vec<u64> = (0..20).map(|i| villager(&mut w, -22.5 + i as f64 * 1.5, 18.5, Prof::Unemployed)).collect();
    let r = picks(&mut w, &ids);
    let seated: Vec<_> = r.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    let home = r.iter().filter(|p| p.0 == PHASE_NONE).count();
    assert_eq!(seated.len() + home, 20);
    assert!(home >= 10, "{} seated, {home} stay at their own place", seated.len());
    spaced(&seated);
    // and the schedule gives those villagers their own pick, not the walk to the bell
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let id = ids[r.iter().position(|p| p.0 == PHASE_NONE).unwrap()];
    let (e, v) = vox_and_base(&w, id);
    let none = (PHASE_NONE, (1, 2, 3));
    assert_eq!(w.vox_meet_pick(&cfg, &e, &v, PHASE_GATHER, (0, 61, 0), 0, none), none);
}

#[test]
fn bellspread_an_open_bell_gets_its_crowd_all_round_it() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let ids: Vec<u64> = (0..20).map(|i| villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5, Prof::Unemployed)).collect();
    let r = picks(&mut w, &ids);
    let cells: Vec<_> = r.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    assert_eq!(cells.len(), 20);
    spaced(&cells);
    assert!(cells.iter().all(|c| c.0.pow(2) + c.2.pow(2) >= 4));
    let quads: std::collections::HashSet<_> = cells.iter().map(|c| (c.0 >= 0, c.2 >= 0)).collect();
    assert!(quads.len() >= 3, "the crowd stands round the bell: {quads:?} {cells:?}");
}

/// The lane crowd on the clock: after the gather hour every villager that stands on its seat stands 1.5 blocks and more from every other, nobody in the house.
#[test]
fn bellspread_the_crowd_walks_to_its_seats_and_stands_spread_out() {
    let (mut w, ids) = lane_world(20);
    run(&mut w, 9000, 2600);
    let mut pos = Vec::new();
    for id in &ids {
        let a = at(&w, *id);
        let goal = if let Some((_, Claim::Seat { cell, .. })) = w.place_of(*id) { Some((cell[0], cell[1], cell[2])) } else { None };
        if let Some(g) = goal {
            if (a.0 - f64::from(g.0) - 0.5).hypot(a.2 - f64::from(g.2) - 0.5) < 1.05 {
                pos.push((a.0, a.2));
            }
            assert!(!((-7.0..=-4.5).contains(&a.0) && (3.0..=7.0).contains(&a.2)), "a villager stands in the house: {a:?}");
        }
    }
    assert!(pos.len() >= 10, "{} of 20 stand on their seats", pos.len());
    // the seats themselves are 2 blocks apart (a walker stops within a block of its seat's middle)
    let seats: Vec<_> = ids.iter().filter_map(|id| if let Some((_, Claim::Seat { cell, .. })) = w.place_of(*id) { Some((cell[0], cell[1], cell[2])) } else { None }).collect();
    assert_eq!(seats.len(), 20);
    spaced(&seats);
}

/// How the bell is placed: the bell block's y, and the blocks round it. The ground is y 60, standing is y 61.
#[derive(Clone, Copy, Debug)]
pub(super) enum Placing {
    /// Hung from a beam one block above it, on a post beside it (the user's village: villagers walk under it), the bell 2, 3 or 4 blocks above the standing cells.
    Hung(i32),
    /// On top of a block or a post (the bell at head height or above its standing cells).
    OnPost(i32),
    /// On the wall of a house (the bell beside a wall, 1 and 2 blocks up).
    OnWall(i32),
    /// At feet level, as the old tests (the bell and a cap above it).
    Feet,
}

pub(super) const PLACINGS: [Placing; 9] = [
    Placing::Hung(63),
    Placing::Hung(64),
    Placing::Hung(65),
    Placing::OnPost(62),
    Placing::OnPost(64),
    Placing::OnWall(62),
    Placing::OnWall(63),
    Placing::Feet,
    Placing::Hung(62),
];

/// Puts the bell of `p` at x 0, z 0 and returns its y.
pub(super) fn place_bell(w: &mut World, p: Placing) -> i32 {
    let bell_id = mc_backports::ids::BELL as i32;
    match p {
        Placing::Hung(y) => {
            // (the post at x 1, the beam over the bell)
            for py in 61..=y + 1 {
                put(w, 1, py, 0, 85, 0);
            }
            put(w, 0, y + 1, 0, 5, 0);
            put(w, 0, y, 0, bell_id, 1);
            y
        }
        Placing::OnPost(y) => {
            for py in 61..y {
                put(w, 0, py, 0, 85, 0);
            }
            put(w, 0, y, 0, bell_id, 1);
            y
        }
        Placing::OnWall(y) => {
            for py in 61..=66 {
                put(w, 1, py, 0, 4, 0);
            }
            put(w, 0, y, 0, bell_id, 1);
            y
        }
        Placing::Feet => {
            put(w, 0, 61, 0, bell_id, 1);
            put(w, 0, 62, 0, 1, 0);
            61
        }
    }
}

/// `n` villagers of the bell at `(0, by, 0)`.
pub(super) fn crowd(w: &mut World, by: i32, n: usize) -> Vec<u64> {
    (0..n)
        .map(|i| {
            let id = villager(w, -22.5 + (i % 30) as f64 * 1.5, 18.5, Prof::Unemployed);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                if let Some(v) = m.vil.vox.as_mut() {
                    std::sync::Arc::make_mut(v).bell = Some([0, by, 0]);
                }
            }
            id
        })
        .collect()
}

/// The seats of a crowd at a bell placed `p`, in the open ground and in the lane between houses: 20 seats, 2 blocks apart, all on the ground, none under or beside
/// the bell block, none in a house, and the villagers' own ring (`vox_ring_claim` round the floor) never the bell block.
fn placing_seats(p: Placing, lane: bool) {
    let mut w = flat(cfg0());
    if lane {
        // (the user's village: the bell on its post at the middle of a gravel lane between two rows of houses)
        house(&mut w, -15, -11, 2, 8, false, None);
        house(&mut w, -8, -4, 2, 8, true, Some((-6, 2)));
        house(&mut w, -1, 4, 2, 8, false, None);
        house(&mut w, 7, 12, 2, 8, false, None);
        house(&mut w, -14, -10, -8, -2, false, None);
        house(&mut w, -7, -3, -8, -2, false, None);
        house(&mut w, 0, 5, -8, -2, false, None);
        house(&mut w, 8, 13, -8, -2, false, None);
    } else {
        house(&mut w, 4, 10, -3, 3, false, None);
    }
    let by = place_bell(&mut w, p);
    let ids = crowd(&mut w, by, 20);
    let r = picks(&mut w, &ids);
    let cells: Vec<_> = r.iter().filter(|x| x.0 == PHASE_PLAZA).map(|x| x.1).collect();
    assert_eq!(cells.len(), 20, "{p:?} lane {lane}: {r:?}");
    spaced(&cells);
    for c in &cells {
        assert_eq!(c.1, 61, "{p:?} lane {lane}: {c:?} is not on the ground");
        assert!(c.0.pow(2) + c.2.pow(2) >= 4, "{p:?} lane {lane}: {c:?} is under or beside the bell");
        assert!(!((-7..=-5).contains(&c.0) && (3..=7).contains(&c.2)) || !lane, "{c:?} is inside a house");
    }
    let mut seen = std::collections::HashSet::new();
    for id in ids.iter().take(8) {
        let (mut e, _) = vox_and_base(&w, *id);
        e.x = 5.5;
        e.z = 0.5;
        // (the ring round the bell for a village with no area: a seat each, never the bell block)
        let c = match w.vox_ring_claim(&e, (0, by, 0)) {
            super::super::places::Claim::Seat { cell, .. } => (cell[0], cell[1], cell[2]),
            c => panic!("{p:?} lane {lane}: {c:?}"),
        };
        assert!(c != (0, by, 0) && c.1 <= 62 && seen.insert(c), "{p:?} lane {lane}: ring cell {c:?}");
    }
}

#[test]
fn bellspread_a_bell_hung_on_a_post_in_a_lane_between_houses_gets_its_crowd_on_the_ground() {
    // the user's village first: the hung bell (2 blocks over the ground) beside houses
    placing_seats(Placing::Hung(63), true);
    for p in PLACINGS {
        placing_seats(p, true);
    }
}

#[test]
fn bellspread_every_way_of_placing_the_bell_gets_a_crowd_round_its_floor() {
    for p in PLACINGS {
        placing_seats(p, false);
    }
}

#[test]
fn bellspread_the_floor_of_every_placing_is_on_the_ground_near_the_bell() {
    for p in PLACINGS {
        let mut w = flat(cfg0());
        let by = place_bell(&mut w, p);
        let f = w.vox_bell_floor((0, by, 0));
        assert!(f.1 == 61 || f == (0, by, 0), "{p:?}: {f:?}");
        // never the bell block unless the bell has standable ground beside it (the old walk is then fine)
        assert!(f != (0, by, 0) || w.vox_approach((0, by, 0)) != (0, by, 0), "{p:?}: {f:?}");
    }
}
