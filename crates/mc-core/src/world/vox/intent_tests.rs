//! VOX AI-4 tests: the intent byte of the schedule goal (a carrier's CARRYING from pick-up to hand-over, NONE after the goal's stop) and the walking speed on an alarm.

use super::gear::gear_of;
use super::walk_tests::{bed, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::vox_ext::types::intent;
use crate::vox_ext::work::Store;

const KILN: [i32; 3] = [3, 61, 3];
const POST: [i32; 3] = [24, 61, 0];
/// Day 1: day 0 is a full moon, which moves everybody's clock.
const DAY1: i64 = 24_000;

fn nav_speed(w: &World, id: u64) -> f64 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.nav.speed,
        _ => panic!("a mob"),
    }
}

#[test]
fn vox_ai4_a_carrier_has_the_carrying_intent_from_pick_up_to_hand_over_and_none_after_the_goal_stops() {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, forge_armour: 1, forge_weapon: 1, ..Default::default() });
    let mut post = Store::new(Prof::Guard.id());
    for p in [ItemStack::new(299, 1, 0), ItemStack::new(300, 1, 0), ItemStack::new(272, 1, 0)] {
        post.put(9, &p);
    }
    w.vox.as_mut().unwrap().store_put(POST, Prof::Guard.id(), &ItemStack::new(299, 1, 0));
    w.vox.as_mut().unwrap().store_put(POST, Prof::Guard.id(), &ItemStack::new(300, 1, 0));
    w.vox.as_mut().unwrap().store_put(POST, Prof::Guard.id(), &ItemStack::new(272, 1, 0));
    put(&mut w, KILN[0], KILN[1], KILN[2], i32::from(Prof::Armorer.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Armorer;
    v.job = Some(KILN);
    v.level = 3;
    v.locked = true;
    let id = spawn(&mut w, 4.5, 4.5, v);
    let mut t = 6000;
    let (mut carried, mut seen_carry) = (0, false);
    let mut stray = 0;
    for _ in 0..3000 {
        run(&mut w, t, 1);
        t += 1;
        let v = vox_of(&w, id);
        match (v.carry.as_ref(), v.intent) {
            (Some(c), it) => {
                seen_carry = true;
                if it == intent::CARRYING {
                    carried += 1;
                }
                assert!(gear_of(c.id).is_some());
            }
            // a tick of lag at the hand-over is allowed, a lasting CARRYING without a stack is not
            (None, intent::CARRYING) => {
                stray += 1;
                assert!(stray <= 1, "CARRYING with empty hands at t {t}");
            }
            (None, _) => stray = 0,
        }
        if seen_carry && v.carry.is_none() && t > 6200 {
            break;
        }
    }
    assert!(seen_carry && carried > 20, "carried {carried} ticks");
    // the walk is over: the day turns to the free hours and the goal stops (nothing to pick)
    run(&mut w, 24_000 + 1000, 40);
    let v = vox_of(&w, id);
    assert_eq!((v.intent, v.nod), (intent::NONE, 0), "after the goal's stop");
}

#[test]
fn vox_ai4_an_alarm_makes_the_walk_to_bed_a_run() {
    let speed_of = |alarm: bool, tod: i64| {
        let cfg = VoxConfig { schedule_offset: 0, ..VoxConfig::default() };
        let mut w = flat(cfg);
        w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
        bed(&mut w, 30, 31);
        let id = spawn(&mut w, 0.5, 0.5, with_bed(30, 31));
        if alarm {
            w.vox.as_mut().unwrap().rt.alarm.insert(1, (tod + 600, 0));
        }
        run(&mut w, tod, 30);
        (nav_speed(&w, id), vox_of(&w, id).intent)
    };
    let (calm, it) = speed_of(false, DAY1 + 12_100);
    assert_eq!((calm, it), (0.6, intent::TO_BED));
    let (alarm, it) = speed_of(true, DAY1 + 12_100);
    assert_eq!((alarm, it), (0.85, intent::ALARM));
    let (late, _) = speed_of(false, DAY1 + 12_500);
    assert_eq!(late, 0.7, "late for bed");
    assert!(alarm > late && late > calm);
}

/// AI-4 (M5): the alarm of another village does not make this village's walkers run: the intent and the speed read the village the walker is in.
#[test]
fn vox_ai4_an_alarm_in_another_village_changes_nothing_here() {
    let tod = DAY1 + 12_100;
    let cfg = VoxConfig { schedule_offset: 0, ..VoxConfig::default() };
    let mut w = flat(cfg);
    {
        let v = w.vox.as_mut().unwrap();
        v.villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
        v.villages.push(VoxVillage { id: 2, center: (500, 61, 500), radius: 40, ..Default::default() });
        v.rt.alarm.insert(2, (tod + 600, 0));
    }
    bed(&mut w, 30, 31);
    let id = spawn(&mut w, 0.5, 0.5, with_bed(30, 31));
    run(&mut w, tod, 30);
    assert_eq!((nav_speed(&w, id), vox_of(&w, id).intent), (0.6, intent::TO_BED));
}

/// AI-4 (M6): only a work beat is a walk to work; a free-time or play beat carries no cue.
#[test]
fn vox_ai4_a_beat_is_a_walk_to_work_only_for_the_work_beat() {
    use super::schedule::{PHASE_BEAT, PHASE_WORK};
    assert_eq!(crate::world::vox::show::phase_intent(PHASE_BEAT, false, false), intent::NONE);
    assert_eq!(crate::world::vox::show::phase_intent(PHASE_WORK, false, false), intent::TO_WORK);
    assert_eq!(crate::world::vox::show::phase_intent(PHASE_BEAT, true, false), intent::ALARM);
}
