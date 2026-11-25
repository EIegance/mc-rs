//! VOX-PLACES-FIX tests (post-land review `review-places-1124`, R1-R6): the hurt eat at home, a food role never hops between two stall queues, the stall's and the chest's
//! waiting cells keep off the bell, a pick that another goal overrides takes no seat, one stuck walker does not make the others give a target up, and a blocked seat costs
//! that seat only.

use super::super::places::{AnchorKey, Ask, Claim, Kind, Prio, QUEUE_WAIT};
use super::super::schedule::{PHASE_NONE, PHASE_PLAZA, PHASE_WORK};
use super::super::walk::unreach;
use super::super::walk_tests::{at, bed, flat, put, run, spawn, vox_of, with_bed};
use super::big_tests::{bell, cfg0, phase, villager};
use super::spread_tests::{place_bell, vox_and_base, PLACINGS};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::flag;

const BELL: [i32; 3] = [0, 61, 0];

fn player(w: &mut World) {
    let mut p = w.new_server_player("fix", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 0.5, 61.0, 14.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((0.5, 61.0, 14.5));
}

/// A bell in the open, its village record and `n` villagers of `prof` at `pos(i)`.
fn town(n: usize, prof: Prof, pos: impl Fn(usize) -> (f64, f64)) -> (World, Vec<u64>) {
    let mut w = flat(cfg0());
    bell(&mut w);
    let mut vil = crate::village::Village::new();
    vil.center = (0, 61, 0);
    vil.radius = 40;
    w.villages.arena.push(vil);
    w.villages.list.push(0);
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
    player(&mut w);
    let ids = (0..n)
        .map(|i| {
            let (x, z) = pos(i);
            let id = villager(&mut w, x, z, prof);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                m.vil.village = Some(0);
            }
            id
        })
        .collect();
    (w, ids)
}

fn set_time(w: &mut World, t: i64) {
    w.time = t;
    w.day_time = t;
}

fn edit(w: &mut World, id: u64, f: impl FnOnce(&mut VoxVillager)) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        if let Some(v) = m.vil.vox.as_mut() {
            f(std::sync::Arc::make_mut(v));
        }
    }
}

/// The villager's base (with its position) and its VOX record.
fn base_of(w: &World, id: u64) -> (EntityBase, VoxVillager) {
    let (mut e, v) = vox_and_base(w, id);
    let p = at(w, id);
    (e.x, e.y, e.z) = p;
    (e, v)
}

fn ctx(w: &World, id: u64, v: VoxVillager) -> AnimalCtx {
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    let mut vil = m.vil.clone();
    vil.vox = Some(super::super::share(v));
    AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

fn d2xz(a: [i32; 3], b: [i32; 3]) -> i64 {
    i64::from(a[0] - b[0]).pow(2) + i64::from(a[2] - b[2]).pow(2)
}

/// R1: a hurt villager (below half its health: home for the gatherings) still has its meal, at its bed: it ends the meal hour fed.
#[test]
fn placesfix_r1_a_hurt_villager_eats_its_meal_at_home() {
    let (mut w, ids) = town(2, Prof::Unemployed, |i| (20.5 + i as f64 * 2.0, 6.5));
    bed(&mut w, 24, 10);
    let id = ids[0];
    edit(&mut w, id, |v| v.inventory = vec![ItemStack::new(297, 8, 0)]);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = m.living.max_health * 0.25;
    }
    run(&mut w, 24_000 + 10_900, 1000);
    let v = vox_of(&w, id);
    assert!(v.flags & flag::HURT_NOW != 0, "still hurt");
    assert!(v.flags & flag::ATE != 0, "the hurt villager had its meal (phase {})", phase(&w, id));
    let p = at(&w, id);
    assert!((p.0 - 24.5).hypot(p.2 - 10.5) <= 5.0, "at home: {p:?}");
    // (R8: no table of seats round its bed)
    let bed_key = plaza_key([24, 61, 10]);
    assert!(!w.vox.as_ref().unwrap().rt.places.villages.contains_key(&bed_key), "a ring of seats was built round the bed");
}

/// R2: two stalls with every seat taken: the food roles in the queues stay in one queue (their cell does not change) and give up after the queue's wait; the seated ones
/// keep their seats at every pick.
#[test]
fn placesfix_r2_a_food_role_never_hops_between_two_stall_queues() {
    let trades = [Prof::Farmer, Prof::Butcher, Prof::Fisherman];
    let (mut w, ids) = town(16, Prof::Farmer, |i| (-10.5 + (i % 8) as f64 * 2.5, 12.5 + (i / 8) as f64 * 2.5));
    for (i, id) in ids.iter().enumerate() {
        edit(&mut w, *id, |v| v.prof = trades[i % 3]);
    }
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut first: Vec<Option<Claim>> = Vec::new();
    let mut gave_up = vec![false; ids.len()];
    let t0 = 9_300;
    let mut t = t0;
    while t <= t0 + QUEUE_WAIT + 200 {
        set_time(&mut w, t);
        for (i, id) in ids.iter().enumerate() {
            let (e, v) = base_of(&w, *id);
            let r = w.vox_plaza_gather(&cfg, &e, &v).expect("an area");
            let held = w.place_of(*id).map(|h| h.1);
            if t == t0 {
                first.push(held);
                continue;
            }
            match first[i] {
                Some(Claim::Seat { cell, .. }) => assert!(matches!(held, Some(Claim::Seat { cell: c, .. }) if c == cell), "t {t}: food role {i} lost its seat {cell:?}: {held:?}"),
                Some(Claim::Queue { cell, .. }) if !gave_up[i] => {
                    if r.0 == PHASE_NONE {
                        gave_up[i] = true;
                        continue;
                    }
                    match held {
                        Some(Claim::Queue { cell: c, .. }) => assert_eq!(c, cell, "t {t}: food role {i} moved from its queue cell"),
                        Some(Claim::Seat { .. }) => gave_up[i] = true,
                        other => panic!("t {t}: food role {i} in the queue holds {other:?}"),
                    }
                }
                _ => {}
            }
        }
        t += 10;
    }
    let queued: Vec<usize> = (0..ids.len()).filter(|i| matches!(first[*i], Some(Claim::Queue { .. }))).collect();
    assert!(!queued.is_empty(), "the stalls are full: somebody queues ({first:?})");
    for i in queued {
        assert!(gave_up[i], "food role {i} waited past the queue's wait");
    }
}

/// R3: whatever way the bell is placed, no waiting cell of a stall is the floor under the bell or within 3 blocks of it.
#[test]
fn placesfix_r3_stall_queue_cells_keep_off_the_bell() {
    for p in PLACINGS {
        let mut w = flat(cfg0());
        let by = place_bell(&mut w, p);
        let bell_at = [0, by, 0];
        let trades = [Prof::Farmer, Prof::Butcher, Prof::Fisherman];
        let ids: Vec<u64> = (0..12)
            .map(|i| {
                let id = villager(&mut w, -10.5 + (i % 6) as f64 * 2.5, 14.5 + (i / 6) as f64 * 2.5, trades[i % 3]);
                edit(&mut w, id, |v| v.bell = Some(bell_at));
                id
            })
            .collect();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        set_time(&mut w, 9_300);
        for id in &ids {
            let (e, v) = base_of(&w, *id);
            let _ = w.vox_plaza_gather(&cfg, &e, &v);
        }
        let f = w.vox_bell_floor((0, by, 0));
        let floor = [f.0, f.1, f.2];
        let vp = &w.vox.as_ref().unwrap().rt.places.villages[&plaza_key(bell_at)];
        let mut stalls = 0;
        for a in vp.anchors.iter().filter(|a| matches!(a.key.kind, Kind::Stall(_))) {
            stalls += 1;
            for c in &a.queue {
                assert!(*c != floor && d2xz(*c, floor) >= 9 && d2xz(*c, bell_at) >= 9, "{p:?}: a queue cell {c:?} of the stall at {:?} is by the bell (floor {floor:?})", a.key.at);
            }
        }
        assert!(stalls > 0, "{p:?}: the stalls were built");
    }
}

/// R3: a chest beside a hanging bell: no seat at the chest is the floor under the bell, no waiting cell is beside it.
#[test]
fn placesfix_r3_chest_cells_keep_off_a_hanging_bell() {
    let mut w = flat(cfg0());
    let by = place_bell(&mut w, super::spread_tests::Placing::Hung(63));
    let bell_at = [0, by, 0];
    let chest = [-1, 61, 0];
    put(&mut w, chest[0], chest[1], chest[2], 54, 0);
    let ids: Vec<u64> = (0..6).map(|i| villager(&mut w, -6.5 + i as f64, 8.5, Prof::Unemployed)).collect();
    set_time(&mut w, 11_100);
    for id in &ids {
        let (e, _) = base_of(&w, *id);
        let _ = w.vox_chest_claim(&e, Some(bell_at), chest, Prio::Need);
    }
    let f = w.vox_bell_floor((0, by, 0));
    let floor = [f.0, f.1, f.2];
    let vp = &w.vox.as_ref().unwrap().rt.places.villages[&plaza_key(bell_at)];
    let a = vp.anchors.iter().find(|a| a.key.kind == Kind::Chest).expect("the chest's place");
    assert!(!a.seats.is_empty(), "the chest has seats");
    for s in &a.seats {
        assert!(s.cell != floor && (s.cell[0], s.cell[2]) != (0, 0), "a seat {:?} on the bell's floor {floor:?}", s.cell);
    }
    for c in &a.queue {
        assert!(d2xz(*c, floor) >= 4, "a waiting cell {c:?} by the bell (floor {floor:?})");
    }
}

/// R4: a villager whose work goal runs on through the gather hour (its commitment) takes no seat of the gathering (the heart's, or the ring's of a village with no
/// area) with the pick that runs every 10 ticks, and keeps the seat of its station.
#[test]
fn placesfix_r4_a_pick_the_running_goal_overrides_takes_no_gathering_seat() {
    for work in [false, true] {
        let (mut w, ids) = town(6, Prof::Unemployed, |i| (-6.5 + i as f64 * 2.5, 12.5));
        let mut cfg = (*w.vox.as_ref().unwrap().cfg).clone();
        cfg.parts.work = work;
        w.vox.as_mut().unwrap().cfg = std::sync::Arc::new(cfg);
        let id = ids[0];
        let job = (12, 61, -12);
        put(&mut w, job.0, job.1, job.2, 58, 0);
        edit(&mut w, id, |v| {
            v.prof = Prof::Librarian;
            v.job = Some([job.0, job.1, job.2]);
        });
        let t0 = 24_000 + 10_000;
        set_time(&mut w, t0);
        let (e, v) = base_of(&w, id);
        let ax = ctx(&w, id, v);
        let seat = w.vox_goto(&e, &ax, PHASE_WORK, job).expect("a cell beside the station");
        assert_eq!(w.place_of(id).map(|h| h.0.kind), Some(Kind::Station));
        for k in 0..6 {
            set_time(&mut w, t0 + 10 * k);
            let goal = Goal::VoxSchedule { phase: PHASE_WORK, target: job, goto: seat, repath: 0, crop: None, task: 10 + 10 * k as i32 };
            let keep = w.vox_goal_continue(&e, &goal, &ax);
            assert!(keep, "work {work}: the work goal runs on (its commitment)");
            assert_eq!(w.place_of(id).map(|h| h.0.kind), Some(Kind::Station), "work {work}, pick {k}: the running goal's seat is kept, no gathering seat is taken");
        }
    }
}

/// Walls of stone 3 high round x0..=x1, z0..=z1 (the border cells).
fn pen(w: &mut World, x0: i32, x1: i32, z0: i32, z1: i32) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            if x == x0 || x == x1 || z == z0 || z == z1 {
                for y in 61..=63 {
                    put(w, x, y, z, 1, 0);
                }
            }
        }
    }
}

/// R5: a villager walled in gives its bed up; another villager far from it, walking to the same bed afterwards, is not made to give it up and reaches it.
#[test]
fn placesfix_r5_one_trapped_walker_does_not_make_the_others_give_up() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
    bed(&mut w, 12, 0);
    pen(&mut w, -24, -20, -24, -20);
    let trapped = spawn(&mut w, -21.5, -21.5, with_bed(12, 0));
    let mut t = 12_000;
    while w.vox_unreach_mask(trapped) & unreach::bit(unreach::BED) == 0 {
        run(&mut w, t, 1);
        t += 1;
        assert!(t < 14_500, "the trapped villager gives its bed up");
    }
    let other = spawn(&mut w, 20.5, 0.5, with_bed(12, 0));
    run(&mut w, t, 400);
    assert_eq!(w.vox_unreach_mask(other) & unreach::bit(unreach::BED), 0, "the free villager gave the bed up because of the trapped one");
    let p = at(&w, other);
    assert!((p.0 - 12.5).hypot(p.2 - 0.5) <= 3.0, "the free villager is at the bed: {p:?}");
}

/// R6: a heart seat fenced round (the walk ends a block short of it): the villager takes another seat of the area instead of giving the gather up.
#[test]
fn placesfix_r6_a_blocked_seat_yields_another_seat() {
    let (mut w, ids) = town(1, Prof::Unemployed, |_| (-12.5, 12.5));
    let id = ids[0];
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let t0 = 24_000 + 9_100;
    set_time(&mut w, t0);
    w.plaza_ensure(&cfg, BELL, 1);
    let vk = plaza_key(BELL);
    let heart = AnchorKey { kind: Kind::Heart, at: BELL };
    // the seat 5-7 blocks from the bell nearest to the villager, fenced round
    let s = {
        let vp = &w.vox.as_ref().unwrap().rt.places.villages[&vk];
        let a = vp.anchors.iter().find(|a| a.key.kind == Kind::Heart).expect("the heart");
        a.seats.iter().map(|s| s.cell).filter(|c| (25..=49).contains(&d2xz(*c, BELL))).min_by_key(|c| d2xz(*c, [-12, 61, 12])).expect("a seat")
    };
    for dx in -1..=1 {
        for dz in -1..=1 {
            if (dx, dz) != (0, 0) {
                put(&mut w, s[0] + dx, 61, s[2] + dz, 85, 0);
            }
        }
    }
    let (group, centre) = w.plaza_show_group(BELL, &base_of(&w, id).0).unwrap_or((0, 0));
    let r = w.place_ask(vk, id, heart, Prio::Social, group, centre, Ask { only: Some(s), ..Ask::default() });
    assert!(matches!(r, Claim::Seat { cell, .. } if cell == s), "{r:?}");
    run(&mut w, t0, 1100);
    let v = vox_of(&w, id);
    assert_eq!(v.flags & flag::UNREACH_BELL, 0, "the blocked seat cost the gather (and a bell report)");
    assert_eq!(w.vox_unreach_mask(id) & unreach::bit(unreach::SPOT), 0, "the blocked seat cost the day's spot");
    assert_eq!(phase(&w, id), PHASE_PLAZA, "at the gather");
    let held = w.place_of(id);
    assert!(matches!(held, Some((k, Claim::Seat { cell, .. })) if k.kind == Kind::Heart && cell != s), "another seat: {held:?}");
    let p = at(&w, id);
    let Some((_, Claim::Seat { cell, .. })) = held else { unreachable!() };
    assert!((p.0 - (f64::from(cell[0]) + 0.5)).hypot(p.2 - (f64::from(cell[2]) + 0.5)) <= 1.5, "on its new seat {cell:?}: {p:?}");
}

// ---- places audit 2026-11-24 (`places-audit-1124.md`): S1 queue cells in the grid, S4 a lost gathering seat, S7 a bed that is gone, S8 a blocked waiting cell ----

fn chest_claim(w: &mut World, id: u64, chest: [i32; 3]) -> Claim {
    let (e, _) = base_of(w, id);
    w.place_ask(plaza_key(BELL), id, AnchorKey { kind: Kind::Chest, at: chest }, Prio::Need, 0, 0, Ask { near: Some((e.x, e.z)), heart: Some(BELL), ..Ask::default() })
}

fn chest_queue(w: &World, chest: [i32; 3]) -> Vec<[i32; 3]> {
    let vp = &w.vox.as_ref().unwrap().rt.places.villages[&plaza_key(BELL)];
    vp.anchors.iter().find(|a| a.key == AnchorKey { kind: Kind::Chest, at: chest }).expect("the chest's place").queue.clone()
}

fn set_chest_queue(w: &mut World, chest: [i32; 3], q: Vec<[i32; 3]>) {
    let vp = w.vox.as_mut().unwrap().rt.places.villages.get_mut(&plaza_key(BELL)).unwrap();
    vp.anchors.iter_mut().find(|a| a.key == AnchorKey { kind: Kind::Chest, at: chest }).unwrap().queue = q;
}

/// S1: two chests whose waiting cells fall on the same cells: every villager that waits or sits at either chest has a cell of its own.
#[test]
fn placesaudit_s1_two_chests_never_give_one_waiting_cell_twice() {
    let (mut w, ids) = town(12, Prof::Unemployed, |i| (-6.5 + i as f64, 8.5));
    let chests = [[20, 61, 5], [22, 61, 5]];
    for c in chests {
        put(&mut w, c[0], c[1], c[2], 54, 0);
    }
    set_time(&mut w, 11_100);
    let mut cells = Vec::new();
    for (i, c) in chests.iter().enumerate() {
        if let Claim::Seat { cell, .. } = chest_claim(&mut w, ids[i], *c) {
            cells.push(cell);
        }
    }
    // (the second chest builds the same waiting cells as the first one)
    let q = chest_queue(&w, chests[0]);
    assert!(q.len() >= 2, "the first chest has waiting cells: {q:?}");
    set_chest_queue(&mut w, chests[1], q);
    for (i, id) in ids.iter().enumerate().skip(2) {
        if let Claim::Seat { cell, .. } | Claim::Queue { cell, .. } = chest_claim(&mut w, *id, chests[i % 2]) {
            cells.push(cell);
        }
    }
    assert!(cells.len() >= 6, "{cells:?}");
    let mut sorted = cells.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), cells.len(), "two villagers on one cell: {cells:?}");
}

/// S1: a waiting cell is never a heart seat somebody holds, and a heart seat is never given to the one that waits on it.
#[test]
fn placesaudit_s1_a_waiting_cell_and_a_heart_seat_are_never_one_cell() {
    let (mut w, ids) = town(8, Prof::Unemployed, |i| (-6.5 + i as f64, 8.5));
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    set_time(&mut w, 24_000 + 9_100);
    w.plaza_ensure(&cfg, BELL, 1);
    let vk = plaza_key(BELL);
    let heart = AnchorKey { kind: Kind::Heart, at: BELL };
    let (s, t) = {
        let vp = &w.vox.as_ref().unwrap().rt.places.villages[&vk];
        let a = vp.anchors.iter().find(|a| a.key.kind == Kind::Heart).expect("the heart");
        (a.seats[0].cell, a.seats[1].cell)
    };
    let chest = [20, 61, 5];
    put(&mut w, chest[0], chest[1], chest[2], 54, 0);
    assert!(matches!(chest_claim(&mut w, ids[0], chest), Claim::Seat { .. }));
    set_chest_queue(&mut w, chest, vec![s, t]);
    assert!(matches!(chest_claim(&mut w, ids[1], chest), Claim::Seat { .. }));
    let q = chest_claim(&mut w, ids[2], chest);
    assert!(matches!(q, Claim::Queue { cell, .. } if cell == s), "{q:?}");
    let r = w.place_ask(vk, ids[3], heart, Prio::Social, 0, 0, Ask { only: Some(s), ..Ask::default() });
    assert!(!matches!(r, Claim::Seat { cell, .. } if cell == s), "a heart seat on a waiting villager's cell: {r:?}");
    // the other way round: the seat is held first, the waiting cell is not given
    let r = w.place_ask(vk, ids[4], heart, Prio::Social, 0, 0, Ask { only: Some(t), ..Ask::default() });
    assert!(matches!(r, Claim::Seat { cell, .. } if cell == t), "{r:?}");
    let q = chest_claim(&mut w, ids[5], chest);
    assert!(!matches!(q, Claim::Queue { cell, .. } if cell == t), "a waiting cell on a held heart seat: {q:?}");
}

/// S8: a block a player put on a waiting cell: the cell is dropped, the next villager waits on the next cell.
#[test]
fn placesaudit_s8_a_blocked_waiting_cell_is_skipped() {
    let (mut w, ids) = town(4, Prof::Unemployed, |i| (-6.5 + i as f64, 8.5));
    let chest = [20, 61, 5];
    put(&mut w, chest[0], chest[1], chest[2], 54, 0);
    set_time(&mut w, 11_100);
    for id in &ids[..2] {
        assert!(matches!(chest_claim(&mut w, *id, chest), Claim::Seat { .. }));
    }
    let q = chest_queue(&w, chest);
    assert!(q.len() >= 2, "{q:?}");
    put(&mut w, q[0][0], q[0][1], q[0][2], 1, 0);
    let r = chest_claim(&mut w, ids[2], chest);
    assert!(matches!(r, Claim::Queue { cell, .. } if cell == q[1]), "the blocked cell {:?} was given or skipped wrongly: {r:?}", q[0]);
    assert_eq!(chest_queue(&w, chest).len(), q.len() - 1, "the blocked cell is dropped");
}

/// S7: a bed broken in the day: its foot has no places any more, the ones that had one let go; a bed set up again has places.
#[test]
fn placesaudit_s7_a_bed_that_is_gone_has_no_places_and_comes_back() {
    let (mut w, ids) = town(4, Prof::Unemployed, |i| (36.5, 30.5 + i as f64));
    let head = [30, 61, 30];
    let place = |w: &mut World| {
        put(w, head[0], head[1], head[2] - 1, 26, 0);
        put(w, head[0], head[1], head[2], 26, 8);
    };
    let claim = |w: &mut World, id: u64| {
        let (e, _) = base_of(w, id);
        w.place_ask(plaza_key(BELL), id, AnchorKey { kind: Kind::BedFoot, at: head }, Prio::Social, 0, 0, Ask { near: Some((e.x, e.z)), ..Ask::default() })
    };
    set_time(&mut w, 11_100);
    place(&mut w);
    assert!(matches!(claim(&mut w, ids[0]), Claim::Seat { .. }));
    assert!(matches!(claim(&mut w, ids[1]), Claim::Seat { .. }));
    for z in [head[2] - 1, head[2]] {
        put(&mut w, head[0], head[1], z, 0, 0);
    }
    assert_eq!(claim(&mut w, ids[2]), Claim::Full, "no places beside a bed that is gone");
    assert!(w.place_of(ids[0]).is_none() && w.place_of(ids[1]).is_none(), "the children at the foot let go");
    place(&mut w);
    assert!(matches!(claim(&mut w, ids[3]), Claim::Seat { .. }), "the bed is back: its places are");
}

/// S4: a gathering seat lost under the running goal (the wedding took it, the dawn wiped it) is taken again while it is free; when another villager has it by now, the goal ends.
#[test]
fn placesaudit_s4_a_lost_gathering_seat_is_taken_again_or_the_goal_ends() {
    let (mut w, ids) = town(2, Prof::Unemployed, |i| (-12.5 + i as f64 * 2.0, 12.5));
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    set_time(&mut w, 24_000 + 9_100);
    w.plaza_ensure(&cfg, BELL, 1);
    let id = ids[0];
    let (e, v) = base_of(&w, id);
    let ax = ctx(&w, id, v);
    let mut goal = Goal::VoxSchedule { phase: PHASE_NONE, target: (0, 0, 0), goto: (0, 0, 0), repath: 0, crop: None, task: 0 };
    assert!(w.vox_goal_can_start(&e, &mut goal, &ax), "the gathering starts");
    let Goal::VoxSchedule { phase, target, .. } = goal else { unreachable!() };
    assert_eq!(phase, PHASE_PLAZA);
    let cell = [target.0, target.1, target.2];
    let running = Goal::VoxSchedule { phase: PHASE_PLAZA, target, goto: target, repath: 0, crop: None, task: 10 };
    w.place_release(id);
    assert!(w.place_of(id).is_none());
    assert!(w.vox_goal_continue(&e, &running, &ax), "the seat is free: the goal goes on");
    assert!(matches!(w.place_of(id), Some((k, Claim::Seat { cell: c, .. })) if k.kind == Kind::Heart && c == cell), "the seat is held again");
    // another villager has the cell now
    w.place_release(id);
    let (group, centre) = w.plaza_show_group(BELL, &base_of(&w, ids[1]).0).unwrap_or((0, 0));
    let r = w.place_ask(plaza_key(BELL), ids[1], AnchorKey { kind: Kind::Heart, at: BELL }, Prio::Social, group, centre, Ask { only: Some(cell), ..Ask::default() });
    assert!(matches!(r, Claim::Seat { cell: c, .. } if c == cell), "{r:?}");
    assert!(!w.vox_goal_continue(&e, &running, &ax), "the seat is another villager's: the goal ends");
}
