//! VOX places audit M1 tests (`docs/extensions/villagers/PLACES.md`, the sick rest): a villager at rest at its bed heals 1 health every 600 ticks (user 2026-11-24: "by the
//! next day they are full hp"), goes back to work above half its health, and heals nowhere else.

use super::super::rules::Activity;
use super::super::walk_tests::{put, run, vox_of};
use super::places_p34_tests as p;
use super::spread_tests::vox_and_base;
use super::*;
use crate::vox_ext::types::flag;

const BED: (i32, i32, i32) = (24, 61, 10);

fn health(w: &World, id: u64) -> f32 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.health,
        _ => unreachable!(),
    }
}

fn set_health(w: &mut World, id: u64, h: f32) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = h;
    }
}

#[test]
fn a_hurt_villager_heals_at_its_bed_returns_to_work_and_is_full_by_the_next_morning() {
    let (mut w, ids) = p::town(1);
    put(&mut w, BED.0, BED.1, BED.2, 26, 8);
    let id = ids[0];
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let day1 = 24_000;
    p::set_time(&mut w, day1 + 3_000);
    set_health(&mut w, id, 4.0);
    // the work hours: it rests at its bed and heals; 6 health take 3600 ticks, the walk home some more
    run(&mut w, day1 + 3_000, 5_500);
    let h = health(&w, id);
    assert!(h >= 10.0, "{h}: half health or more after 5500 ticks of rest");
    let v = vox_of(&w, id);
    assert!(v.flags & flag::HURT_NOW == 0, "no longer hurt");
    assert_eq!(w.vox_sick_pick(&cfg, &v, Activity::Work, 0), None, "back to work");
    assert!(h < 20.0, "{h}: not instantly full");
    // the night: it sleeps and keeps healing, full by the next morning
    run(&mut w, day1 + 8_500, 48_000 - (day1 + 8_500));
    assert_eq!(health(&w, id), 20.0, "full health the next day");
}

#[test]
fn a_villager_away_from_a_bed_does_not_heal() {
    // (no bed block in the world: the villager cannot claim one either)
    let (mut w, ids) = p::town(1);
    let id = ids[0];
    // no bed of its own: it is never at one
    let (_, mut v) = vox_and_base(&w, id);
    v.bed = None;
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.vox = Some(super::super::share(v));
    }
    p::set_time(&mut w, 27_000);
    set_health(&mut w, id, 4.0);
    run(&mut w, 27_000, 18_000);
    assert_eq!(health(&w, id), 4.0, "no bed, no healing, day or night");
}

#[test]
fn the_rest_beat_is_one_health_per_600_ticks_and_stops_while_an_alarm_rings() {
    let (mut w, ids) = p::town(1);
    let id = ids[0];
    let (e, v) = vox_and_base(&w, id);
    let ax = p::ctx(&w, id, v, 0);
    let mut l = LivingBase::new(20.0, 0.0, 0.0, 0.0, 1);
    let beat = 600 * 50 - e.id as i64;
    w.time = beat;
    l.health = 4.0;
    w.vox_rest_heal(&e, &mut l, &ax);
    assert_eq!(l.health, 5.0);
    w.time = beat + 1;
    w.vox_rest_heal(&e, &mut l, &ax);
    assert_eq!(l.health, 5.0, "off the beat");
    l.health = l.max_health - 0.5;
    w.time = beat + 600;
    w.vox_rest_heal(&e, &mut l, &ax);
    assert_eq!(l.health, l.max_health, "never above the maximum");
    // an alarm (a raid): the walk to the bed is a flight, not a rest
    let vid = w.vox.as_ref().unwrap().villages[0].id;
    w.vox.as_mut().unwrap().rt.alarm.insert(vid, (beat + 5_000, 0));
    l.health = 4.0;
    w.time = beat + 1_200;
    w.vox_rest_heal(&e, &mut l, &ax);
    assert_eq!(l.health, 4.0, "no healing while the alarm rings");
}
