//! An angry enderman (the old AI, `PathFinderMobEntity.aiTick`) whose target cannot be reached on foot: the user's playtest case (a player in a
//! space too low for the 2.9 block tall enderman). Vanilla 1.6.4 keeps the walk target (nothing in `aiTick` or `EndermanEntity.mobTick` drops
//! it for lack of a path), searches again every tick, walks to the node nearest the target, stares at it, teleports away when the target is
//! within 4 and looks at it, and teleports towards it (`teleportTo(entity)`) after 30 ticks of being more than 16 away. These tests hold that
//! with the Dynamic Mob Difficulty extension off and on.
use super::*;
use crate::chunk::Chunk;
use crate::dmd_ext::{DmdConfig, DmdWorld};
use crate::entity::{Entity, MobKind};
use std::sync::Arc;

const FLOOR: i32 = 60;

/// A stone floor over -40..60 at y 60, a stone roof 12 up (no sun: nothing teleports the enderman), a low tunnel along +x from x 4 (its roof at
/// floor + 3: 2 blocks of air, too low for the enderman), walled on both sides.
fn scene(dmd: bool) -> World {
    let mut w = World::new(true);
    w.difficulty = 2;
    w.mob_griefing = false;
    if dmd {
        w.dmd = Some(Box::new(DmdWorld::new(Arc::new(DmdConfig::default()), 1)));
    }
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..60 {
        for z in -40..60 {
            w.set_block_with_metadata(x, FLOOR, z, 1, 0, 2);
            w.set_block_with_metadata(x, FLOOR + 12, z, 1, 0, 2);
        }
    }
    for x in 4..60 {
        for z in -2..=2 {
            w.set_block_with_metadata(x, FLOOR + 3, z, 1, 0, 2);
        }
        for y in FLOOR + 1..FLOOR + 3 {
            w.set_block_with_metadata(x, y, -2, 1, 0, 2);
            w.set_block_with_metadata(x, y, 2, 1, 0, 2);
        }
    }
    w
}

/// A player at `(x, FLOOR + 1, 0.5)` looking along +z (away from an enderman on the x axis), with the DMD level `level`.
fn add_player(w: &mut World, x: f64, level: i32) -> u64 {
    let y = (FLOOR + 1) as f64;
    let mut p = w.new_server_player("steve", (0, y as i32, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, y, 0.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.xp_level = level;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players.push((x, y, 0.5));
    pid
}

fn add_enderman(w: &mut World, x: f64, target: Option<u64>) -> u64 {
    let y = (FLOOR + 1) as f64;
    let mut m = w.new_animal(MobKind::Enderman, x, y, 0.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, 0.5, 270.0, 0.0);
    m.base.on_ground = true;
    m.mob.walk_target = target;
    m.living.set_ender_angry(target.is_some());
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn state(w: &World, id: u64) -> (Option<u64>, f64, f64) {
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the enderman is gone") };
    (m.mob.walk_target, m.base.x, m.base.z)
}

/// Runs `ticks` ticks; returns (ticks with a target, ticks without, closest x distance, teleports seen: moves of over 4 blocks in a tick).
fn run(w: &mut World, id: u64, player_x: f64, ticks: usize) -> (usize, usize, f64, usize) {
    let (mut with, mut without, mut best, mut tp) = (0, 0, f64::MAX, 0);
    let mut last = state(w, id);
    for _ in 0..ticks {
        w.tick_entities();
        let s = state(w, id);
        if s.0.is_some() {
            with += 1;
        } else {
            without += 1;
        }
        best = best.min((player_x - s.1).abs());
        if (s.1 - last.1).hypot(s.2 - last.2) > 4.0 {
            tp += 1;
        }
        last = s;
    }
    (with, without, best, tp)
}

fn low_space_case(dmd: bool) {
    let mut w = scene(dmd);
    let level = if dmd { 30 } else { 0 };
    // the player 3 blocks inside the low tunnel, the enderman 5 blocks from its mouth in the open
    let pid = add_player(&mut w, 7.5, level);
    let eid = add_enderman(&mut w, -1.5, Some(pid));
    let (with, without, best, tp) = run(&mut w, eid, 7.5, 300);
    eprintln!("dmd {dmd}: with {with} without {without} closest {best:.2} teleports {tp} state {:?}", state(&w, eid));
    assert_eq!(without, 0, "vanilla: the enderman keeps its walk target while the player is out of its reach (dmd {dmd})");
    assert!(best < 5.0, "it walks to the mouth of the tunnel (closest {best:.2}, dmd {dmd})");
}

#[test]
fn an_angry_enderman_keeps_its_target_when_the_player_is_in_a_space_too_low() {
    low_space_case(false);
}

#[test]
fn an_angry_enderman_keeps_its_target_in_a_low_space_with_dynamic_mob_difficulty() {
    low_space_case(true);
}

fn far_case(dmd: bool) {
    let mut w = scene(dmd);
    let level = if dmd { 30 } else { 0 };
    // the player 30 blocks inside the low tunnel: more than 16 away, no way in
    let pid = add_player(&mut w, 34.5, level);
    let eid = add_enderman(&mut w, 0.5, Some(pid));
    let (with, _without, best, tp) = run(&mut w, eid, 34.5, 400);
    eprintln!("far dmd {dmd}: with {with} closest {best:.2} teleports {tp} state {:?}", state(&w, eid));
    assert!(with > 0 && tp > 0, "vanilla: after 30 ticks more than 16 away it teleports towards the player (dmd {dmd}, teleports {tp})");
}

#[test]
fn an_angry_enderman_far_from_an_unreachable_player_teleports_towards_them() {
    far_case(false);
}

#[test]
fn an_angry_enderman_far_from_an_unreachable_player_teleports_with_dynamic_mob_difficulty() {
    far_case(true);
}

/// The whole playtest story: the player stands in the low tunnel facing out (yaw 90 looks along -x) and stares at an enderman in the open; six ticks of
/// the stare make it angry and give it the target; it cannot get in, and keeps the target (it neither forgets the player nor goes wandering).
fn stare_case(dmd: bool) {
    let mut w = scene(dmd);
    let level = if dmd { 30 } else { 0 };
    // (the player 3.5 inside the tunnel, the enderman 12 away: the line from the eyes to the enderman's top passes under the roof's mouth)
    let pid = add_player(&mut w, 7.5, level);
    {
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) else { panic!("the player") };
        p.base.yaw = 90.0;
        p.living.pitch = 0.0;
    }
    let eid = add_enderman(&mut w, -4.5, None);
    let mut first = None;
    let mut lost = 0;
    for t in 0..400 {
        w.tick_entities();
        let s = state(&w, eid);
        if s.0.is_some() && first.is_none() {
            first = Some(t);
        }
        if first.is_some() && s.0.is_none() {
            lost += 1;
        }
    }
    eprintln!("stare dmd {dmd}: first target at {first:?}, ticks lost after {lost}, state {:?}", state(&w, eid));
    assert!(first.is_some_and(|t| t < 40), "the stare gives the enderman its target (dmd {dmd}, first {first:?})");
    assert_eq!(lost, 0, "it keeps the target while the player is out of its reach (dmd {dmd})");
}

#[test]
fn a_stared_at_enderman_keeps_its_target_when_the_player_is_in_a_low_space() {
    stare_case(false);
}

#[test]
fn a_stared_at_enderman_keeps_its_target_in_a_low_space_with_dynamic_mob_difficulty() {
    stare_case(true);
}
