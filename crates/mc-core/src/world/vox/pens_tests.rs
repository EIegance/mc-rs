//! VOX alpha 5, A5-5 tests (`pens.rs`): the butcher's visible cull (a walk and a blow, no drop) with a player near, the instant removal without one, the keeper's feed in hand.

use super::super::walk_tests::{flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::{NeedReport, VoxVillager};

const JOB: [i32; 3] = [0, 61, 0];

fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, ..Default::default() }
}

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("pens", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

/// A butcher at (0.5, 0.5) whose work area was good at the last dawn, and `n` adult `VoxBred` cows 8 blocks away.
fn rig(cfg: VoxConfig, cows: usize) -> (World, u64, Vec<u64>) {
    let mut w = flat(cfg);
    put(&mut w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Butcher.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Butcher;
    v.job = Some(JOB);
    v.report = vec![NeedReport { need: Need::RoleBasic, state: NeedState::Met, hint: 0, have: 0, want: 0 }];
    let id = spawn(&mut w, 0.5, 2.5, v);
    let mut ids = Vec::new();
    for i in 0..cows {
        let (x, z) = (8.5 + (i % 3) as f64, 0.5 + (i / 3) as f64 * 1.5);
        let mut a = w.new_animal(MobKind::Cow, x, 61.0, z);
        World::set_position_and_angles(&mut a.base, &mut a.living, x, 61.0, z, 0.0, 0.0);
        a.vil.vox_bred = true;
        w.add_loaded_entity(Entity::PathMob(Box::new(a)));
        ids.push(w.next_entity_id);
    }
    (w, id, ids)
}

fn alive(w: &World, ids: &[u64]) -> usize {
    ids.iter().filter(|id| matches!(w.entity_map.get(id), Some(Entity::PathMob(m)) if !m.base.removed && !m.living.dead && m.living.health > 0.0)).count()
}

fn items(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count()
}

#[test]
fn vox_a5_with_a_player_near_the_butcher_walks_to_a_cow_and_kills_it_for_no_drops() {
    // six adults against a target of 4: one over the target and over the minimum
    let (mut w, id, cows) = rig(cfg0(), 6);
    player(&mut w, 4.5, 4.5);
    run(&mut w, 6000, 5);
    assert_eq!(alive(&w, &cows), 6, "nothing is killed at the goal's start");
    assert!(w.vox.as_ref().unwrap().rt.cull.contains_key(&id), "the butcher picked its victim and walks");
    run(&mut w, 6005, 1500);
    assert_eq!(alive(&w, &cows), 5, "one cow died");
    assert_eq!(items(&w), 0, "and dropped nothing");
    let v = vox_of(&w, id);
    assert!(v.inventory.iter().any(|s| s.id == 364 && s.size >= 1), "the cooked beef is in the butcher's pocket: {:?}", v.inventory);
    assert!(!w.vox.as_ref().unwrap().rt.cull.contains_key(&id), "the cull is over");
}

#[test]
fn vox_a5_with_nobody_to_see_it_the_cull_is_the_instant_removal_of_alpha_two() {
    let (mut w, id, cows) = rig(cfg0(), 6);
    run(&mut w, 6000, 5);
    assert_eq!(alive(&w, &cows), 5, "removed at the goal's start");
    assert!(vox_of(&w, id).inventory.iter().any(|s| s.id == 364));
    assert!(w.vox.as_ref().unwrap().rt.cull.is_empty());
}

#[test]
fn vox_a5_with_village_work_off_even_a_watched_cull_is_instant() {
    let mut cfg = cfg0();
    cfg.parts.work = false;
    let (mut w, _id, cows) = rig(cfg, 6);
    player(&mut w, 4.5, 4.5);
    run(&mut w, 6000, 5);
    assert_eq!(alive(&w, &cows), 5);
}

#[test]
fn vox_a5_a_named_cow_and_a_pen_at_the_minimum_are_never_culled_visibly() {
    let (mut w, _id, cows) = rig(cfg0(), 6);
    player(&mut w, 4.5, 4.5);
    for id in &cows {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) {
            m.living.custom_name = "Bessie".into();
        }
    }
    run(&mut w, 6000, 1500);
    assert_eq!(alive(&w, &cows), 6, "the player's named cows are safe");
    let (mut w, id, cows) = rig(cfg0(), 4);
    player(&mut w, 4.5, 4.5);
    run(&mut w, 6000, 300);
    assert_eq!(alive(&w, &cows), 4);
    assert!(!w.vox.as_ref().unwrap().rt.cull.contains_key(&id));
}

#[test]
fn vox_a5_a_victim_that_is_gone_ends_the_cull_without_a_panic() {
    let (mut w, id, cows) = rig(cfg0(), 6);
    player(&mut w, 4.5, 4.5);
    run(&mut w, 6000, 5);
    let victim = w.vox.as_ref().unwrap().rt.cull[&id];
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&victim) {
        m.base.removed = true;
    }
    run(&mut w, 6005, 200);
    assert!(!w.vox.as_ref().unwrap().rt.cull.contains_key(&id));
    assert_eq!(alive(&w, &cows), 5);
}

#[test]
fn vox_a5_a_keeper_holds_the_feed_on_the_way_to_its_pair_and_puts_it_away() {
    // two cows: below the target, so the butcher breeds them
    let (mut w, id, cows) = rig(cfg0(), 2);
    player(&mut w, 4.5, 4.5);
    run(&mut w, 6000, 30);
    let hand = |w: &World| match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.equipment[0].as_ref().map(|s| s.id),
        _ => None,
    };
    assert_eq!(hand(&w), Some(296), "wheat in hand");
    // (the cows breed as soon as both are in love, which clears the mark: look for the moment)
    let mut best = 0;
    for step in 0..44 {
        run(&mut w, 6030 + step * 50, 50);
        let loved = cows.iter().filter(|c| matches!(w.entity_map.get(c), Some(Entity::PathMob(m)) if m.vil.vox_love || m.in_love > 0)).count();
        best = best.max(loved);
    }
    assert_eq!(best, 2, "both cows were set in love");
    assert_ne!(hand(&w), Some(296), "the wheat is away after the walk");
}

#[test]
fn vox_a5_a_cow_named_or_leashed_on_the_butchers_walk_is_not_struck() {
    for leash in [false, true] {
        let (mut w, id, cows) = rig(cfg0(), 6);
        player(&mut w, 4.5, 4.5);
        run(&mut w, 6000, 5);
        let victim = w.vox.as_ref().unwrap().rt.cull[&id];
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&victim) {
            // (a player name-tags or leashes it while the butcher is still walking)
            if leash {
                m.living.leashed = true;
            } else {
                m.living.custom_name = "Bessie".into();
            }
        }
        run(&mut w, 6005, 1500);
        assert_eq!(alive(&w, &cows), 6, "the animal lives (leash {leash})");
        assert!(!w.vox.as_ref().unwrap().rt.cull.contains_key(&id));
    }
}
