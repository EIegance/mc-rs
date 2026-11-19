//! VOX alpha 5, A5-6 tests (`day.rs`, `eval.rs`, `trade.rs`): trade XP and the building that unlocks each level, the profession's hours, the moon week, the elder, the child
//! that follows a worker, the duty of the day, slower-growing babies. Each has its control run with the switch off (the alpha-4 behaviour).

use super::chain_tests::{half_set, post_with, stack, store_ids, village, KILN, POST};
use super::schedule::{PHASE_BEAT, PHASE_DELIVER, PHASE_EVENT, PHASE_GATHER, PHASE_MEAL, PHASE_NONE, PHASE_PLAZA, PHASE_SLEEP, PHASE_WORK};
use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::{act, flag, VoxOffer};
use crate::vox_ext::work::{self, DayDuty};
use crate::vox_ext::{beats as b, VoxVillager};
use mc_backports::ids;

fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, ..Default::default() }
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("day", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

fn set_age(w: &mut World, id: u64, age: i32) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.age = age;
    }
}

fn level_up_countdown(w: &World, id: u64) -> i32 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.vil.level_up_countdown,
        _ => 0,
    }
}

fn offer(tier: u8) -> VoxOffer {
    VoxOffer { a: ItemStack::new(296, 20, 0), b: None, r: ItemStack::new(388, 1, 0), uses: 0, max: 7, tier }
}

// ---- trade XP -------------------------------------------------------------------------------------------------------------------------------------------------

fn trader(cfg: VoxConfig, level: i32, xp: i32, need_bits: u32) -> (World, u64) {
    let mut w = flat(cfg);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.level = level;
    v.xp = xp;
    v.need_bits = need_bits as i32;
    v.offers = vec![offer(1), offer(3)];
    let id = spawn(&mut w, 0.5, 0.5, v);
    (w, id)
}

#[test]
fn a5_6_trades_give_xp_by_tier_and_the_close_of_the_screen_levels_up() {
    let (mut w, id) = trader(cfg0(), 1, 0, rules::required_mask(2));
    w.villager_trade(id, 0);
    assert_eq!((vox_of(&w, id).xp, vox_of(&w, id).level), (2, 1), "a tier-1 offer: 2 XP");
    w.villager_trade(id, 1);
    // a tier-3 offer is 10 XP, which would make 12: 10 XP is level 2's threshold and the needs of level 2 were met: the countdown of the close runs, then the level comes with the new offers
    assert_eq!(vox_of(&w, id).xp, 10, "held at the threshold of the next level");
    assert_eq!(level_up_countdown(&w, id), 40);
    run(&mut w, 3100, 38);
    assert_eq!(vox_of(&w, id).level, 1, "not before the 40 ticks");
    run(&mut w, 3138, 6);
    let v = vox_of(&w, id);
    assert_eq!(v.level, 2);
    assert!(v.xp >= 10 && v.locked);
}

#[test]
fn a5_6_xp_keeps_filling_when_the_building_is_missing_and_the_level_waits() {
    // the needs of level 2 are not met: the bar fills to the threshold and stays, no countdown, no level
    let (mut w, id) = trader(cfg0(), 1, 0, 0);
    for _ in 0..8 {
        w.villager_trade(id, 1);
    }
    assert_eq!(vox_of(&w, id).xp, 10);
    assert_eq!(level_up_countdown(&w, id), 0);
    run(&mut w, 3100, 80);
    assert_eq!(vox_of(&w, id).level, 1);
}

#[test]
fn a5_6_without_trade_xp_trading_gives_nothing() {
    let (mut w, id) = trader(VoxConfig { levels_trade_xp: false, ..cfg0() }, 1, 0, rules::required_mask(2));
    w.villager_trade(id, 1);
    assert_eq!((vox_of(&w, id).xp, level_up_countdown(&w, id)), (0, 0));
    let mut c = cfg0();
    c.parts.work = false;
    let (mut w, id) = trader(c, 1, 0, rules::required_mask(2));
    w.villager_trade(id, 1);
    assert_eq!((vox_of(&w, id).xp, level_up_countdown(&w, id)), (0, 0), "off with vox-village-work: the alpha-4 levels");
}

#[test]
fn a5_6_a_villager_with_no_trades_is_not_on_xp() {
    assert!(!rules::xp_mode(&cfg0(), Prof::Consul) && !rules::xp_mode(&cfg0(), Prof::Nitwit) && !rules::xp_mode(&cfg0(), Prof::Unemployed));
    assert!(rules::xp_mode(&cfg0(), Prof::Guard) && rules::xp_mode(&cfg0(), Prof::Farmer));
}

#[test]
fn k2_level_five_by_trade_xp_queues_the_masters_day() {
    let cfg = cfg0();
    let (mut w, id) = trader(cfg.clone(), 4, crate::vox_ext::work::level_xp(&cfg, 5), rules::required_mask(5));
    super::chain_tests::village(&mut w, 1, 0);
    w.vox.as_mut().unwrap().villages[0].happiness = 100;
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 40;
    w.villager_trade(id, 0);
    run(&mut w, 3100, 60);
    let v = vox_of(&w, id);
    assert_eq!(v.level, 5, "the close of the trade screen levels it up");
    let due = w.vox.as_ref().unwrap().villages[0].life.due.expect("the master's day is due");
    assert_eq!((due.kind, due.star), (crate::vox_ext::moments::kind::MASTER, w.entity_map[&id].base().uuid));
}

// ---- the day frame ------------------------------------------------------------------------------------------------------------------------------------------

fn worker(w: &mut World, prof: Prof, level: i32, job: [i32; 3], bell: Option<[i32; 3]>, x: f64, z: f64) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.prof = prof;
    v.level = level;
    v.locked = true;
    v.job = Some(job);
    v.bell = bell;
    spawn(w, x, z, v)
}

#[test]
fn a5_6_the_fisherman_is_up_first_and_the_librarian_starts_late() {
    let mut w = flat(cfg0());
    put(&mut w, 8, 61, 0, ids::BARREL as i32, 0);
    put(&mut w, 8, 61, 6, i32::from(Prof::Librarian.workstation().expect("a workstation")), 0);
    let f = worker(&mut w, Prof::Fisherman, 1, [8, 61, 0], None, 4.5, 0.5);
    let l = worker(&mut w, Prof::Librarian, 1, [8, 61, 6], None, 4.5, 6.5);
    run(&mut w, 700, 30);
    assert_eq!((phase(&w, f), phase(&w, l)), (PHASE_WORK, PHASE_NONE), "at 700 the fisherman works, the librarian is not up");
    run(&mut w, 3000, 30);
    assert_eq!(phase(&w, l), PHASE_WORK, "at 3000 the librarian starts");
    // control: the hours off the schedule (both start at the village's 2000)
    let mut w = flat(VoxConfig { hours_early_start: 2000, hours_late_start: 2000, ..cfg0() });
    put(&mut w, 8, 61, 0, ids::BARREL as i32, 0);
    let f = worker(&mut w, Prof::Fisherman, 1, [8, 61, 0], None, 4.5, 0.5);
    run(&mut w, 700, 30);
    assert_eq!(phase(&w, f), PHASE_NONE);
}

#[test]
fn a5_6_the_new_moon_is_a_rest_day_and_the_full_moon_sends_everyone_home_early() {
    let farmer_at = |d: i64, t: i64, cfg: VoxConfig| -> u8 {
        let mut w = flat(cfg);
        put(&mut w, 6, 61, 0, ids::COMPOSTER as i32, 0);
        put(&mut w, 0, 62, 0, 1, 0);
        put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
        bed(&mut w, 20, 0);
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Farmer;
        v.job = Some([6, 61, 0]);
        v.bell = Some([0, 61, 0]);
        v.bed = Some([20, 61, 0]);
        let id = spawn(&mut w, 3.5, 0.5, v);
        run(&mut w, d * 24000 + t, 40);
        phase(&w, id)
    };
    // day 1: ordinary, 7000 is work; day 4: the new moon, work ended at 6000, so 7000 is the gathering
    assert_eq!(farmer_at(1, 7000, cfg0()), PHASE_WORK);
    assert!(matches!(farmer_at(4, 7000, cfg0()), PHASE_GATHER | super::schedule::PHASE_PLAZA), "the gathering (the meeting area when there is one)");
    assert_eq!(farmer_at(4, 5000, cfg0()), PHASE_WORK, "the morning is still work");
    assert_eq!(farmer_at(4, 7000, VoxConfig { moon_rest_day: false, ..cfg0() }), PHASE_WORK, "off: no rest day");
    let mut off = cfg0();
    off.parts.work = false;
    assert_eq!(farmer_at(4, 7000, off), PHASE_WORK, "off with vox-village-work");
    // day 1 at 11000 is the evening meal; the full moon (day 0 / 8) has the village asleep by then
    // (VOX-LIFE: the meal is held on the meeting area's spots like the gathering, not at the bell)
    assert_eq!(farmer_at(1, 11_000, cfg0()), super::schedule::PHASE_PLAZA);
    assert_eq!(farmer_at(8, 11_000, cfg0()), PHASE_SLEEP);
    assert_eq!(farmer_at(8, 11_000, VoxConfig { moon_full_watch: false, ..cfg0() }), super::schedule::PHASE_PLAZA, "off: the plain evening");
}

#[test]
fn a5_6_a_master_is_an_elder_who_sits_at_the_gathering() {
    let mk = |level: i32, cfg: VoxConfig| -> (u8, u8) {
        let mut w = flat(cfg);
        put(&mut w, 8, 61, 0, ids::COMPOSTER as i32, 0);
        put(&mut w, 0, 62, 0, 1, 0);
        put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
        let id = worker(&mut w, Prof::Farmer, level, [8, 61, 0], Some([0, 61, 0]), 2.5, 0.5);
        // (VOX-LIFE: the elder walks to its group's spot in the meeting area and sits there)
        run(&mut w, 7500, 500);
        (phase(&w, id), vox_of(&w, id).activity)
    };
    assert_eq!(mk(4, cfg0()).0, PHASE_WORK, "an ordinary day: still at work at 7500");
    let (ph, act_now) = mk(5, cfg0());
    assert_eq!(ph, super::schedule::PHASE_PLAZA, "an elder's work ends at 7000");
    assert_eq!(act_now, act::SIT, "and it sits");
    let mut c = cfg0();
    c.parts.work = false;
    assert_eq!(mk(5, c).0, PHASE_WORK, "off with vox-village-work: no elder");
}

// ---- children, duties, babies ---------------------------------------------------------------------------------------------------------------------------------

fn shadow_days(id_seed: u64) -> (Vec<i64>, Vec<i64>) {
    // the ordinary days of the moon week (not 0 and 4), split by the child's hash (a villager without a uuid keys on its entity id, `rules::vox_key`)
    let uh = b::uuid_hash((id_seed as i64 ^ 0x1D8E_4E27, 0x5851_F42D));
    let (mut yes, mut no) = (vec![], vec![]);
    for d in [1i64, 2, 3, 5, 6, 7] {
        if work::duty_of_day(Prof::Unemployed, true, uh, d) == DayDuty::Shadow {
            yes.push(d);
        } else {
            no.push(d);
        }
    }
    (yes, no)
}

fn child_world(cfg: VoxConfig) -> (World, u64) {
    let mut w = flat(cfg);
    put(&mut w, 14, 61, 0, ids::BARREL as i32, 0);
    let _worker = worker(&mut w, Prof::Fisherman, 2, [14, 61, 0], None, 12.5, 0.5);
    let id = spawn(&mut w, 2.5, 0.5, VoxVillager::fresh(-1));
    set_age(&mut w, id, -24000);
    player(&mut w, 6.5, 0.5);
    (w, id)
}

#[test]
fn a5_6_a_child_follows_a_worker_on_its_shadow_days_only() {
    let (_, probe) = child_world(cfg0());
    let (yes, no) = shadow_days(probe);
    let (yes, no) = (yes.first().copied().expect("a shadow day in the week"), no.first().copied().expect("a play day in the week"));
    let run_day = |d: i64, cfg: VoxConfig| -> (u8, f64) {
        let (mut w, id) = child_world(cfg);
        assert_eq!(id, probe, "the child's id (its hash) is the same in every run");
        run(&mut w, d * 24000 + 7000, 200);
        (phase(&w, id), dist(at(&w, id), 14.5, 0.5))
    };
    let (ph, d) = run_day(yes, cfg0());
    assert_eq!(ph, PHASE_BEAT, "on a shadow day the child is on a beat");
    assert!(d < 6.0, "on its way to the worker's station (12 blocks away at the start), {d}");
    assert_ne!(run_day(no, cfg0()).0, PHASE_BEAT, "on a play day it is not (7000 is outside the play windows)");
    let mut off = cfg0();
    off.parts.work = false;
    assert_ne!(run_day(yes, off).0, PHASE_BEAT, "off with vox-village-work");
}

#[test]
fn a5_6_a_child_with_nobody_watching_has_the_plain_day() {
    let mut w = flat(cfg0());
    put(&mut w, 14, 61, 0, ids::BARREL as i32, 0);
    worker(&mut w, Prof::Fisherman, 2, [14, 61, 0], None, 12.5, 0.5);
    let id = spawn(&mut w, 2.5, 0.5, VoxVillager::fresh(-1));
    set_age(&mut w, id, -24000);
    let (yes_id, _) = shadow_days(id);
    let d = yes_id.first().copied().expect("a shadow day in the week");
    run(&mut w, d * 24000 + 7000, 60);
    assert_ne!(phase(&w, id), PHASE_BEAT, "no player in range: no show");
}

#[test]
fn a5_6_the_duty_of_the_day_sends_a_worker_to_another_station_in_the_last_slot() {
    let mk = |t: i64, cfg: VoxConfig| -> (u8, f64) {
        let mut w = flat(cfg);
        put(&mut w, 10, 61, 0, ids::STONECUTTER as i32, 0);
        put(&mut w, 10, 61, 14, ids::BARREL as i32, 0);
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Mason;
        v.job = Some([10, 61, 0]);
        v.flags |= flag::WORKED;
        let id = spawn(&mut w, 8.5, 0.5, v);
        player(&mut w, 6.5, 0.5);
        run(&mut w, t, 40);
        (phase(&w, id), dist(at(&w, id), 10.5, 14.5))
    };
    let c = VoxConfig { beats_slot_ticks: 600, ..cfg0() };
    // the mason's duty is the wall walk every day; before the last slot (8400 on) it stays at its stonecutter
    assert_eq!(mk(5000, c.clone()).0, PHASE_WORK);
    let (ph, _) = mk(8500, c.clone());
    assert_eq!(ph, PHASE_BEAT, "in the last slot of the work window it visits another station");
    let mut off = c.clone();
    off.parts.work = false;
    assert_eq!(mk(8500, off).0, PHASE_WORK, "off with vox-village-work");
    // without the worked flag there is no round
    let mut w = flat(c);
    put(&mut w, 10, 61, 0, ids::STONECUTTER as i32, 0);
    put(&mut w, 10, 61, 14, ids::BARREL as i32, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Mason;
    v.job = Some([10, 61, 0]);
    let id = spawn(&mut w, 8.5, 0.5, v);
    player(&mut w, 6.5, 0.5);
    run(&mut w, 8500, 5);
    assert_ne!(phase(&w, id), PHASE_BEAT, "a round comes after the day's work");
}

#[test]
fn a5_6_babies_take_longer_to_grow_up() {
    let mut w = flat(cfg0());
    // (K1, children: 54000 is the full pace, 45 min; `vox_ext::kids` slows it by the village)
    assert_eq!(w.vox_baby_age(), -54000);
    let id = w.vox_spawn_baby(1.5, 61.0, 1.5, VoxVillager::fresh(-1)).expect("a baby");
    match &w.entity_map[&id] {
        Entity::PathMob(m) => assert_eq!(m.age, -54000),
        _ => panic!("a mob"),
    }
    let mut c = cfg0();
    c.parts.work = false;
    let mut w = flat(c);
    assert_eq!(w.vox_baby_age(), -24000, "off: 1.6.4's 24000");
    let id = w.vox_spawn_baby(1.5, 61.0, 1.5, VoxVillager::fresh(-1)).expect("a baby");
    match &w.entity_map[&id] {
        Entity::PathMob(m) => assert_eq!(m.age, -24000),
        _ => panic!("a mob"),
    }
    // no VOX at all: the 1.6.4 value
    assert_eq!(World::new(true).vox_baby_age(), -24000);
}

#[test]
fn a5_6_guards_sleep_in_after_a_full_moon() {
    let w = |day: i64, tod: i64| {
        let mut w = flat(cfg0());
        w.day_time = day * 24000 + tod;
        w
    };
    let c = cfg0();
    assert!(w(1, 6000).vox_guard_asleep(&c, 6000), "the morning after the full moon of day 0");
    assert!(!w(1, 7000).vox_guard_asleep(&c, 7000));
    assert!(!w(2, 6000).vox_guard_asleep(&c, 6000), "an ordinary morning: up at 5000");
    assert!(w(2, 3000).vox_guard_asleep(&c, 3000));
    let mut off = cfg0();
    off.parts.work = false;
    assert!(!w(1, 6000).vox_guard_asleep(&off, 6000));
}

/// Day 1 is an ordinary day (day 0 is a full moon: the village is in bed early).
const DAY1: i64 = 24_000;

// ---- AI-3: commitment and ETA in the pick -----------------------------------------------------------------------------------------------------------------------

/// An armorer at `x` with the helmet in its hands on the way to the post (its bed at (10, 0)).
fn ai3_carrier(w: &mut World, x: f64) -> u64 {
    put(w, KILN[0], KILN[1], KILN[2], i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Armorer;
    v.job = Some(KILN);
    v.level = 3;
    v.locked = true;
    v.flags |= flag::WORKED;
    v.carry = Some(stack(302, 0));
    v.to = Some(POST);
    v.bed = Some([10, 61, 0]);
    spawn(w, x, 0.5, v)
}

/// A run-length summary of a phase list, for failure messages.
fn ai3_rle(ph: &[u8]) -> String {
    let mut out: Vec<(u8, usize)> = Vec::new();
    for &p in ph {
        match out.last_mut() {
            Some(l) if l.0 == p => l.1 += 1,
            _ => out.push((p, 1)),
        }
    }
    out.iter().map(|(p, n)| format!("{p}x{n}")).collect::<Vec<_>>().join(" ")
}

fn ai3_phases(w: &mut World, id: u64, from: i64, ticks: i64) -> Vec<u8> {
    (from..from + ticks)
        .map(|t| {
            run(w, t, 1);
            phase(w, id)
        })
        .collect()
}

#[test]
fn ai3_a_carrier_keeps_its_delivery_through_the_start_of_the_meal_until_the_hand_over() {
    let mut w = flat(cfg0());
    village(&mut w, 1, 0);
    post_with(&mut w, &half_set());
    let id = ai3_carrier(&mut w, -10.5);
    let mut done = None;
    for t in DAY1 + 10_900..DAY1 + 11_400 {
        run(&mut w, t, 1);
        if store_ids(&w, POST).iter().any(|s| s.0 == 302) {
            done = Some(t);
            break;
        }
        if t >= 10_930 {
            assert_eq!(phase(&w, id), PHASE_DELIVER, "tick {t}: the stack is still in the hands (the meal starts at 11000)");
        }
    }
    let done = done.expect("the helmet reaches the post");
    assert!(done > DAY1 + 11_000, "the walk was long enough to cross the start of the meal (done at {done})");
    assert!(vox_of(&w, id).to.is_none() && vox_of(&w, id).carry.is_none());
}

#[test]
fn ai3_no_new_delivery_starts_in_the_evening_meal() {
    let started = |t0: i64| {
        let mut w = flat(cfg0());
        village(&mut w, 1, 0);
        post_with(&mut w, &half_set());
        let id = ai3_carrier(&mut w, 4.5);
        {
            let v = w.vox.as_mut().expect("VOX");
            v.store_put(KILN, Prof::Armorer.id(), &stack(302, 0));
        }
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            let v = m.vil.vox.as_mut().expect("VOX villager");
            let v = std::sync::Arc::make_mut(v);
            (v.carry, v.to) = (None, None);
        }
        ai3_phases(&mut w, id, DAY1 + t0, 300).contains(&PHASE_DELIVER)
    };
    // (a fresh walk starts in the villager's own work window only: the frame gate of the alpha 5 audit, which also keeps it out of the meal)
    assert!(started(6_000), "control: a producer with a piece in its store delivers in its work window");
    assert!(!started(11_100), "in the meal it does not leave the table");
}

fn ai3_bell_world() -> World {
    let mut w = flat(cfg0());
    put(&mut w, 0, 62, 0, 1, 0);
    put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
    w
}

fn ai3_walker(w: &mut World, x: f64) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.bell = Some([0, 61, 0]);
    v.bed = Some([10, 61, 0]);
    spawn(w, x, 0.5, v)
}

/// The blocks a villager walks per tick at the schedule pace, measured: `rules::PACE` has to be of this size.
#[test]
fn ai3_the_pace_constant_is_the_measured_walking_speed() {
    let mut w = ai3_bell_world();
    let id = ai3_walker(&mut w, -45.5);
    // (VOX-LIFE: the meal is held on the meeting area, not at the bell: the time between two points of the straight walk east, 20 blocks apart)
    let (mut from, mut to) = (0, 0);
    for t in DAY1 + 11_000..DAY1 + 11_800 {
        run(&mut w, t, 1);
        let x = at(&w, id).0;
        if from == 0 && x >= -35.5 {
            from = t - DAY1 - 11_000;
        }
        if to == 0 && x >= -15.5 {
            to = t - DAY1 - 11_000;
            break;
        }
    }
    let ticks = to - from;
    assert!(from > 0 && ticks > 0, "it walked 20 blocks towards the area");
    let speed = 20.0 / ticks as f64;
    assert!(speed > 0.5 * rules::PACE && speed < 2.0 * rules::PACE, "measured {speed} blocks per tick in {ticks} ticks, PACE {}", rules::PACE);
}

#[test]
fn ai3_a_villager_80_blocks_from_the_bell_100_ticks_before_the_gathering_ends_goes_on_to_the_meal() {
    let mut w = ai3_bell_world();
    let far = ai3_walker(&mut w, -59.5);
    let near = ai3_walker(&mut w, 9.5);
    let (mut far_ph, mut near_ph) = (Vec::new(), Vec::new());
    for t in DAY1 + 10_900..DAY1 + 11_000 {
        run(&mut w, t, 1);
        far_ph.push(phase(&w, far));
        near_ph.push(phase(&w, near));
    }
    // (VOX-LIFE: the gathering and the meal are both the meeting area's spots; the skip to the meal's pick is `rules::eta_skip`'s, tested there)
    assert!(far_ph.contains(&PHASE_PLAZA), "it walks for the meal on the meeting area: {far_ph:?}");
    assert!(!far_ph.contains(&PHASE_GATHER) && !far_ph.contains(&PHASE_MEAL), "and not to the bell: {far_ph:?}");
    assert!(near_ph.iter().any(|p| matches!(*p, PHASE_GATHER | PHASE_PLAZA)), "control: one at the bell still gathers");
}

#[test]
fn ai3_a_work_visit_holds_off_the_gathering_for_its_commitment() {
    let mut w = flat(cfg0());
    put(&mut w, KILN[0], KILN[1], KILN[2], i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    put(&mut w, 0, 62, 0, 1, 0);
    put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
    let id = worker(&mut w, Prof::Armorer, 3, KILN, Some([0, 61, 0]), 4.5, 4.5);
    let ph = ai3_phases(&mut w, id, DAY1 + 8_950, 700);
    // the gathering starts at 9000: the visit that began at 8950 runs on for 400 goal ticks, then the pick has its way
    assert_eq!(ph[100], PHASE_WORK, "tick 9050 is still the work visit: {}", ai3_rle(&ph));
    assert!(ph[..300].iter().all(|p| *p == PHASE_WORK || *p == PHASE_NONE), "no gathering before the commitment ends");
    assert!(matches!(ph[699], PHASE_GATHER | PHASE_PLAZA), "later it gathers: {:?}", ph[699]);
}

#[test]
fn ai3_an_alarm_interrupts_a_work_visit_and_a_delivery_within_ten_ticks() {
    let mut w = flat(cfg0());
    village(&mut w, 1, 0);
    post_with(&mut w, &half_set());
    bed(&mut w, 10, 0);
    bed(&mut w, 12, 0);
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 40;
    put(&mut w, KILN[0], KILN[1], KILN[2], i32::from(Prof::Armorer.workstation().expect("a workstation")), 0);
    let carrier = ai3_carrier(&mut w, -40.5);
    let mut v = VoxVillager::fresh(0);
    (v.prof, v.job, v.level, v.locked, v.bed) = (Prof::Armorer, Some(KILN), 3, true, Some([12, 61, 0]));
    let worker = spawn(&mut w, 4.5, 4.5, v);
    for id in [carrier, worker] {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.vil.village = Some(a);
        }
    }
    run(&mut w, DAY1 + 6_000, 100);
    assert_eq!((phase(&w, worker), phase(&w, carrier)), (PHASE_WORK, PHASE_DELIVER), "before the alarm");
    w.vox.as_mut().expect("VOX").rt.alarm.insert(1, (DAY1 + 6_100 + 600, 0));
    let mut seen = [0i64; 2];
    let mut log: Vec<(u8, u8)> = Vec::new();
    for t in DAY1 + 6_100..DAY1 + 6_110 {
        run(&mut w, t, 1);
        log.push((phase(&w, worker), phase(&w, carrier)));
        for (i, id) in [worker, carrier].into_iter().enumerate() {
            if seen[i] == 0 && matches!(phase(&w, id), PHASE_SLEEP | PHASE_EVENT) {
                seen[i] = t;
            }
        }
    }
    assert!(seen[0] > 0 && seen[1] > 0, "both left their phase for the alarm's bed or bell within 10 ticks: {seen:?} {log:?}");
}
