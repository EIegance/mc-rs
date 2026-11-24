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
