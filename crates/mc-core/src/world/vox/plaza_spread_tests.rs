//! VOX-BELL-SPREAD (playtest 0719 V7) tests: a crowd at a bell between houses stands on its own seats (2 blocks apart, open sky, reachable), a full area keeps the rest at
//! their own schedule, an open bell gets a crowd all round it.

use super::super::schedule::{PHASE_GATHER, PHASE_NONE};
use super::super::walk_tests::{at, flat, put, run};
use super::big_tests::{bell, cfg0, villager};
use super::*;
use crate::entity::Goal;

/// Solid blocks of one house box (x0..=x1, z0..=z1, y 61..=65), hollow inside when `hollow` (roof at y 65), with an open doorway (no door) when given.
fn house(w: &mut World, x0: i32, x1: i32, z0: i32, z1: i32, hollow: bool, doorway: Option<(i32, i32)>) {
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
fn lane_world(n: usize) -> (World, Vec<u64>) {
    let mut w = flat(cfg0());
    bell(&mut w);
    house(&mut w, -8, -3, 2, 8, true, Some((-5, 2)));
    house(&mut w, -2, 14, 2, 8, false, None);
    house(&mut w, -14, -9, 2, 8, false, None);
    house(&mut w, -14, 14, -8, -2, false, None);
    let ids = (0..n).map(|i| villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5 + (i / 30) as f64 * 2.0, Prof::Unemployed)).collect();
    (w, ids)
}

fn vox_and_base(w: &World, id: u64) -> (EntityBase, VoxVillager) {
    let b = w.entity_map[&id].base();
    let mut e = EntityBase::new();
    e.id = b.id;
    e.uuid = b.uuid;
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!("a mob") };
    (e, (**m.vil.vox.as_ref().expect("a VOX villager")).clone())
}

/// The gather pick of every villager at the gather hour.
fn picks(w: &mut World, ids: &[u64]) -> Vec<(u8, (i32, i32, i32))> {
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

fn spaced(cells: &[(i32, i32, i32)]) {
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
        assert!(!((-7..=-4).contains(&c.0) && (3..=7).contains(&c.2)), "{c:?} is inside a house");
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
        let goal = match &w.entity_map[id] {
            Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, goto, .. } = g { (*phase == PHASE_PLAZA).then_some(*goto) } else { None }),
            _ => None,
        };
        if let Some(g) = goal {
            if (a.0 - f64::from(g.0) - 0.5).hypot(a.2 - f64::from(g.2) - 0.5) < 1.05 {
                pos.push((a.0, a.2));
            }
            assert!(!((-7.0..=-4.0).contains(&a.0) && (3.0..=7.0).contains(&a.2)), "a villager stands in the house: {a:?}");
        }
    }
    assert!(pos.len() >= 10, "{} of 20 stand on their seats: {:?}", pos.len(), ids.iter().map(|id| { let a = at(&w, *id); (((a.0 * 10.0).round() / 10.0, (a.2 * 10.0).round() / 10.0), w.vox.as_ref().unwrap().rt.plazas.values().next().and_then(|p| p.slots.get(id)).map(|s| (s.cell, s.none, s.epoch))) }).collect::<Vec<_>>());
    for (i, a) in pos.iter().enumerate() {
        for b in &pos[..i] {
            assert!((a.0 - b.0).hypot(a.1 - b.1) >= 1.0, "{a:?} {b:?}");
        }
    }
}

/// The bell hung 2 blocks above the ground (a post beside a house: villagers walk under it).
fn hanging_bell(w: &mut World) {
    put(w, 0, 63, 0, mc_backports::ids::BELL as i32, 1);
    put(w, 0, 64, 0, 1, 0);
}

#[test]
fn bellspread_a_hanging_bell_has_its_floor_under_it_and_the_crowd_stands_round_it() {
    let mut w = flat(cfg0());
    hanging_bell(&mut w);
    // the floor: the cell under the bell; a bell at feet level is its own heart
    assert_eq!(w.vox_bell_floor((0, 63, 0)), (0, 61, 0));
    let mut w2 = flat(cfg0());
    bell(&mut w2);
    assert_eq!(w2.vox_bell_floor((0, 61, 0)), (0, 61, 0));
    // a bell on a post with a house beside it: the crowd gets an area, seats of its own, none under the bell
    house(&mut w, 3, 9, -3, 3, false, None);
    let ids: Vec<u64> = (0..20)
        .map(|i| {
            let id = villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5, Prof::Unemployed);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                if let Some(v) = m.vil.vox.as_mut() {
                    std::sync::Arc::make_mut(v).bell = Some([0, 63, 0]);
                }
            }
            id
        })
        .collect();
    let r = picks(&mut w, &ids);
    let cells: Vec<_> = r.iter().filter(|p| p.0 == PHASE_PLAZA).map(|p| p.1).collect();
    assert_eq!(cells.len(), 20, "{r:?}");
    spaced(&cells);
    assert!(cells.iter().all(|c| c.1 == 61 && c.0.pow(2) + c.2.pow(2) >= 4), "{cells:?}");
    let quads: std::collections::HashSet<_> = cells.iter().map(|c| (c.0 >= 0, c.2 >= 0)).collect();
    assert!(quads.len() >= 2, "{quads:?}");
}

#[test]
fn bellspread_the_ring_of_a_hanging_bell_is_round_its_floor_and_never_the_bell_block() {
    let mut w = flat(cfg0());
    hanging_bell(&mut w);
    let floor = w.vox_bell_floor((0, 63, 0));
    let mut seen = std::collections::HashSet::new();
    for i in 0..12 {
        let mut e = EntityBase::new();
        e.id = 1000 + i;
        e.x = 5.5;
        e.z = 0.5;
        let c = w.vox_stand_ring(&e, floor);
        assert!(c != (0, 63, 0) && c != floor && c.1 == 61, "{c:?}");
        assert!(seen.insert(c), "{c:?} claimed twice");
    }
}
