//! VOX places P6 tests: the guards' muster stands on the heart's seats (never the bell or its floor), and a hurt villager rests at its bed through the work hours.

use super::super::places::{Claim, Kind};
use super::super::rules::Activity;
use super::super::schedule::{PHASE_EVENT, PHASE_MUSTER};
use super::places_p34_tests as p;
use super::spread_tests::vox_and_base;
use super::*;
use crate::vox_ext::types::{duty, flag};

const BELL: (i32, i32, i32) = (0, 61, 0);

fn health(w: &World, id: u64) -> f32 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.health,
        _ => unreachable!(),
    }
}

#[test]
fn muster_guards_stand_on_distinct_heart_seats_away_from_the_bell() {
    let (mut w, ids) = p::town(8);
    p::set_time(&mut w, 24_000 + 12_500);
    let floor = p::floor_of(&mut w);
    let mut cells = Vec::new();
    for id in &ids {
        let (e, mut v) = vox_and_base(&w, *id);
        v.prof = Prof::Guard;
        let ax = p::ctx(&w, *id, v, 0);
        let c = w.vox_goto(&e, &ax, PHASE_MUSTER, BELL).expect("a muster seat");
        let cell = [c.0, c.1, c.2];
        assert!(cell != [0, 61, 0] && cell != floor, "{cell:?} is the bell or its floor");
        assert!(p::d_bell(cell) >= 3.0, "{cell:?} crowds the bell");
        assert!(matches!(w.place_of(*id), Some((k, Claim::Seat { .. })) if k.kind == Kind::Heart), "a heart seat");
        assert!(!cells.contains(&c), "seat {c:?} given twice");
        cells.push(c);
    }
}

#[test]
fn a_hurt_villager_rests_at_its_bed_through_the_work_hours_and_heals_no_faster() {
    let (mut w, ids) = p::town(2);
    p::set_time(&mut w, 24_000 + 3_000);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let bed = (24, 61, 10);
    let ev = super::super::walk::unreach::bit(super::super::walk::unreach::EVENT);
    let sick = |w: &World, edit: &dyn Fn(&mut VoxVillager), act: Activity, blocked: u8| {
        let (_, mut v) = vox_and_base(w, ids[0]);
        edit(&mut v);
        w.vox_sick_pick(&cfg, &v, act, blocked)
    };
    let hurt = |v: &mut VoxVillager| v.flags |= flag::HURT_NOW;
    assert_eq!(sick(&w, &hurt, Activity::Work, 0), Some((PHASE_EVENT, bed)));
    assert_eq!(sick(&w, &|_| {}, Activity::Work, 0), None, "a well villager works");
    assert_eq!(sick(&w, &hurt, Activity::Wander, 0), None, "only the work hours");
    assert_eq!(sick(&w, &hurt, Activity::Work, ev), None, "a given-up walk home");
    assert_eq!(
        sick(&w, &|v| {
            hurt(v);
            v.bed = None;
        }, Activity::Work, 0),
        None,
        "no bed, no rest"
    );
    assert_eq!(
        sick(&w, &|v| {
            hurt(v);
            v.prof = Prof::Guard;
            v.duty = duty::ON;
        }, Activity::Work, 0),
        None,
        "a guard on duty"
    );
    // no healing of its own: a hurt villager's health is the same after a minute at rest
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&ids[1]) {
        m.living.health = m.living.max_health * 0.25;
    }
    let before = health(&w, ids[1]);
    let t = w.time;
    super::super::walk_tests::run(&mut w, t, 1200);
    let after = health(&w, ids[1]);
    assert!(after <= before + 1.0, "{before} -> {after}: vanilla regeneration only");
}

// ---- places audit 2026-11-24 (`places-audit-1124.md`): S2 a muster seat that is lost, S3 a full heart, S5 life and work off, S6 a rope with no seat ----

const BELLA: [i32; 3] = [0, 61, 0];

fn guard_goto(w: &mut World, id: u64, phase: u8) -> Option<(i32, i32, i32)> {
    let (e, mut v) = vox_and_base(w, id);
    v.prof = Prof::Guard;
    let ax = p::ctx(w, id, v, 0);
    w.vox_goto(&e, &ax, phase, BELL)
}

/// Leaves the heart `n` seats (the first ones of every centre's order).
fn shrink_heart(w: &mut World, n: usize) {
    let vp = w.vox.as_mut().unwrap().rt.places.villages.get_mut(&super::super::plaza::plaza_key(BELLA)).unwrap();
    let a = vp.anchors.iter_mut().find(|a| a.key.kind == Kind::Heart).unwrap();
    a.seats.truncate(n);
    a.dead.truncate(n);
    for o in &mut a.by_centre {
        o.retain(|s| (*s as usize) < n);
    }
}

fn holds_heart(w: &World, id: u64) -> bool {
    matches!(w.place_of(id), Some((k, Claim::Seat { .. })) if k.kind == Kind::Heart)
}

/// S3: the heart is full of ones that came to the gathering: the muster takes an outer seat from one of them; when every seat is a guard's, the next guard lines up at the bell
/// like before the places, never stands nowhere.
#[test]
fn audit_s3_a_full_heart_still_musters_and_a_muster_with_no_seat_lines_up_at_the_bell() {
    let (mut w, ids) = p::town(6);
    p::set_time(&mut w, 24_000 + 12_500);
    assert!(guard_goto(&mut w, ids[0], PHASE_MUSTER).is_some());
    w.place_release(ids[0]);
    shrink_heart(&mut w, 2);
    let vk = super::super::plaza::plaza_key(BELLA);
    let heart = super::super::places::AnchorKey { kind: Kind::Heart, at: BELLA };
    for id in [ids[1], ids[2]] {
        assert!(matches!(w.place_claim(vk, id, heart, super::super::places::Prio::Social, 0, 0), Claim::Seat { .. }));
    }
    let c = guard_goto(&mut w, ids[3], PHASE_MUSTER).expect("a seat for the muster");
    assert!(c != BELL && holds_heart(&w, ids[3]), "{c:?}");
    assert_eq!([ids[1], ids[2]].iter().filter(|i| holds_heart(&w, **i)).count(), 1, "one gatherer gave its seat up");
    let c = guard_goto(&mut w, ids[4], PHASE_MUSTER).expect("a seat for the muster");
    assert!(c != BELL && holds_heart(&w, ids[4]) && holds_heart(&w, ids[3]), "{c:?}");
    // every seat is a guard's now
    assert_eq!(guard_goto(&mut w, ids[5], PHASE_MUSTER), Some(BELL), "no seat: the line-up at the bell");
    assert!(w.place_of(ids[5]).is_none());
}

/// S5: with village life and village work both off the muster does not use the places: the guards go to the bell.
#[test]
fn audit_s5_the_muster_uses_no_places_with_life_and_work_off() {
    let (mut w, ids) = p::town(3);
    p::set_time(&mut w, 24_000 + 12_500);
    let mut cfg = (*w.vox.as_ref().unwrap().cfg).clone();
    cfg.parts.village_life = false;
    cfg.parts.work = false;
    w.vox.as_mut().unwrap().cfg = std::sync::Arc::new(cfg);
    for id in &ids {
        assert_eq!(guard_goto(&mut w, *id, PHASE_MUSTER), Some(BELL));
        assert!(w.place_of(*id).is_none());
    }
    assert!(w.vox.as_ref().unwrap().rt.places.villages.is_empty(), "no table of places was built");
}

/// S6: a bell with no standable cell beside its floor has a rope with no seat: the ringer walks to the floor like before the places, its goal starts.
#[test]
fn audit_s6_a_rope_with_no_seat_still_rings() {
    let (mut w, ids) = p::town(4);
    p::set_time(&mut w, 24_000 + 14_000);
    let bed = [30, 61, 12];
    w.vox_alarm_set_ringer(1, Some(bed));
    let now = w.time;
    w.vox.as_mut().unwrap().rt.alarm.insert(1, (now + 600, now + 2000));
    let goto = |w: &mut World| {
        let (e, mut v) = vox_and_base(w, ids[0]);
        v.bed = Some(bed);
        let ax = p::ctx(w, ids[0], v, 0);
        w.vox_event_goto(&e, &ax, BELL)
    };
    assert!(goto(&mut w).is_some_and(|c| c != BELL), "a rope seat");
    w.place_release(ids[0]);
    let vp = w.vox.as_mut().unwrap().rt.places.villages.get_mut(&super::super::plaza::plaza_key(BELLA)).unwrap();
    let a = vp.anchors.iter_mut().find(|a| a.key.kind == Kind::Rope).expect("the rope");
    a.seats.clear();
    a.dead.clear();
    a.by_centre = vec![Vec::new()];
    assert_eq!(goto(&mut w), Some(BELL), "no seat at the rope: the walk to the bell's floor");
}

/// S2: a muster seat the guard cannot reach is changed for another outer seat of the heart (the walk's give-up); the new seat is an outer one again.
#[test]
fn audit_s2_a_lost_muster_seat_is_changed_for_another_outer_seat() {
    let (mut w, ids) = p::town(3);
    p::set_time(&mut w, 24_000 + 12_500);
    let c = guard_goto(&mut w, ids[0], PHASE_MUSTER).expect("a seat");
    let (e, _) = vox_and_base(&w, ids[0]);
    let moved = w.place_shuffle(&e).expect("another seat");
    assert!(moved != [c.0, c.1, c.2] && p::d_bell(moved) >= 3.0, "{moved:?}");
    assert!(matches!(w.place_of(ids[0]), Some((k, Claim::Seat { cell, .. })) if k.kind == Kind::Heart && cell == moved));
    // after the hold ran out (the TTL) the goal's refresh asks for a muster seat again
    w.place_release(ids[0]);
    assert!(guard_goto(&mut w, ids[0], PHASE_MUSTER).is_some_and(|c| c != BELL));
}
