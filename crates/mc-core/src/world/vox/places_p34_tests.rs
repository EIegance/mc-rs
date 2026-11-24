//! VOX places P3 and P4 tests (`docs/extensions/villagers/PLACES.md` section 10): the shows (festival, alarm, wedding) stand on seats of the places service and never on the bell
//! or the floor under it, the busy and the hurt stay away from the gathering ("most, by need"), and a lonely villager steps one seat along instead of crossing the heart.

use super::super::places::{AnchorKey, Claim, Kind, Prio};
use super::super::rules::Activity;
use super::super::schedule::{PHASE_EVENT, PHASE_FARM, PHASE_NONE};
use super::super::walk_tests::{at, flat, run, vox_of};
use super::big_tests::{bell, cfg0, phase, villager};
use super::spread_tests::{house, picks, vox_and_base};
use super::*;
use crate::vox_ext::events::show_kind;
use crate::vox_ext::types::{duty, flag};

const BELL: [i32; 3] = [0, 61, 0];

pub(super) fn player(w: &mut World) {
    let mut p = w.new_server_player("shows", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 0.5, 61.0, 14.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((0.5, 61.0, 14.5));
}

/// The village record and its vanilla village (the arena entry the villagers' `vil.village` points at), and `n` adults of it round the bell.
fn town_in(w: World, n: usize) -> (World, Vec<u64>) {
    town_at(w, n, |i| (-16.5 + (i % 10) as f64 * 3.5, 12.5 + (i / 10) as f64 * 3.0))
}

fn town_at(mut w: World, n: usize, pos: impl Fn(usize) -> (f64, f64)) -> (World, Vec<u64>) {
    let mut vil = crate::village::Village::new();
    vil.center = (0, 61, 0);
    vil.radius = 40;
    w.villages.arena.push(vil);
    w.villages.list.push(0);
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
    player(&mut w);
    let ids: Vec<u64> = (0..n)
        .map(|i| {
            let (x, z) = pos(i);
            let id = villager(&mut w, x, z, Prof::Unemployed);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                m.vil.village = Some(0);
            }
            id
        })
        .collect();
    (w, ids)
}

pub(super) fn town(n: usize) -> (World, Vec<u64>) {
    let mut w = flat(cfg0());
    bell(&mut w);
    town_in(w, n)
}

pub(super) fn ctx(w: &World, id: u64, v: VoxVillager, age: i32) -> AnimalCtx {
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    let mut vil = m.vil.clone();
    vil.vox = Some(super::super::share(v));
    AnimalCtx { kind: MobKind::Villager, age, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

pub(super) fn set_time(w: &mut World, t: i64) {
    w.time = t;
    w.day_time = t;
}

/// The seat `vox_goto` gives the villager at the show of the village (record edited by `edit` first).
fn goto_of(w: &mut World, id: u64, edit: impl FnOnce(&mut VoxVillager)) -> Option<(i32, i32, i32)> {
    let (e, mut v) = vox_and_base(w, id);
    edit(&mut v);
    let ax = ctx(w, id, v, 0);
    w.vox_event_goto(&e, &ax, (BELL[0], BELL[1], BELL[2]))
}

fn show(w: &mut World, kind: u8, t: i64) {
    w.vox.as_mut().unwrap().rt.show.insert(1, (kind, t + 3000));
}

fn held(w: &World, id: u64) -> Option<(Kind, [i32; 3])> {
    match w.place_of(id) {
        Some((k, Claim::Seat { cell, .. })) => Some((k.kind, cell)),
        _ => None,
    }
}

pub(super) fn floor_of(w: &mut World) -> [i32; 3] {
    let f = w.vox_bell_floor((0, 61, 0));
    [f.0, f.1, f.2]
}

pub(super) fn d_bell(c: [i32; 3]) -> f64 {
    f64::from(c[0]).hypot(f64::from(c[2]))
}

/// A festival with 20 villagers on the clock: every one that comes stands on a heart seat at least 3 blocks from the bell, none on the bell or the floor under it.
#[test]
fn festival_crowd_on_seats_none_within_keep_of_the_bell() {
    let (mut w, ids) = town(20);
    let t = 24_000 + 6_000;
    run(&mut w, t, 10);
    show(&mut w, show_kind::FESTIVAL, t);
    run(&mut w, t + 10, 800);
    let floor = floor_of(&mut w);
    let mut seated = 0;
    for id in &ids {
        let p = at(&w, *id);
        assert!((p.0 - 0.5).hypot(p.2 - 0.5) >= 2.0, "{id} stands at the bell: {p:?}");
        if phase(&w, *id) != PHASE_EVENT {
            continue;
        }
        let Some((Kind::Heart, cell)) = held(&w, *id) else { continue };
        seated += 1;
        assert!(cell != BELL && cell != floor && d_bell(cell) >= 3.0, "{cell:?} is too near the bell");
        assert!(super::super::walk_tests::dist(p, f64::from(cell[0]) + 0.5, f64::from(cell[2]) + 0.5) < 1.6, "{id} is not at its seat {cell:?}: {p:?}");
    }
    assert!(seated >= 14, "{seated} of 20 stand on seats");
}

#[test]
fn ringer_on_the_rope_seat_faces_the_bell() {
    let (mut w, ids) = town(4);
    set_time(&mut w, 24_000 + 14_000);
    let bed = [30, 61, 12];
    w.vox_alarm_set_ringer(1, Some(bed));
    let now = w.time;
    w.vox.as_mut().unwrap().rt.alarm.insert(1, (now + 600, now + 2000));
    let c = goto_of(&mut w, ids[0], |v| v.bed = Some(bed)).expect("a seat at the rope");
    let floor = floor_of(&mut w);
    assert!(c != (0, 61, 0) && [c.0, c.1, c.2] != floor, "{c:?}");
    assert!(d_bell([c.0, c.1, c.2]) <= 3.0, "beside the rope: {c:?}");
    assert_eq!(held(&w, ids[0]).map(|h| h.0), Some(Kind::Rope));
    let (e, _) = vox_and_base(&w, ids[0]);
    assert_eq!(w.place_face(&e, ids[0]), Some(BELL));
    // the Consul on his errand (no show, no alarm yet) takes the rope too
    let (mut w2, ids2) = town(2);
    set_time(&mut w2, 24_000 + 6_000);
    let c2 = goto_of(&mut w2, ids2[0], |v| v.prof = Prof::Consul).expect("the Consul's seat at the rope");
    assert_eq!(held(&w2, ids2[0]).map(|h| h.0), Some(Kind::Rope), "{c2:?}");
    // another villager at that moment is no ringer: it has no show to go to, but asks for a heart seat
    assert_eq!(goto_of(&mut w2, ids2[1], |_| {}).and_then(|_| held(&w2, ids2[1])).map(|h| h.0), Some(Kind::Heart));
}

#[test]
fn wedding_pair_adjacent_front_seats() {
    let (mut w, ids) = town(14);
    let t = 24_000 + 9_100;
    set_time(&mut w, t);
    show(&mut w, show_kind::WEDDING, t);
    let (a, b) = (ids[12], ids[13]);
    w.vox.as_mut().unwrap().rt.moments.pairs.insert(1, [a, b]);
    for id in &ids[..12] {
        assert!(goto_of(&mut w, *id, |_| {}).is_some());
    }
    let ca = goto_of(&mut w, a, |_| {}).expect("a front seat");
    let cb = goto_of(&mut w, b, |_| {}).expect("a front seat");
    let (ha, hb) = (held(&w, a), held(&w, b));
    assert_eq!(ha.map(|h| h.0), Some(Kind::Front));
    assert_eq!(hb.map(|h| h.0), Some(Kind::Front));
    let (ca, cb) = ([ca.0, ca.1, ca.2], [cb.0, cb.1, cb.2]);
    assert!(ca != cb && (ca[0] - cb[0]).abs().max((ca[2] - cb[2]).abs()) <= 3, "side by side: {ca:?} {cb:?}");
    let others: Vec<[i32; 3]> = ids[..12].iter().filter_map(|id| held(&w, *id)).map(|h| h.1).collect();
    assert!(others.len() >= 8, "the guests keep their seats: {}", others.len());
    assert!(others.iter().all(|c| *c != ca && *c != cb), "nobody shares a seat with the pair");
    let nearest_guest = others.iter().map(|c| d_bell(*c)).fold(f64::MAX, f64::min);
    assert!(d_bell(ca).max(d_bell(cb)) <= nearest_guest + 1.5, "the pair stands in front: {ca:?} {cb:?} against {nearest_guest}");
    // each looks at the other
    let (ea, _) = vox_and_base(&w, a);
    assert_eq!(w.place_face(&ea, a), Some(cb));
    let (eb, _) = vox_and_base(&w, b);
    assert_eq!(w.place_face(&eb, b), Some(ca));
}

#[test]
fn garrison_faces_outward() {
    let (mut w, ids) = town(12);
    set_time(&mut w, 24_000 + 14_000);
    let now = w.time;
    w.vox_alarm_set_ringer(1, None);
    w.vox.as_mut().unwrap().rt.alarm.insert(1, (now + 600, now + 2000));
    // (the others of the village are in bed at an alarm; these two are on the heart's seats nevertheless)
    for id in &ids[..6] {
        assert!(goto_of(&mut w, *id, |_| {}).is_some());
    }
    let floor = floor_of(&mut w);
    let guards: Vec<u64> = ids[6..].to_vec();
    for g in &guards {
        let c = goto_of(&mut w, *g, |v| v.prof = Prof::Guard).expect("an outer seat");
        let cell = [c.0, c.1, c.2];
        let (e, _) = vox_and_base(&w, *g);
        let look = w.place_face(&e, *g).expect("a look");
        let d2 = |p: [i32; 3]| i64::from(p[0] - floor[0]).pow(2) + i64::from(p[2] - floor[2]).pow(2);
        assert!(d2(look) > d2(cell), "{g}: looks inward ({cell:?} -> {look:?})");
    }
    let mean = |ids: &[u64]| ids.iter().filter_map(|i| held(&w, *i)).map(|h| d_bell(h.1)).sum::<f64>() / ids.len() as f64;
    assert!(mean(&guards) > mean(&ids[..6]), "the garrison stands outside the guests: {} vs {}", mean(&guards), mean(&ids[..6]));
}

#[test]
fn a_full_heart_never_sends_a_show_guest_to_the_bell() {
    // a closed lane (walled in at x -4 and 4): 3 x 7 cells, far fewer seats than villagers
    let mut w = flat(cfg0());
    bell(&mut w);
    house(&mut w, -14, 14, 2, 8, false, None);
    house(&mut w, -14, 14, -8, -2, false, None);
    house(&mut w, 4, 6, -1, 1, false, None);
    house(&mut w, -6, -4, -1, 1, false, None);
    let (mut w, ids) = town_in(w, 20);
    let t = 24_000 + 6_000;
    set_time(&mut w, t);
    show(&mut w, show_kind::FESTIVAL, t);
    let floor = floor_of(&mut w);
    let r: Vec<Option<(i32, i32, i32)>> = ids.iter().map(|id| goto_of(&mut w, *id, |_| {})).collect();
    let seats = r.iter().flatten().count();
    assert!(seats < 20, "{seats} seats of 20: the rest keep their own day");
    for c in r.iter().flatten() {
        assert!(*c != (0, 61, 0) && [c.0, c.1, c.2] != floor, "{c:?}");
    }
}

#[test]
fn a_show_of_a_village_with_no_area_uses_the_ring_not_the_bell() {
    let (mut w, ids) = town(6);
    // (the work part off: no meeting area, the alpha-4 ring)
    let mut cfg = (*w.vox.as_ref().unwrap().cfg).clone();
    cfg.parts.work = false;
    w.vox.as_mut().unwrap().cfg = std::sync::Arc::new(cfg);
    let t = 24_000 + 6_000;
    set_time(&mut w, t);
    show(&mut w, show_kind::FESTIVAL, t);
    let floor = floor_of(&mut w);
    for id in &ids {
        if let Some(c) = goto_of(&mut w, *id, |_| {}) {
            assert!(c != (0, 61, 0) && [c.0, c.1, c.2] != floor, "{c:?}");
            assert_eq!(held(&w, *id).map(|h| h.0), Some(Kind::Ring));
        }
    }
}

// ---- P4 ----

fn gather_pick(w: &mut World, id: u64, act: Activity, edit: impl FnOnce(&mut VoxVillager)) -> (u8, (i32, i32, i32)) {
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let (e, mut v) = vox_and_base(w, id);
    edit(&mut v);
    let ax = ctx(w, id, v.clone(), 0);
    w.vox_activity_pick(&cfg, &e, &v, &ax, act, 0, (PHASE_NONE, (0, 0, 0)))
}

fn ripe_fields(w: &mut World, id: u64) {
    let day = w.day_time / 24_000;
    w.vox.as_mut().unwrap().rt.fields.insert(id, super::super::farm::Fields { cells: vec![[3, 60, 3]], day, rest_until: 0, ..Default::default() });
}

#[test]
fn busy_farmer_with_ripe_fields_skips_the_gather() {
    let (mut w, ids) = town(3);
    set_time(&mut w, 24_000 + 9_300);
    let job = [5, 61, 5];
    let farmer = |v: &mut VoxVillager| {
        v.prof = Prof::Farmer;
        v.job = Some(job);
    };
    // (no list yet today: not busy, it comes)
    assert_eq!(gather_pick(&mut w, ids[0], Activity::Gather, farmer).0, super::super::schedule::PHASE_PLAZA);
    ripe_fields(&mut w, ids[0]);
    let r = gather_pick(&mut w, ids[0], Activity::Gather, farmer);
    assert_eq!(r, (PHASE_FARM, (5, 61, 5)), "it keeps at its fields");
    // the meal is attended all the same
    assert_eq!(gather_pick(&mut w, ids[0], Activity::Meal, farmer).0, super::super::schedule::PHASE_PLAZA);
    // the fields are done: it comes
    if let Some(f) = w.vox.as_mut().unwrap().rt.fields.get_mut(&ids[0]) {
        f.cells.clear();
    }
    assert_eq!(gather_pick(&mut w, ids[0], Activity::Gather, farmer).0, super::super::schedule::PHASE_PLAZA);
}

#[test]
fn hurt_villager_goes_home() {
    let (mut w, ids) = town(2);
    set_time(&mut w, 24_000 + 9_300);
    let bed = (24, 61, 10);
    let r = gather_pick(&mut w, ids[0], Activity::Gather, |v| v.flags |= flag::HURT_NOW);
    assert_eq!(r, (PHASE_EVENT, bed), "to its bed, not to the gathering");
    // (review R1: the meal is eaten at home, the meal phase at the bed)
    let r = gather_pick(&mut w, ids[0], Activity::Meal, |v| v.flags |= flag::HURT_NOW);
    assert_eq!(r, (super::super::schedule::PHASE_MEAL, bed));
    // the flag follows the health (every 20 ticks)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&ids[1]) {
        m.living.health = m.living.max_health * 0.25;
    }
    let t = w.time;
    run(&mut w, t, 60);
    assert!(vox_of(&w, ids[1]).flags & flag::HURT_NOW != 0, "hurt");
    assert!(vox_of(&w, ids[0]).flags & flag::HURT_NOW == 0, "well");
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&ids[1]) {
        m.living.health = m.living.max_health;
    }
    run(&mut w, t + 60, 60);
    assert!(vox_of(&w, ids[1]).flags & flag::HURT_NOW == 0, "healed");
}

#[test]
fn ordinary_village_70_to_90_percent_present() {
    // 20 adults at the gather hour: 3 farmers with ripe fields, a guard on duty and a hurt one are away (scripted needs): 15 of 20
    let (mut w, ids) = town(20);
    set_time(&mut w, 24_000 + 9_300);
    for id in &ids[..3] {
        ripe_fields(&mut w, *id);
    }
    let mut present = 0;
    for (i, id) in ids.iter().enumerate() {
        let r = gather_pick(&mut w, *id, Activity::Gather, |v| match i {
            0..=2 => {
                v.prof = Prof::Farmer;
                v.job = Some([5, 61, 5]);
            }
            3 => {
                v.prof = Prof::Guard;
                v.duty = duty::ON;
            }
            4 => v.flags |= flag::HURT_NOW,
            _ => {}
        });
        if r.0 == super::super::schedule::PHASE_PLAZA {
            present += 1;
        }
    }
    assert!((14..=18).contains(&present), "{present} of 20 present");
}

#[test]
fn funeral_everyone_but_guards() {
    let (mut w, ids) = town(5);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let (from, _) = crate::vox_ext::events::window(show_kind::FUNERAL, &cfg);
    let t = 24_000 + i64::from(from) + 100;
    set_time(&mut w, t);
    run(&mut w, t, 10);
    show(&mut w, show_kind::FUNERAL, t + 10);
    ripe_fields(&mut w, ids[0]);
    let tod = ((t + 10) % 24_000) as i32;
    set_time(&mut w, t + 10);
    let pick = |w: &mut World, id: u64, edit: &dyn Fn(&mut VoxVillager)| {
        let (e, mut v) = vox_and_base(w, id);
        edit(&mut v);
        let ax = ctx(w, id, v.clone(), 0);
        w.vox_events_pick(&cfg, &e, &v, &ax, tod)
    };
    let bell = (0, 61, 0);
    let farmer = |v: &mut VoxVillager| {
        v.prof = Prof::Farmer;
        v.job = Some([5, 61, 5]);
    };
    assert_eq!(pick(&mut w, ids[1], &|_| {}), Some((PHASE_EVENT, bell)), "a plain villager comes");
    assert_eq!(pick(&mut w, ids[0], &farmer), Some((PHASE_EVENT, bell)), "a farmer with ripe fields comes to a funeral");
    assert_eq!(pick(&mut w, ids[2], &|v| v.to = Some([1, 61, 1])), Some((PHASE_EVENT, bell)));
    assert_eq!(pick(&mut w, ids[3], &|v| {
        v.prof = Prof::Guard;
        v.duty = duty::ON;
    }), None, "a guard on duty keeps its post");
    assert_eq!(pick(&mut w, ids[4], &|v| v.flags |= flag::HURT_NOW), Some((PHASE_EVENT, (24, 61, 10))), "the hurt go home");
    // a festival: the busy farmer keeps its work
    show(&mut w, show_kind::FESTIVAL, t);
    let cfg2 = w.vox.as_ref().unwrap().cfg.clone();
    let (ff, _) = crate::vox_ext::events::window(show_kind::FESTIVAL, &cfg2);
    set_time(&mut w, 24_000 + i64::from(ff) + 100);
    let tod = ((w.time) % 24_000) as i32;
    let (e, mut v) = vox_and_base(&w, ids[0]);
    farmer(&mut v);
    let ax = ctx(&w, ids[0], v.clone(), 0);
    assert_eq!(w.vox_events_pick(&cfg2, &e, &v, &ax, tod), None);
}

/// Steps along the heart: one seat, counter-clockwise, close in angle and radius, the way never within 2 blocks of the bell, the old seat free again.
#[test]
fn a_move_is_one_seat_along_never_across_the_heart() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let (mut w, ids) = town_in(w, 12);
    set_time(&mut w, 24_000 + 9_300);
    let r = picks(&mut w, &ids);
    assert!(r.iter().filter(|p| p.0 == super::super::schedule::PHASE_PLAZA).count() == 12);
    let floor = floor_of(&mut w);
    let mut moved = 0;
    for id in &ids {
        let Some((Kind::Heart, old)) = held(&w, *id) else { continue };
        let (e, _) = vox_and_base(&w, *id);
        let Some(new) = w.place_step(&e) else { continue };
        moved += 1;
        assert_eq!(held(&w, *id), Some((Kind::Heart, new)), "the new seat is its hold");
        assert!(w.place_cell_free(9_999, old), "the old seat is free again");
        let ang = |c: [i32; 3]| f64::from(c[2] - floor[2]).atan2(f64::from(c[0] - floor[0]));
        let delta = (ang(new) - ang(old)).rem_euclid(std::f64::consts::TAU);
        assert!(delta > 0.0 && delta <= 1.2, "one seat along, counter-clockwise: {delta}");
        // the way from the old seat to the new one: its nearest point to the bell column
        let (ax, az, bx, bz) = (f64::from(old[0]), f64::from(old[2]), f64::from(new[0]), f64::from(new[2]));
        let (dx, dz) = (bx - ax, bz - az);
        let s = (-(ax * dx + az * dz) / (dx * dx + dz * dz).max(1e-9)).clamp(0.0, 1.0);
        let near = (ax + s * dx).hypot(az + s * dz);
        assert!(near >= 2.0, "the way {old:?} -> {new:?} passes {near:.2} blocks from the bell");
        assert!(old[0].abs().max(old[2].abs()) >= 3 && new[0].abs().max(new[2].abs()) >= 3 || d_bell(new) >= 3.0);
    }
    assert!(moved >= 4, "{moved} of 12 could step");
    // a garrison seat (outer, looks outward) stays where it is
    let (e, _) = vox_and_base(&w, ids[0]);
    let key = AnchorKey { kind: Kind::Heart, at: BELL };
    w.place_release(ids[0]);
    let vk = plaza_key(BELL);
    let c = w.place_ask(vk, ids[0], key, Prio::Role, 0, 0, super::super::places::Ask { outer: true, ..Default::default() });
    assert!(matches!(c, Claim::Seat { .. }));
    assert_eq!(w.place_step(&e), None);
}

#[test]
fn a_lonely_villager_steps_once_per_period_at_its_own_moment() {
    // 20 villagers seat themselves; then all but one leave the world: the one left with nobody within 4 blocks steps one seat along, once per `plaza.mingle-ticks`, at the
    // moment its uuid says (not with the others: in a crowd nobody is alone, so nobody moves)
    let mut w = flat(cfg0());
    bell(&mut w);
    let (mut w, ids) = town_in(w, 20);
    let from = 24_000 + 9_000;
    run(&mut w, from, 600);
    let me = ids[0];
    assert_eq!(phase(&w, me), super::super::schedule::PHASE_PLAZA);
    let crowd_seat = held(&w, me).expect("a seat");
    for id in &ids[1..] {
        w.remove_entity_now(*id);
    }
    let mingle = i64::from(w.vox.as_ref().unwrap().cfg.plaza_mingle_ticks);
    let (uuid, eid) = {
        let b = w.entity_map[&me].base();
        (b.uuid, b.id as i64)
    };
    let off = (crate::vox_ext::beats::uuid_hash(uuid) % mingle as u64) as i64;
    let mut last = crowd_seat;
    let mut moves: Vec<i64> = Vec::new();
    for k in 0..(mingle * 2 / 20) {
        let t = from + 600 + k * 20;
        run(&mut w, t, 20);
        let now = held(&w, me).expect("still seated");
        if now != last {
            moves.push(t);
            // one seat along: the old seat is free, the new one is a heart seat
            assert_eq!(now.0, Kind::Heart);
            assert!(w.place_cell_free(9_999, last.1), "the old seat is free again");
            last = now;
        }
    }
    assert!(!moves.is_empty() && moves.len() <= 2, "{moves:?}");
    for t in &moves {
        // (the move was made at a tick of the villager's own slot of the period)
        let slot = (*t..*t + 20).any(|tick| (tick + eid) % 40 == 0 && (tick + eid + off) % mingle < 40);
        assert!(slot, "a move at {t}, the slot of this villager is at (tick + {}) % {mingle} < 40", eid + off);
    }
    for p in moves.windows(2) {
        assert!(p[1] - p[0] >= mingle - 40, "two moves {} ticks apart", p[1] - p[0]);
    }
}

/// The positions of a festival crowd at a hung bell between houses, for the pictures (`tools/scripts/voxplaces_p34_shots.py`): inert unless the marker file
/// `crates/mc-core/.places_probe` exists (never committed); then it fails on purpose and prints `PROBE {json}` in its panic message.
#[test]
fn places_p34_probe_positions() {
    if !std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.places_probe")).exists() {
        return;
    }
    let mut w = flat(VoxConfig { hours_late_start: 2000, moon_full_watch: false, ..cfg0() });
    for (x0, x1, z0, z1, hollow, door) in [(-15, -11, 2, 8, false, None), (-8, -4, 2, 8, true, Some((-6, 2))), (-1, 4, 2, 8, false, None), (7, 12, 2, 8, false, None), (-14, -10, -8, -2, false, None), (-7, -3, -8, -2, false, None), (0, 5, -8, -2, false, None), (8, 13, -8, -2, false, None)] {
        house(&mut w, x0, x1, z0, z1, hollow, door);
    }
    let by = super::spread_tests::place_bell(&mut w, super::spread_tests::Placing::Hung(63));
    let (mut w, ids) = town_at(w, 20, |i| (-22.5 + (i % 30) as f64 * 1.5, 18.5));
    for id in &ids {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) {
            if let Some(v) = m.vil.vox.as_mut() {
                std::sync::Arc::make_mut(v).bell = Some([0, by, 0]);
            }
        }
    }
    let sample = |w: &World| -> String {
        let rows: Vec<String> = ids
            .iter()
            .map(|id| {
                let b = w.entity_map[id].base();
                format!("[{:.2},{:.2},{:.0}]", b.x, b.z, b.yaw)
            })
            .collect();
        format!("[{}]", rows.join(","))
    };
    let phases = |w: &World| -> String { ids.iter().map(|id| phase(w, *id).to_string()).collect::<Vec<_>>().join(",") };
    let t0 = 24_000 + 6_000;
    run(&mut w, t0, 10);
    show(&mut w, show_kind::FESTIVAL, t0);
    let (mut a, mut b) = ((String::new(), String::new()), (String::new(), String::new()));
    for t in t0 + 10..t0 + 2_400 {
        run(&mut w, t, 1);
        if t == t0 + 1_000 {
            a = (sample(&w), phases(&w));
        }
        if t == t0 + 2_300 {
            b = (sample(&w), phases(&w));
        }
    }
    panic!("PROBE {{\"gather\":{},\"meal\":{},\"gather_phases\":\"{}\",\"meal_phases\":\"{}\"}} PHASES none", a.0, b.0, a.1, b.1);
}
