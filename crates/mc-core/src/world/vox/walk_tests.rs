//! VOX alpha 3, A3-2a tests: the long walk (the audit's F2 finding and its fix), the give-up with its hint, the bed (F3), the schedule offsets (F6).

use super::rules;
use super::*;
use crate::chunk::{Chunk, Section};
use crate::vox_ext::types::flag;
use crate::vox_ext::{VoxVillager, VoxWorld};
use std::sync::Arc;

pub(super) fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// Stone y 58..=60 over x, z in -64..64 (chunks -6..=6: an entity ticks only where the 65 x 65 columns around it are loaded), the overhaul on.
pub(super) fn flat(cfg: VoxConfig) -> World {
    let mut w = World::new(true);
    for cx in -6..=6 {
        for cz in -6..=6 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -64..64 {
        for z in -64..64 {
            for y in 58..=60 {
                put(&mut w, x, y, z, 1, 0);
            }
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(cfg))));
    w
}

/// A bed whose head is at `(x, 61, z)`, facing 0 (the foot at z - 1).
pub(super) fn bed(w: &mut World, x: i32, z: i32) {
    put(w, x, 61, z, 26, 8);
    put(w, x, 61, z - 1, 26, 0);
}

pub(super) fn spawn(w: &mut World, x: f64, z: f64, v: VoxVillager) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    m.vil.vox = Some(share(v));
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

pub(super) fn with_bed(x: i32, z: i32) -> VoxVillager {
    let mut v = VoxVillager::fresh(0);
    v.bed = Some([x, 61, z]);
    v
}

pub(super) fn vox_of(w: &World, id: u64) -> VoxVillager {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => (**m.vil.vox.as_ref().expect("a VOX villager")).clone(),
        _ => panic!("a mob"),
    }
}

pub(super) fn at(w: &World, id: u64) -> (f64, f64, f64) {
    let b = w.entity_map[&id].base();
    (b.x, b.y, b.z)
}

pub(super) fn run(w: &mut World, from: i64, ticks: i64) {
    for t in from..from + ticks {
        w.time = t;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
    }
}

pub(super) fn dist(a: (f64, f64, f64), x: f64, z: f64) -> f64 {
    ((a.0 - x).powi(2) + (a.2 - z).powi(2)).sqrt()
}

/// The audit's finding F2: the path search stops at the follow range of 16, so a target 35 blocks away has no path for `nav_move_to`; the VOX walk takes a step.
#[test]
fn a_target_beyond_the_follow_range_has_no_path_but_the_vox_walk_makes_one() {
    let mut w = flat(VoxConfig::default());
    let id = spawn(&mut w, -20.5, 0.5, VoxVillager::fresh(0));
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!() };
    // (the world ticks the mob out of the map; a settled one stands on the ground)
    m.base.on_ground = true;
    let safe = 3;
    let far = (15.5, 61.0, 0.5);
    assert!(!w.nav_move_to(&m.base, &m.living, &mut m.nav, far.0, far.1, far.2, 0.6, safe), "vanilla: 35 blocks is out of the follow range of 16");
    assert!(w.vox_walk_to(&m.base, &m.living, &mut m.nav, far, 0.6, safe), "a step towards it");
    let p = m.nav.path.as_ref().expect("a path");
    let last = p.nodes[p.length as usize - 1];
    assert!(last.0 >= -21 && last.0 <= -6, "the step is at most 14 blocks, towards the target: {last:?}");
    // within the follow range - 2 the walk is the direct one
    let near = (-8.5, 61.0, 0.5);
    assert!(w.vox_walk_to(&m.base, &m.living, &mut m.nav, near, 0.6, safe));
    let p = m.nav.path.as_ref().expect("a path");
    assert_eq!(p.nodes[p.length as usize - 1].0, -9);
}

#[test]
fn a_villager_40_blocks_from_its_bed_reaches_it_and_lies_down_by_13000() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 20, 0);
    let id = spawn(&mut w, -20.5, 0.5, with_bed(20, 0));
    run(&mut w, 11900, 1100);
    let v = vox_of(&w, id);
    assert!(dist(at(&w, id), 20.5, -0.5) <= 2.0, "{:?}", at(&w, id));
    assert!(v.flags & flag::SLEPT != 0, "{v:?}");
    assert!(v.flags & flag::SLEEPING_NOW != 0, "{v:?}");
    assert_eq!(w.get_block_metadata(20, 61, 0) & 4, 4, "the bed is occupied");
}

#[test]
fn a_walled_off_bed_is_given_up_with_the_hint_and_the_villager_stops_trying() {
    let mut w = flat(VoxConfig { walk_giveup: 100, schedule_offset: 0, ..Default::default() });
    bed(&mut w, 12, 0);
    // a sealed box of stone around the bed, 3 high
    for x in 9..=15 {
        for z in -4..=3 {
            if x == 9 || x == 15 || z == -4 || z == 3 {
                for y in 61..=63 {
                    put(&mut w, x, y, z, 1, 0);
                }
            }
        }
    }
    let id = spawn(&mut w, 0.5, 0.5, with_bed(12, 0));
    run(&mut w, 12000, 600);
    let v = vox_of(&w, id);
    assert!(v.flags & flag::UNREACH_BED != 0, "{v:?}");
    assert_eq!(v.flags & flag::SLEEPING_NOW, 0);
    // it stopped: no walk entry grows, and no VOX phase is running
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert!(m.goals.goals.iter().all(|(_, g)| !matches!(g, crate::entity::Goal::VoxSchedule { phase, .. } if *phase != schedule::PHASE_NONE)), "{:?}", m.goals.goals);
    // the dawn evaluation says why, and the day's flag is gone
    // (the clock hops through the night in steps under 1000 ticks: a bigger jump reads as a skipped night, which counts as slept)
    let mut t = 12600;
    while t < 23800 {
        t += 900;
        w.time = t;
        w.day_time = t;
        w.vox_tick();
    }
    run(&mut w, 23800, 400);
    let v = vox_of(&w, id);
    let row = v.report.iter().find(|r| r.need == Need::HomeBed).unwrap_or_else(|| panic!("a bed report: {v:?}"));
    assert_eq!((row.state, row.hint), (NeedState::Unmet, rules::hint::COULD_NOT_REACH_BED));
    assert_eq!(v.flags & flag::UNREACH_BED, 0);
}

#[test]
fn a_sleeper_is_in_the_bed_and_a_hit_wakes_it_for_the_night() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    run(&mut w, 12000, 300);
    let v = vox_of(&w, id);
    assert!(v.flags & flag::SLEEPING_NOW != 0, "{v:?}");
    let p = at(&w, id);
    assert!((p.0 - 3.5).abs() < 0.2 && p.1 > 61.4 && p.1 < 61.7 && p.2 > 2.4 && p.2 < 3.6, "{p:?}");
    assert_eq!(w.entity_map[&id].base().yaw, 90.0, "the yaw of a bed of direction 0");
    assert_eq!(w.get_block_metadata(3, 61, 3) & 4, 4);
    // a hit
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.damaged_timer = 10;
    }
    run(&mut w, 12300, 3);
    let v = vox_of(&w, id);
    assert_eq!(v.flags & flag::SLEEPING_NOW, 0, "{v:?}");
    assert!(v.flags & flag::WOKEN != 0);
    assert_eq!(w.get_block_metadata(3, 61, 3) & 4, 0, "the bed is free");
    // and it stays up the rest of the night
    run(&mut w, 12303, 200);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0);
}

/// A room with one block of air above the bed (a ceiling at bed + 2): the lying villager's eyes are in the ceiling, as a sleeping player's are, and
/// it takes no suffocation damage and is not woken by it.
#[test]
fn a_sleeper_under_a_low_ceiling_does_not_suffocate() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 3, 3);
    for x in -2..9 {
        for z in -2..9 {
            put(&mut w, x, 63, z, 1, 0);
        }
    }
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    let hp = |w: &World| match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.health,
        _ => panic!("a mob"),
    };
    let before = hp(&w);
    run(&mut w, 12000, 600);
    let v = vox_of(&w, id);
    assert!(v.flags & flag::SLEEPING_NOW != 0, "{v:?}");
    assert_eq!(v.flags & flag::WOKEN, 0, "{v:?}");
    assert_eq!(hp(&w), before, "no suffocation");
}

/// A broken bed: the villager is up and not drawn lying (activity back to idle, the sleeping flag gone).
#[test]
fn a_villager_whose_bed_is_gone_gets_up() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0);
    put(&mut w, 3, 61, 3, 0, 0);
    put(&mut w, 3, 61, 2, 0, 0);
    run(&mut w, 12300, 30);
    let v = vox_of(&w, id);
    assert_eq!(v.flags & flag::SLEEPING_NOW, 0, "{v:?}");
    assert_ne!(v.activity, crate::vox_ext::types::act::SLEEP, "{v:?}");
}

/// `schedule.offset` shifts the day with a wrap: a villager 400+ ticks ahead wakes before the clock turns, not all at tod 0.
#[test]
fn the_offset_wraps_so_an_early_villager_wakes_before_midnight_of_the_clock() {
    let mut w = flat(VoxConfig { schedule_offset: 500, ..Default::default() });
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    let uuid = (0..).map(|k| (0i64, k as i64)).find(|&u| rules::offset_of(u, 500) >= 400).expect("an early uuid");
    w.entity_map.get_mut(&id).unwrap().base_mut().uuid = uuid;
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0);
    // (the clock hops through the night in steps under 1000 ticks: a bigger jump reads as a skipped night)
    let mut t = 12300;
    while t + 900 <= 23100 {
        t += 900;
        w.time = t;
        w.day_time = t;
        w.vox_tick();
    }
    run(&mut w, t, 23850 - t);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0, "awake at 23850 (offset {})", rules::offset_of(uuid, 500));
}

#[test]
fn the_end_of_the_sleep_phase_wakes_the_sleeper() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0);
    // past midnight (the phase ends at 24000)
    run(&mut w, 24000 + 100, 40);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0);
    assert_eq!(w.get_block_metadata(3, 61, 3) & 4, 0);
}

#[test]
fn departures_spread_over_twice_the_offset_and_the_switch_off_shifts_nothing() {
    let cfg = VoxConfig::default();
    let mut lo = i32::MAX;
    let mut hi = i32::MIN;
    for i in 0..400i64 {
        let off = rules::offset_of((i * 7919 + 13, i.wrapping_mul(0x5DEECE66D) ^ 77), cfg.schedule_offset);
        assert!((-cfg.schedule_offset..=cfg.schedule_offset).contains(&off));
        // the first tick the villager is at work: the day's work start less its offset
        let depart = (0..24000).find(|t| rules::activity(&cfg, t + off) == rules::Activity::Work).expect("a work start");
        lo = lo.min(depart);
        hi = hi.max(depart);
    }
    assert!(hi - lo >= 1100 && hi - lo <= 1200, "{lo}..{hi}");
    assert_eq!(rules::offset_of((5, 9), 0), 0);
    // the same villager always gets the same offset
    assert_eq!(rules::offset_of((5, 9), 600), rules::offset_of((5, 9), 600));
}

#[test]
fn with_village_life_off_the_day_is_the_alpha_1_one() {
    let mut cfg = VoxConfig::default();
    cfg.parts.village_life = false;
    let mut w = flat(cfg);
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    // (alpha 1: the sleep phase starts at 12000 for everyone, at the tick: 11999 is none, so a goal started now would be asleep within a second or two)
    run(&mut w, 11990, 9);
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert!(m.goals.goals.iter().all(|(_, g)| !matches!(g, crate::entity::Goal::VoxSchedule { phase, .. } if *phase == schedule::PHASE_SLEEP)));
}
