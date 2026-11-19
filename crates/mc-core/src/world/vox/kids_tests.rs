//! VOX children K1-K3 tests (`kids.rs`, `kids_play.rs`, the hooks in `eval.rs`, `food.rs`, `beats.rs`, `schedule.rs`): the age's pace and pause, the rebuild
//! after a load, the grow-up hold under a low roof, the child's meal from the family, the births counted against the beds, the trade at grow-up, the hungry
//! wait, the bed jumps, the games and the play cap. The pure rules are tested in `vox_ext/kids.rs`.

use super::schedule::{PHASE_BEAT, PHASE_NONE};
use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::beats::{Cur, K_PLAY};
use crate::vox_ext::kids::{self as k, GROW_UNKNOWN};
use crate::vox_ext::types::{act, flag};
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

fn cfg0() -> VoxConfig {
    // (day 0 is a full moon: the plain day here, as in `beats_tests.rs`)
    VoxConfig { schedule_offset: 0, moon_full_watch: false, moon_rest_day: false, ..Default::default() }
}

fn player(w: &mut World, x: f64, z: f64) -> u64 {
    let mut p = w.new_server_player("kids", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
    id
}

fn bell(w: &mut World, x: i32, z: i32) {
    put(w, x, 61, z, ids::BELL as i32, 1);
    put(w, x, 62, z, 1, 0);
}

/// A child of age `age` with the record `v`.
fn kid(w: &mut World, x: f64, z: f64, age: i32, v: VoxVillager) -> u64 {
    let id = spawn(w, x, z, v);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.age = age;
        m.living.baby = true;
    }
    id
}

fn kid_rec(grow: u8) -> VoxVillager {
    let mut v = VoxVillager::fresh(-1);
    v.kid_grow = grow;
    v
}

fn age_of(w: &World, id: u64) -> i32 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.age,
        _ => panic!("a mob"),
    }
}

fn children(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager && m.age < 0)).count()
}

fn ctx(m: &crate::entity::PathMob) -> AnimalCtx {
    AnimalCtx { kind: MobKind::Villager, age: m.age, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil: m.vil.clone(), witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

/// The breeding check of the villager `id` on `day` (taken out of the map as a ticking villager is).
fn breed(w: &mut World, id: u64, day: i64) {
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("a mob") };
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    let mut ax = ctx(&m);
    w.vox_try_breed(&cfg, &m.base, &mut m.living, &mut ax, day);
    m.vil = ax.vil;
    w.entity_map.insert(id, Entity::PathMob(m));
}

fn breeder(bread: i32) -> VoxVillager {
    let mut v = VoxVillager::fresh(-1);
    v.inventory = vec![ItemStack::new(297, bread, 0)];
    v
}

// ---- K1: aging ------------------------------------------------------------------------------------------------------------------------------------------

/// The age gained over `ticks` ticks of the plain afternoon (no dawn, no meal) by a child whose rate is `grow`.
fn gained(grow: u8, prev: i32, ticks: i64) -> (i32, u8) {
    let mut w = flat(cfg0());
    let mut v = kid_rec(grow);
    v.flags_prev = prev;
    let id = kid(&mut w, 0.5, 0.5, -30000, v);
    let a0 = age_of(&w, id);
    run(&mut w, 6000, ticks);
    (age_of(&w, id) - a0, vox_of(&w, id).kid_grow)
}

#[test]
fn k1_a_child_ages_at_its_rate_and_a_starving_one_stands_still() {
    let (full, _) = gained(20, 0, 400);
    assert!((380..=420).contains(&full), "full pace: the vanilla tick's own {full}");
    let (half, _) = gained(10, 0, 400);
    assert!((180..=220).contains(&half), "hungry: half the pace {half}");
    let (none, _) = gained(0, 0, 400);
    assert!((-20..=20).contains(&none), "starving: paused {none}");
}

#[test]
fn k1_a_loaded_child_rebuilds_its_rate_from_the_meals_it_missed() {
    // (no village record here: the village adds nothing; a fed child grows at 13)
    let (fed, g) = gained(GROW_UNKNOWN, 0, 400);
    assert_eq!(g, k::GROW_FED);
    assert!((240..=280).contains(&fed), "{fed}");
    let (_, g) = gained(GROW_UNKNOWN, k::with_missed(0, 1), 40);
    assert_eq!(g, k::GROW_HUNGRY);
    let (starving, g) = gained(GROW_UNKNOWN, k::with_missed(0, 2), 400);
    assert_eq!(g, 0);
    assert!((-20..=20).contains(&starving), "{starving}");
}

#[test]
fn k1_the_dawn_counts_a_missed_meal_and_clears_the_food_flag() {
    let mut w = flat(cfg0());
    // a child that sat a meal yesterday and did not get its ration
    let mut v = kid_rec(20);
    v.meal_day = 0;
    let id = kid(&mut w, 0.5, 0.5, -30000, v);
    run(&mut w, 24000, 3000);
    let v = vox_of(&w, id);
    assert_eq!(v.eval_day, 1, "judged at the dawn");
    assert_eq!(k::missed_of(v.flags_prev), 1);
    assert_eq!(v.kid_grow, k::GROW_HUNGRY);
    // one that ate: back to 0, the flag cleared for the new day
    let mut w = flat(cfg0());
    let mut v = kid_rec(10);
    v.meal_day = 0;
    v.flags |= flag::ATE;
    v.flags_prev = k::with_missed(0, 2);
    let id = kid(&mut w, 0.5, 0.5, -30000, v);
    run(&mut w, 24000, 3000);
    let v = vox_of(&w, id);
    assert_eq!(k::missed_of(v.flags_prev), 0);
    assert_eq!(v.flags & flag::ATE, 0);
    assert!(v.kid_grow >= k::GROW_FED);
}

#[test]
fn k1_a_child_waits_at_minus_one_under_a_low_roof_and_grows_up_in_the_open() {
    let mut w = flat(cfg0());
    for x in -10..=10 {
        for z in -10..=10 {
            put(&mut w, x, 62, z, 1, 0);
        }
    }
    let id = kid(&mut w, 0.5, 0.5, -3, kid_rec(20));
    for t in 6000..6060 {
        run(&mut w, t, 1);
        assert!(age_of(&w, id) < 0, "tick {t}: no adult under a 1-high roof");
    }
    for x in -10..=10 {
        for z in -10..=10 {
            put(&mut w, x, 62, z, 0, 0);
        }
    }
    run(&mut w, 6060, 5);
    assert_eq!(age_of(&w, id), 0, "grown up once there is room");
    match &w.entity_map[&id] {
        Entity::PathMob(m) => assert!(!m.living.baby),
        _ => panic!("a mob"),
    }
    assert_eq!(vox_of(&w, id).kid_grow, GROW_UNKNOWN, "the grow-up was handled (the trade pick ran)");
}

#[test]
fn k1_a_hungry_child_eats_from_the_family_and_is_back_on_its_fed_pace() {
    let mut w = flat(cfg0());
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    // a parent with two loaves (one is its own ration) and a child with nothing
    let parent = spawn(&mut w, 2.5, 0.5, breeder(2));
    let mut v = kid_rec(k::GROW_HUNGRY);
    v.kid_vill = k::VILLAGE_MAX;
    v.flags_prev = k::with_missed(0, 1);
    let id = kid(&mut w, 0.5, 0.5, -30000, v);
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!() };
    let mut ax = ctx(&m);
    w.vox_kid_meal(&cfg, &m.base, &mut ax, 0);
    let r = ax.vil.vox.as_deref().expect("VOX");
    assert!(r.flags & flag::ATE != 0, "{r:?}");
    assert_eq!(k::missed_of(r.flags_prev), 0);
    assert_eq!(r.kid_grow, k::GROW_FULL, "fed: 13 + the village's 7 at once");
    assert_eq!(food::inventory_points(&cfg, &vox_of(&w, parent).inventory), cfg.food_points_bread, "the parent kept its own ration");
    // a parent with only its own ration gives nothing
    m.vil = ax.vil;
    let mut v2 = kid_rec(k::GROW_HUNGRY);
    v2.flags_prev = k::with_missed(0, 1);
    m.vil.vox = Some(share(v2));
    let mut ax = ctx(&m);
    w.vox_kid_meal(&cfg, &m.base, &mut ax, 1);
    let r = ax.vil.vox.as_deref().expect("VOX");
    assert_eq!(r.flags & flag::ATE, 0);
    assert_eq!((r.meal_day, r.meal_points), (1, 0), "the meal was sat, nothing eaten");
    assert_eq!(r.kid_grow, k::GROW_HUNGRY);
}

#[test]
fn k1_a_free_bed_licenses_one_birth_and_the_child_holds_it_until_it_grows_up() {
    let mut w = flat(cfg0());
    bed(&mut w, 8, 8);
    let a = spawn(&mut w, 0.5, 0.5, breeder(20));
    spawn(&mut w, 1.5, 0.5, breeder(20));
    breed(&mut w, a, 0);
    assert_eq!(children(&w), 1, "a free bed: a birth");
    let baby = w.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::PathMob(m) if m.age < 0).then_some(*id)).expect("the baby");
    assert!(vox_of(&w, baby).flags & flag::ATE != 0, "born fed");
    // the next day the same bed is the child's: no second birth (before K1 the same free bed licensed a birth every day)
    breed(&mut w, a, 1);
    assert_eq!(children(&w), 1, "one free bed, one child: full");
    // a second free bed: room for one more
    bed(&mut w, 12, 8);
    // (`put` writes the sections without the block hook: the chunk's list of beds is built again)
    w.vox_poi_forget_chunk(0, 0);
    breed(&mut w, a, 2);
    assert_eq!(children(&w), 2);
    breed(&mut w, a, 3);
    assert_eq!(children(&w), 2);
    // with `vox-village-work` off: the alpha-4 rule (any free bed)
    let mut c = cfg0();
    c.parts.work = false;
    let mut w = flat(c);
    bed(&mut w, 8, 8);
    let a = spawn(&mut w, 0.5, 0.5, breeder(20));
    spawn(&mut w, 1.5, 0.5, breeder(20));
    breed(&mut w, a, 0);
    breed(&mut w, a, 1);
    assert_eq!(children(&w), 2, "off: the old rule");
}

// ---- K2: the trade at grow-up ---------------------------------------------------------------------------------------------------------------------------

/// A lectern 3 blocks east of (0.5, 0.5), a composter 10 blocks east; returns their cells.
fn stations(w: &mut World) -> ([i32; 3], [i32; 3]) {
    let lect = [3, 61, 0];
    let comp = [10, 61, 0];
    put(w, lect[0], lect[1], lect[2], i32::from(Prof::Librarian.workstation().expect("a station")), 0);
    put(w, comp[0], comp[1], comp[2], i32::from(Prof::Farmer.workstation().expect("a station")), 0);
    (lect, comp)
}

#[test]
fn k2_a_child_that_grows_up_takes_the_most_needed_trade_and_an_adult_the_nearest() {
    // a village without a food role: the farmer's composter, past the nearer lectern
    let mut w = flat(cfg0());
    let (lect, comp) = stations(&mut w);
    let id = kid(&mut w, 0.5, 0.5, -3, kid_rec(20));
    run(&mut w, 6000, 10);
    assert_eq!(age_of(&w, id), 0);
    assert_eq!(vox_of(&w, id).job, Some(comp), "the food link is what the village lacks");
    // a plain unemployed adult keeps the nearest free station (no change outside the grow-up)
    let mut w = flat(cfg0());
    stations(&mut w);
    let id = spawn(&mut w, 0.5, 0.5, VoxVillager::fresh(-1));
    run(&mut w, 6000, 120);
    assert_eq!(vox_of(&w, id).job, Some(lect));
    // only the lectern free: any free station at once
    let mut w = flat(cfg0());
    let (lect, comp) = stations(&mut w);
    let mut f = VoxVillager::fresh(-1);
    f.prof = Prof::Farmer;
    f.locked = true;
    f.job = Some(comp);
    spawn(&mut w, 9.5, 1.5, f);
    let id = kid(&mut w, 0.5, 0.5, -3, kid_rec(20));
    run(&mut w, 6000, 10);
    assert_eq!(vox_of(&w, id).job, Some(lect));
}

#[test]
fn k2_a_shadowing_child_holds_a_token_of_the_trade() {
    let mut w = flat(cfg0());
    let id = kid(&mut w, 0.5, 0.5, -30000, kid_rec(20));
    let (lect, _) = stations(&mut w);
    w.time = 100;
    w.vox_kid_token(id, (lect[0], lect[1], lect[2]));
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!() };
    w.vox_kid_held(&m.base, &mut m.living);
    assert_eq!(m.living.equipment[0].as_ref().map(|s| s.id), k::token_of(Prof::Librarian));
    // the beat ended: the hand is empty again
    w.time = 100 + k::HOLD_TICKS + 1;
    w.vox_kid_held(&m.base, &mut m.living);
    assert!(m.living.equipment[0].is_none());
    // a stack a player gave (drop chance above 0) is left alone
    m.living.equipment[0] = Some(ItemStack::new(264, 1, 0));
    m.living.drop_chances[0] = 0.085;
    w.vox_kid_held(&m.base, &mut m.living);
    assert_eq!(m.living.equipment[0].as_ref().map(|s| s.id), Some(264));
}

// ---- K3: play -------------------------------------------------------------------------------------------------------------------------------------------

/// A village (the bell at (0, 0), doors on the far side of three houses), a family bed at (20, 0) with its adult, a free chicken, two more children, and a player.
fn play_world(cfg: VoxConfig) -> World {
    let mut w = flat(cfg);
    bell(&mut w, 0, 0);
    let vs = &mut w.villages;
    vs.doors.push(crate::village::VillageDoor::new(12, 61, 0, -1, 0, 0));
    vs.doors.push(crate::village::VillageDoor::new(-12, 61, 4, 1, 0, 0));
    vs.doors.push(crate::village::VillageDoor::new(2, 61, 14, 0, -1, 0));
    // (one facing the bell: not a hiding place)
    vs.doors.push(crate::village::VillageDoor::new(0, 61, -10, 0, -1, 0));
    let mut vil = crate::village::Village::new();
    vil.doors = vec![0, 1, 2, 3];
    vil.center = (0, 61, 0);
    vil.radius = 40;
    vs.arena.push(vil);
    vs.list.push(0);
    bed(&mut w, 20, 0);
    let mut parent = VoxVillager::fresh(0);
    parent.bed = Some([20, 61, 0]);
    spawn(&mut w, 22.5, 0.5, parent);
    kid(&mut w, 4.5, 3.5, -30000, kid_rec(20));
    kid(&mut w, -3.5, 5.5, -30000, kid_rec(20));
    let mut c = w.new_chicken(6.5, 61.0, -6.5);
    World::set_position_and_angles(&mut c.base, &mut c.living, 6.5, 61.0, -6.5, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(c)));
    player(&mut w, 0.5, 0.5);
    w
}

/// The beat a child at `base` (out of the map) is given at `tod` of `day`.
type PickAt = (Option<(u8, (i32, i32, i32))>, Option<Cur>);

fn pick_at(w: &mut World, base: &EntityBase, v: &VoxVillager, day: i64, tod: i32) -> PickAt {
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    w.day_time = day * 24000 + i64::from(tod);
    w.time = w.day_time;
    let p = w.vox_kid_pick(&cfg, base, v, tod, tod);
    (p, w.vox.as_ref().and_then(|x| x.rt.beats.cur.get(&base.id)).copied())
}

fn picker(w: &mut World, x: f64, z: f64, v: VoxVillager) -> (EntityBase, VoxVillager) {
    let id = kid(w, x, z, -30000, v.clone());
    let Some(Entity::PathMob(m)) = w.entity_map.remove(&id) else { panic!() };
    (m.base, v)
}

#[test]
fn k3_the_play_windows_hold_tag_hide_and_seek_and_chickens() {
    let mut w = play_world(cfg0());
    let (base, v) = picker(&mut w, 1.5, -2.5, kid_rec(20));
    let mut kinds = std::collections::BTreeMap::new();
    for day in 0..40 {
        for hop in 0..15 {
            let (p, c) = pick_at(&mut w, &base, &v, day, 3000 + hop * 200 + 100);
            let p = p.expect("a pick in the play window");
            let c = c.expect("a cached beat");
            if p.0 == PHASE_BEAT {
                *kinds.entry(c.kind).or_insert(0) += 1;
            }
            if c.kind == k::K_HIDE || (c.kind == k::K_SEEK && c.aim == crate::vox_ext::beats::DEAD) {
                // a hiding place is outside a door that faces away from the bell
                assert!([[13, 61, 0], [-13, 61, 4], [2, 61, 15]].contains(&c.pt), "{c:?}");
            }
        }
    }
    for kind in [K_PLAY, k::K_TAG, k::K_HIDE, k::K_SEEK, k::K_CHICK] {
        assert!(kinds.get(&kind).copied().unwrap_or(0) > 0, "kind {kind} never seen: {kinds:?}");
    }
    assert!(!kinds.contains_key(&k::K_SNOW), "no snow here");
    // outside the windows (and before the evening) nothing of K3
    let (p, _) = pick_at(&mut w, &base, &v, 3, 7000);
    assert_eq!(p, None);
    // no player within range: nothing at all
    w.player_ids.clear();
    w.players.clear();
    w.entity_map.retain(|_, e| !matches!(e, Entity::Player(_)));
    let (p, _) = pick_at(&mut w, &base, &v, 41, 3100);
    assert_eq!(p, None);
}

#[test]
fn k3_on_snow_tag_and_chickens_are_a_snow_fight() {
    let mut w = play_world(cfg0());
    // (snow blocks for ground: the cells above stay open to walk)
    for x in -16..=16 {
        for z in -16..=16 {
            put(&mut w, x, 60, z, 80, 0);
        }
    }
    let (base, v) = picker(&mut w, 1.5, -2.5, kid_rec(20));
    let mut snow = 0;
    for day in 0..30 {
        for hop in 0..15 {
            let (_, c) = pick_at(&mut w, &base, &v, day, 3000 + hop * 200 + 100);
            let c = c.expect("a beat");
            assert!(c.kind != k::K_TAG && c.kind != k::K_CHICK, "{c:?}");
            snow += i32::from(c.kind == k::K_SNOW);
        }
    }
    assert!(snow > 0);
}

#[test]
fn k3_a_hungry_child_waits_at_the_family_bed_and_jumps_on_it_in_the_morning() {
    let mut w = play_world(cfg0());
    let mut hv = kid_rec(k::GROW_HUNGRY);
    hv.flags_prev = k::with_missed(0, 1);
    let (base, v) = picker(&mut w, 1.5, -2.5, hv);
    let (p, c) = pick_at(&mut w, &base, &v, 2, 3100);
    assert_eq!(p, Some((PHASE_BEAT, (20, 61, 0))), "no play: the bed");
    assert_eq!(c.map(|c| c.kind), Some(k::K_HUNGRY));
    // fed today: it plays
    let mut fed = v.clone();
    fed.flags |= flag::ATE;
    let (_, c) = pick_at(&mut w, &base, &fed, 2, 3300);
    assert_ne!(c.map(|c| c.kind), Some(k::K_HUNGRY));
    // the morning: the bed jumps
    let (p, c) = pick_at(&mut w, &base, &fed, 3, 100);
    assert_eq!(p, Some((PHASE_BEAT, (20, 61, 0))));
    assert_eq!(c.map(|c| c.kind), Some(k::K_JUMP));
    assert_eq!(pick_at(&mut w, &base, &fed, 3, k::JUMP_WINDOW + 10).0, None, "after the first slot: the plain morning");
}

#[test]
fn k3_a_hungry_child_stands_at_the_bed_head_down() {
    let mut w = play_world(cfg0());
    let mut hv = kid_rec(k::GROW_HUNGRY);
    hv.flags_prev = k::with_missed(0, 1);
    let id = kid(&mut w, 14.5, 3.5, -30000, hv);
    run(&mut w, 3000, 600);
    let p = at(&w, id);
    assert!(dist(p, 20.5, 0.5) <= 3.0, "at the bed: {p:?}");
    assert_eq!(vox_of(&w, id).activity, act::MOURN);
}

#[test]
fn k3_a_child_jumps_on_the_family_bed_at_wake_three_to_five_times() {
    let mut w = play_world(cfg0());
    let id = kid(&mut w, 18.5, 1.5, -30000, kid_rec(20));
    let mut top = 0.0f64;
    for t in 24000..24000 + k::JUMP_WINDOW as i64 {
        run(&mut w, t, 1);
        top = top.max(at(&w, id).1);
    }
    assert!(top > 62.0, "up in the air above the bed: {top}");
    let n = w.vox.as_ref().and_then(|x| x.rt.kids.jumps.get(&id)).map_or(0, |j| j.1);
    assert!((3..=5).contains(&n), "{n} jumps");
    run(&mut w, 24000 + k::JUMP_WINDOW as i64, 40);
    assert_eq!(vox_of(&w, id).flags & flag::SLEEPING_NOW, 0);
}

#[test]
fn k3_at_most_eight_children_play_at_one_place_in_a_hop() {
    let mut w = play_world(cfg0());
    let (base, v) = picker(&mut w, 1.5, -2.5, kid_rec(20));
    let mut playing = 0;
    for i in 0..12u64 {
        let mut b = base.clone();
        b.id = 900_000 + i;
        b.uuid = (i as i64 + 7, i as i64 * 31 + 3);
        let (p, _) = pick_at(&mut w, &b, &v, 5, 3000 + 4 * 200 + 100);
        if p.is_some_and(|p| p.0 == PHASE_BEAT) {
            playing += 1;
        } else {
            assert_eq!(p.map(|p| p.0), Some(PHASE_NONE), "a capped child wanders as vanilla does");
        }
    }
    assert_eq!(playing, i32::from(k::PLAY_CAP));
}

#[test]
fn k3_children_with_the_work_part_off_keep_the_alpha_3_play() {
    let mut c = cfg0();
    c.parts.work = false;
    let mut w = play_world(c);
    // (`vox_pick` does not ask K3 then; nothing of K1 runs: the age is the vanilla tick's)
    let id = kid(&mut w, 4.5, -4.5, -30000, kid_rec(0));
    let a0 = age_of(&w, id);
    run(&mut w, 6000, 200);
    assert!(age_of(&w, id) - a0 >= 190, "no pull-back with the part off");
}

// ---- K1 (audit 2026-11-18): children join the village events ----

fn phase_of(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let crate::entity::Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

/// A child of the play village (the record, the arena village and the bell set) and its id.
fn event_kid(w: &mut World) -> u64 {
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
    let mut v = kid_rec(20);
    (v.bed, v.bell) = (Some([20, 61, 0]), Some([0, 61, 0]));
    let id = kid(w, 4.5, 3.5, -30000, v);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.village = Some(0);
    }
    id
}

#[test]
fn k1_a_child_goes_to_the_bell_at_the_puddles_and_to_bed_at_the_alarm() {
    let cfg = cfg0();
    let (from, _) = crate::vox_ext::events::window(crate::vox_ext::moments::kind::PUDDLES, &cfg);
    // the puddles: the show of the village, a player at the bell
    let mut w = play_world(cfg.clone());
    let id = event_kid(&mut w);
    let t = 24_000 + i64::from(from) + 100;
    // (the village's day pass clears the shows once at the start of the day: it runs first)
    run(&mut w, t, 10);
    w.vox.as_mut().unwrap().rt.show.insert(1, (crate::vox_ext::moments::kind::PUDDLES, t + 800));
    run(&mut w, t + 10, 40);
    assert_eq!(phase_of(&w, id), super::schedule::PHASE_EVENT, "the child is at the bell");
    // the alarm at night: in bed early
    let mut w = play_world(cfg);
    let id = event_kid(&mut w);
    let t = 24_000 + 12_100;
    run(&mut w, t, 10);
    w.vox.as_mut().unwrap().rt.alarm.insert(1, (t + 600, 0));
    run(&mut w, t + 10, 40);
    assert_eq!(phase_of(&w, id), super::schedule::PHASE_SLEEP, "the child goes to bed at the alarm");
}
