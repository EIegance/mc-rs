//! NP4b: an animal's fall damage resets its love. `AnimalEntity.takeDamage` sets `inLoveTimer = 0` (after the invulnerability check,
//! before `LivingEntity.takeDamage`), and `LivingEntity.takeFallDamage` passes the fall to it through `takeDamage(FALL, ceil(d - 3))`.
//! A chicken's `takeFallDamage` is empty, so a loved chicken keeps its timer; a loved cow that does not fall keeps it too. The direct
//! fall is also the oracle `npfall` (`oracle_npfall.rs`); these are the plain world tests of the same rule.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind, PathMob, PlayerEntity};

/// A plateau of stone (y 0..=63) over 7 x 7 chunks, animals kept, no mob spawning, and a survival player at (8.5, 64, 8.5).
fn plateau() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    // (an entity ticks only with the 65 x 65 blocks around it loaded)
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.spawn_animals = true;
    w.do_mob_spawning = false;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// An animal of `kind` at (2.5, `y`, 8.5), loved for `love` ticks; returns its entity id.
fn loved_animal(w: &mut World, kind: MobKind, y: f64, love: i32) -> u64 {
    let mut m: PathMob = w.new_animal(kind, 2.5, y, 8.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 2.5, y, 8.5, 0.0, 0.0);
    m.in_love = love;
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

fn join(w: &mut World, p: PlayerEntity) {
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
}

fn tick(w: &mut World, id: u64, n: usize) {
    for _ in 0..n {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
}

/// (in_love, health, on_ground) of the animal `id`.
fn state(w: &World, id: u64) -> (i32, f32, bool) {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => (m.in_love, m.living.health, m.base.on_ground),
        _ => panic!("a mob"),
    }
}

#[test]
fn a_loved_cow_that_falls_and_is_hurt_is_out_of_love() {
    let (mut w, p) = plateau();
    join(&mut w, p);
    // dropped 6 blocks onto the stone: ceil(6 - 3) = 3 damage, and the love goes with it
    let cow = loved_animal(&mut w, MobKind::Cow, 70.0, 600);
    let (_, h0, _) = state(&w, cow);
    tick(&mut w, cow, 60);
    let (love, health, on_ground) = state(&w, cow);
    assert!(on_ground, "the cow landed");
    assert!(health < h0, "the fall hurt the cow");
    assert_eq!(love, 0, "AnimalEntity.takeDamage: inLoveTimer = 0 on the fall's damage");
}

#[test]
fn a_loved_cow_that_stays_on_the_ground_keeps_its_love() {
    let (mut w, p) = plateau();
    join(&mut w, p);
    let cow = loved_animal(&mut w, MobKind::Cow, 64.0, 600);
    tick(&mut w, cow, 60);
    let (love, _, on_ground) = state(&w, cow);
    assert!(on_ground);
    assert!(love > 0 && love < 600, "no fall, no damage: the timer only counts down ({love})");
}

#[test]
fn a_loved_chicken_that_falls_keeps_its_love() {
    let (mut w, p) = plateau();
    join(&mut w, p);
    // ChickenEntity.takeFallDamage is empty: no damage, no reset
    let chicken = loved_animal(&mut w, MobKind::Chicken, 70.0, 600);
    let (_, h0, _) = state(&w, chicken);
    tick(&mut w, chicken, 60);
    let (love, health, on_ground) = state(&w, chicken);
    assert!(on_ground, "the chicken landed");
    assert_eq!(health, h0, "a chicken takes no fall damage");
    assert!(love > 0, "a chicken that fell keeps its timer ({love})");
}
