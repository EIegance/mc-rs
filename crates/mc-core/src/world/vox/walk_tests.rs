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
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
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

/// The mobs in `order` ask for a walk to the same cell; the indices of those that got a path.
fn ask_walks(w: &mut World, mobs: &mut [crate::entity::PathMob], order: &[usize]) -> Vec<usize> {
    let mut granted = Vec::new();
    for &i in order {
        let m = &mut mobs[i];
        m.nav.path = None;
        if w.vox_walk_to(&m.base, &m.living, &mut m.nav, (-2.5, 61.0, 0.5), 0.6, 3) {
            granted.push(i);
        }
    }
    granted
}

/// A4-5: at most 2 new searches per village per tick, the refused ones are served first next tick (first refused, first served) and the wait is no lack of
/// progress for the give-up.
#[test]
fn a_village_starts_two_path_searches_a_tick_and_serves_the_refused_first() {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().expect("VOX").villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    let mut mobs = Vec::new();
    for i in 0..4 {
        let id = spawn(&mut w, -10.5, 0.5 + f64::from(i), VoxVillager::fresh(0));
        let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!() };
        m.base.on_ground = true;
        mobs.push(*m);
    }
    w.time = 1000;
    assert_eq!(ask_walks(&mut w, &mut mobs, &[0, 1, 2, 3]), vec![0, 1], "two searches; 2 and 3 are refused");
    w.time = 1001;
    // (a walker that asks first but was not refused before waits behind the two that were)
    assert_eq!(ask_walks(&mut w, &mut mobs, &[0, 3, 2]), vec![3, 2]);
    let walk = w.vox.as_ref().expect("VOX").rt.walks.get(&mobs[3].base.id).expect("a walk").clone();
    assert!(!walk.gave_up);
    w.time = 1002;
    assert_eq!(ask_walks(&mut w, &mut mobs, &[0]), vec![0], "nobody else asks: the budget is free");
}

#[test]
fn a_walker_outside_every_village_is_not_limited() {
    let mut w = flat(VoxConfig::default());
    w.time = 5;
    for i in 0..6u64 {
        assert!(w.vox_walk_grant(100 + i, -10.5, 0.5), "no village at all: walker {i}");
    }
    w.vox.as_mut().expect("VOX").villages.push(crate::vox_ext::VoxVillage { id: 1, center: (500, 61, 500), radius: 30, ..Default::default() });
    w.time = 6;
    for i in 0..6u64 {
        assert!(w.vox_walk_grant(100 + i, -10.5, 0.5), "a village far away: walker {i}");
    }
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
    // (day 0 is a full moon, which sends the village to bed early: alpha 5)
    let mut cfg = VoxConfig { moon_full_watch: false, ..VoxConfig::default() };
    cfg.parts.village_life = false;
    let mut w = flat(cfg);
    bed(&mut w, 3, 3);
    let id = spawn(&mut w, 1.5, 3.5, with_bed(3, 3));
    // (alpha 1: the sleep phase starts at 12000 for everyone, at the tick: 11999 is none, so a goal started now would be asleep within a second or two)
    run(&mut w, 11990, 9);
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert!(m.goals.goals.iter().all(|(_, g)| !matches!(g, crate::entity::Goal::VoxSchedule { phase, .. } if *phase == schedule::PHASE_SLEEP)));
}

/// AI-1: a 60 block walk keeps its path: a handful of searches (one per step of 14 blocks, not one per 40 ticks) and a steady heading.
#[test]
fn a_long_walk_arrives_with_few_searches_and_without_wobble() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 25, 0);
    let id = spawn(&mut w, -35.5, 0.5, with_bed(25, 0));
    let mut marks = Vec::new();
    for t in 11900..13400 {
        run(&mut w, t, 1);
        if t % 20 == 0 {
            marks.push(at(&w, id));
        }
    }
    assert!(dist(at(&w, id), 25.5, -0.5) <= 2.0, "{:?}", at(&w, id));
    let searches = w.vox.as_ref().expect("VOX").rt.path_budget.searches;
    // (a bound with room: the step of a long walk is the best of a few random candidates, so the count and the heading depend on the villager's random stream, which every
    // new draw of the day's code shifts; 8 start rows measured 9-11 searches and 2-4 turns on the merged tree. One search per 40 ticks would be 37.)
    assert!(searches <= 12, "{searches} path searches for a 60 block walk");
    // the heading of the 20-tick moves: a turn of more than 45 degrees is a wobble (the walk is a straight line on flat ground)
    let moves: Vec<(f64, f64)> = marks.windows(2).map(|p| (p[1].0 - p[0].0, p[1].2 - p[0].2)).filter(|m| m.0 * m.0 + m.1 * m.1 > 0.25).collect();
    let turns = moves.windows(2).filter(|p| {
        let c = (p[0].0 * p[1].0 + p[0].1 * p[1].1) / ((p[0].0.hypot(p[0].1)) * (p[1].0.hypot(p[1].1)));
        c < 0.7
    }).count();
    assert!(turns <= 5, "{turns} turns of the heading: {moves:?}");
}

/// AI-1: a given-up kind is left alone until its expiry and then tried again; another kind is not touched.
#[test]
fn a_given_up_bed_expires_and_the_other_kinds_are_not_blocked() {
    let sleeping = |w: &World, id| vox_of(w, id).flags & flag::SLEEPING_NOW != 0;
    // the meal given up: the bed is still walked to
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 8, 0);
    let id = spawn(&mut w, 0.5, 0.5, with_bed(8, 0));
    (w.time, w.day_time) = (11900, 11900);
    w.vox_unreach_set(id, walk::unreach::MEAL);
    run(&mut w, 11900, 1500);
    assert!(sleeping(&w, id), "{:?}", vox_of(&w, id));
    // the bed given up: it does not walk there until the expiry, and does then
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    bed(&mut w, 8, 0);
    let id = spawn(&mut w, 0.5, 0.5, with_bed(8, 0));
    (w.time, w.day_time) = (11900, 11900);
    w.vox_unreach_set(id, walk::unreach::BED);
    assert_eq!(w.vox_unreach_mask(id), walk::unreach::bit(walk::unreach::BED));
    let until = w.vox.as_ref().expect("VOX").rt.unreach[&id][walk::unreach::BED as usize];
    assert_eq!(until, 11900 + walk::unreach::RETRY);
    // (shortened: the pick of the late night is not what this test is about)
    w.vox.as_mut().expect("VOX").rt.unreach.get_mut(&id).expect("set")[walk::unreach::BED as usize] = 12500;
    run(&mut w, 11900, 590);
    assert!(!sleeping(&w, id), "{:?}", vox_of(&w, id));
    assert_ne!(w.vox_unreach_mask(id), 0);
    run(&mut w, 12490, 1500);
    assert_eq!(w.vox_unreach_mask(id), 0);
    assert!(sleeping(&w, id), "{:?}", vox_of(&w, id));
}

/// AI-1: a sealed bed is given up (the wall opens later): the villager tries again after the expiry and sleeps the same night, not the next day.
#[test]
fn a_blocked_bed_is_retried_after_the_expiry() {
    let mut w = flat(VoxConfig { walk_giveup: 100, schedule_offset: 0, ..Default::default() });
    bed(&mut w, 12, 0);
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
    assert!(vox_of(&w, id).flags & flag::UNREACH_BED != 0);
    assert!(w.vox_unreach_mask(id) & walk::unreach::bit(walk::unreach::BED) != 0);
    // the wall comes down at 12600 (a walk gets its normal patience back); the expiry (shortened to 12900) then lets it walk to the bed
    std::sync::Arc::make_mut(&mut w.vox.as_mut().expect("VOX").cfg).walk_giveup = 600;
    for x in 9..=15 {
        for z in -4..=3 {
            for y in 61..=63 {
                if x == 9 || x == 15 || z == -4 || z == 3 {
                    put(&mut w, x, y, z, 0, 0);
                }
            }
        }
    }
    w.vox.as_mut().expect("VOX").rt.unreach.get_mut(&id).expect("given up")[walk::unreach::BED as usize] = 12900;
    run(&mut w, 12600, 250);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0, "still given up");
    run(&mut w, 12850, 1500);
    assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0, "{:?} at {:?}", vox_of(&w, id), at(&w, id));
}

/// AI-1: the hurry rules (pure) and the late walker.
#[test]
fn the_pace_rises_on_the_alarm_and_in_the_rain() {
    assert_eq!(rules::hurry(0.6, false, false), 0.6);
    assert_eq!(rules::hurry(0.6, true, false), 0.85);
    assert_eq!(rules::hurry(0.6, true, true), 0.85);
    assert!((rules::hurry(0.6, false, true) - 0.7).abs() < 1e-9);
    assert_eq!(rules::hurry(1.0, true, true), 1.0);
}

/// AI-1: the stuck ladder follows `walk.giveup` (600: a sidestep from 100 ticks, the other side from 250).
#[test]
fn the_stuck_ladder_has_three_stages() {
    assert_eq!([0, 99, 100, 249, 250, 599].map(|i| walk::stage_of(i, 600)), [0, 0, 1, 1, 2, 2]);
}

/// Walls the bed (12, 0) in: a box of stone 3 high, no way in.
fn seal_bed_box(w: &mut World) {
    for x in 9..=15 {
        for z in -4..=3 {
            if x == 9 || x == 15 || z == -4 || z == 3 {
                for y in 61..=63 {
                    put(w, x, y, z, 1, 0);
                }
            }
        }
    }
}

/// VOX-LIFE F10: a blob of villagers walking to one unreachable cell (a sealed bed) re-searched every 20 ticks each until the give-up and used up the village's
/// 2 searches per tick. A failing target now backs off (20, 40, 80, 160 ticks), is given up after 4 failed searches and is remembered for the others.
#[test]
fn a_blob_walking_to_a_sealed_cell_does_not_burn_the_path_searches() {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    w.vox.as_mut().expect("VOX").villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    bed(&mut w, 12, 0);
    seal_bed_box(&mut w);
    for i in 0..12 {
        spawn(&mut w, -6.5 + f64::from(i % 4), -6.5 + f64::from(i / 4), with_bed(12, 0));
    }
    run(&mut w, 12000, 1200);
    let searches = w.vox.as_ref().expect("VOX").rt.path_budget.searches;
    // (measured: 241 searches before the F10 back-off, 66 after)
    assert!(searches <= 100, "path searches in the minute: {searches}");
}
