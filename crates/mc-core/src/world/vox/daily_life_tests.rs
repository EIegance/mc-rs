//! VOX alpha 4, A4-4 tests (`beats.rs`, `show.rs`): the goods carried on a work visit, shelter from rain and the thunder that cancels the gather, the chatter of
//! friends, friends walking home together and the children at the dusk patrol. Each has its control run with the switch off (the vanilla / alpha 3 behaviour).

use super::schedule::{PHASE_BEAT, PHASE_GATHER, PHASE_PLAZA};
use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::{act, flag};
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

fn cfg0() -> VoxConfig {
    // (day 0 is a full moon: these tests are about the plain day, alpha 5's moon week is `day_tests.rs`)
    VoxConfig { schedule_offset: 0, moon_full_watch: false, moon_rest_day: false, ..Default::default() }
}

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("daily", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

fn child(w: &mut World, x: f64, z: f64) -> u64 {
    let id = spawn(w, x, z, VoxVillager::fresh(-1));
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.age = -24000;
    }
    id
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

fn held(w: &World, id: u64) -> Option<i32> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.equipment[0].as_ref().map(|s| s.id),
        _ => None,
    }
}

fn bell(w: &mut World) {
    // (a bell works only hanging: under a block)
    put(w, 0, 62, 0, 1, 0);
    put(w, 0, 61, 0, ids::BELL as i32, 1);
}

fn weather(w: &mut World, rain: bool, thunder: bool) {
    let (r, t) = (if rain { 1.0 } else { 0.0 }, if thunder { 1.0 } else { 0.0 });
    w.weather.raining = rain;
    w.weather.thundering = thunder;
    w.weather.rain = r;
    w.weather.prev_rain = r;
    w.weather.thunder = t;
    w.weather.prev_thunder = t;
}

fn fisherman_world(cfg: VoxConfig) -> (World, u64) {
    let mut w = flat(cfg);
    put(&mut w, 20, 61, 0, ids::BARREL as i32, 0);
    put(&mut w, 20, 61, 12, ids::FLETCHING_TABLE as i32, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Fisherman;
    v.locked = true;
    v.job = Some([20, 61, 0]);
    v.flags |= flag::WORKED;
    let id = spawn(&mut w, 18.5, 0.5, v);
    (w, id)
}

/// The fish are in the fisherman's hands on its visit, and out of them within 30 ticks after it; with `life.carry` off they never are.
fn carry_run(carry: bool) -> (bool, bool) {
    let (mut w, id) = fisherman_world(VoxConfig { life_carry: carry, beats_work_chance: 100, beats_slot_ticks: 600, beats_min_ticks: 300, beats_max_ticks: 300, ..cfg0() });
    player(&mut w, 15.5, 0.5);
    let (mut seen, mut stuck, mut quiet) = (false, false, 0);
    for t in 3000..5400 {
        run(&mut w, t, 1);
        if phase(&w, id) == PHASE_BEAT {
            quiet = 0;
            seen |= held(&w, id) == Some(349);
        } else {
            quiet += 1;
            stuck |= quiet > 30 && held(&w, id) == Some(349);
        }
    }
    // (a beat that is still on at the end of the window ends first)
    let mut t = 5400;
    while phase(&w, id) == PHASE_BEAT && t < 6600 {
        run(&mut w, t, 1);
        t += 1;
    }
    assert_eq!(vox_of(&w, id).flags & flag::CARRY, 0, "put away at the end");
    (seen, stuck)
}

#[test]
fn a_visitor_carries_the_goods_of_its_trade_and_puts_them_away() {
    assert_eq!(carry_run(true), (true, false));
    assert_eq!(carry_run(false), (false, false), "off: empty hands as in alpha 3");
}

/// A villager without a job, 20 blocks from its bed, at 100..1100 (the morning wander).
fn rain_run(rain: bool, thunder: bool, life: bool) -> (bool, f64) {
    let mut w = flat(VoxConfig { life_rain: life, ..cfg0() });
    bed(&mut w, 20, 0);
    let id = spawn(&mut w, 0.5, 0.5, with_bed(20, 0));
    player(&mut w, 5.5, 0.5);
    weather(&mut w, rain, thunder);
    let mut beat = false;
    for t in 100..1100 {
        run(&mut w, t, 1);
        beat |= phase(&w, id) == PHASE_BEAT;
    }
    (beat, dist(at(&w, id), 20.5, 0.5))
}

#[test]
fn in_the_rain_the_wanderers_walk_home_and_wait_at_the_bed() {
    let (beat, d) = rain_run(true, false, true);
    assert!(beat && d <= 4.5, "{beat} {d}");
    let (beat, _) = rain_run(false, false, true);
    assert!(!beat, "dry: the vanilla wander");
    let (beat, _) = rain_run(true, false, false);
    assert!(!beat, "life.rain off: ignores the weather");
}

fn gather_run(rain: bool, thunder: bool, life: bool) -> i32 {
    let mut w = flat(VoxConfig { life_rain: life, ..cfg0() });
    bell(&mut w);
    let id = spawn(&mut w, 9.5, 0.5, VoxVillager::fresh(0));
    player(&mut w, 0.5, 0.5);
    weather(&mut w, rain, thunder);
    let mut n = 0;
    for t in 9300..9900 {
        run(&mut w, t, 1);
        n += matches!(phase(&w, id), PHASE_GATHER | PHASE_PLAZA) as i32;
    }
    n
}

#[test]
fn thunder_cancels_the_gather_but_rain_alone_does_not() {
    assert!(gather_run(false, false, true) > 400);
    assert!(gather_run(true, false, true) > 400, "rain: they still gather");
    assert_eq!(gather_run(true, true, true), 0, "thunder: no gather");
    assert!(gather_run(true, true, false) > 400, "life.rain off");
}

/// Two friends at the bell (as the alpha 3 friends test), beds far apart; the evening to 13500.
fn friends_world(cfg: VoxConfig) -> (World, u64, u64) {
    let mut w = flat(VoxConfig { beats_friend_chance: 100, needs_social_villagers: 1, ..cfg });
    bell(&mut w);
    bed(&mut w, 24, 10);
    bed(&mut w, -24, 10);
    let mut va = with_bed(24, 10);
    let mut vb = with_bed(-24, 10);
    va.flags |= flag::ATE;
    vb.flags |= flag::ATE;
    let a = spawn(&mut w, 9.5, 0.5, va);
    let b = spawn(&mut w, -9.5, 2.5, vb);
    player(&mut w, 0.5, 0.5);
    (w, a, b)
}

#[test]
fn friends_chatter_at_the_bell_once_per_pair_per_200_ticks() {
    let (mut w, _, _) = friends_world(cfg0());
    w.log_sounds = true;
    run(&mut w, 8800, 1900);
    let n = w.heard.iter().filter(|e| matches!(e, EntityEvent::Sound { name: "mob.villager.haggle", .. })).count();
    assert!((1..=9).contains(&n), "{n} chatters in 1900 ticks");
    let (mut w, _, _) = friends_world(VoxConfig { life_chatter: false, ..cfg0() });
    w.log_sounds = true;
    run(&mut w, 8800, 1900);
    assert!(!w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name: "mob.villager.haggle", .. })), "off: silent");
}

fn home_run(on: bool) -> f64 {
    let (mut w, a, b) = friends_world(VoxConfig { life_friends_home: on, ..cfg0() });
    run(&mut w, 8800, 2900);
    let rt = &w.vox.as_ref().unwrap().rt.beats;
    let (pa, pb) = (rt.pairs.get(&a).copied().expect("a pair"), rt.pairs.get(&b).copied().expect("a pair"));
    assert!(pa.lead != pb.lead, "one leads");
    let lead_bed = if pa.lead { [24, 61, 10] } else { [-24, 61, 10] };
    let follower = if pa.lead { b } else { a };
    // 11700 + 400: the walk home together is on
    run(&mut w, 11700, 450);
    let d = dist(at(&w, follower), lead_bed[0] as f64 + 0.5, lead_bed[2] as f64 + 0.5);
    // then each in its own bed for the night
    run(&mut w, 12150, 1600);
    for (id, bx) in [(a, 24.5), (b, -24.5)] {
        assert!(vox_of(&w, id).flags & flag::SLEEPING_NOW != 0 && dist(at(&w, id), bx, 9.5) <= 2.5, "{id}: {:?}", at(&w, id));
    }
    d
}

#[test]
fn friends_walk_home_together_then_sleep_in_their_own_beds() {
    let near = home_run(true);
    assert!(near <= 5.0, "the follower is at the lead's home: {near}");
    let far = home_run(false);
    assert!(far > 8.0, "off: it is still at the bell or on its own way: {far}");
}

fn watch_run(on: bool) -> (bool, bool, f64) {
    let cfg = VoxConfig { life_dusk_watch: on, ..cfg0() };
    let mut w = flat(cfg.clone());
    bell(&mut w);
    bed(&mut w, 20, 0);
    spawn(&mut w, 22.5, 0.5, with_bed(20, 0));
    let mut g = VoxVillager::fresh(0);
    g.prof = Prof::Guard;
    let mut gs = super::guards::new_guard(&cfg, 0);
    gs.patrol = 1;
    g.guard = Some(gs);
    spawn(&mut w, -12.5, 8.5, g);
    let kid = child(&mut w, 6.5, 6.5);
    player(&mut w, 0.5, 0.5);
    run(&mut w, 11800, 700);
    let (mut beat, mut wave) = (false, false);
    for t in 12500..12900 {
        run(&mut w, t, 1);
        beat |= phase(&w, kid) == PHASE_BEAT;
        wave |= vox_of(&w, kid).activity == act::CELEBRATE;
    }
    (beat, wave, dist(at(&w, kid), 0.5, 0.5))
}

#[test]
fn children_wave_the_dusk_patrol_off_at_the_bell() {
    let (beat, wave, d) = watch_run(true);
    assert!(beat && wave && d <= 6.0, "{beat} {wave} {d}");
    let (beat, wave, d) = watch_run(false);
    assert!(!wave && d > 8.0, "off: in bed by now: {beat} {wave} {d}");
}

#[test]
fn zz_debug_home() {
    let (mut w, a, b) = friends_world(VoxConfig { life_friends_home: true, ..cfg0() });
    run(&mut w, 8800, 2900);
    let mut out = Vec::new();
    for t in 11700..12150 {
        run(&mut w, t, 1);
        if t % 25 != 0 {
            continue;
        }
        for id in [a, b] {
            let g = match &w.entity_map[&id] {
                Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let crate::entity::Goal::VoxSchedule { phase, target, goto, .. } = g { Some((*phase, *target, *goto)) } else { None }),
                _ => None,
            };
            out.push(format!("t{t} id{id} goal{:?} pos{:?} place{:?} cur{:?} flags{}", g, at(&w, id), w.place_of(id), w.vox.as_ref().unwrap().rt.beats.cur.get(&id).map(|c| (c.kind, c.pt)), vox_of(&w, id).flags));
        }
    }
    panic!("DBG\n{}", out.join("\n"));
}
