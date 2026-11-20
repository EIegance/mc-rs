//! BP-AIR (`bp_air_refill`) on a world: out of the water the air rises 4 a tick, for a player and for a mob, and a client predicts the same rule. Under
//! the water the count is what it was. With the switch off the air is 300 the first tick out of the water (1.6.4).

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind, PlayerEntity};
use mc_backports::{Backports, Feature};

const WATER: u8 = 9;

fn refill() -> Backports {
    Backports::none().with(Feature::AirRefill, true)
}

/// Stone to y 49, water up to y 63, over 7 x 7 chunks; a survival player on the surface at (8.5, 64, 8.5), the backports `b`.
fn lake(b: Backports) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = if y < 50 { 1 } else { WATER };
            }
        }
    }
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.spawn_animals = true;
    w.do_mob_spawning = false;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    surface(&mut p);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// The player's head in the water: the eyes at 61.6, under the surface at 64.
fn dive(p: &mut PlayerEntity) {
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 60.0, 8.5, 0.0, 0.0);
}

fn surface(p: &mut PlayerEntity) {
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
}

/// One tick of the player's `LivingEntity.baseTick`; the air after it.
fn tick(w: &mut World, p: &mut PlayerEntity) -> i32 {
    w.player_base_tick(p);
    p.living.breath
}

#[test]
fn off_the_air_is_300_the_first_tick_out_of_the_water() {
    let (mut w, mut p) = lake(Backports::none());
    p.living.breath = 40;
    assert_eq!(tick(&mut w, &mut p), 300);
}

#[test]
fn on_the_air_climbs_four_a_tick_and_stops_at_300() {
    let (mut w, mut p) = lake(refill());
    p.living.breath = 0;
    for n in 1..=75 {
        assert_eq!(tick(&mut w, &mut p), (4 * n).min(300), "tick {n}");
    }
    assert_eq!(tick(&mut w, &mut p), 300, "a full breath stays full");
}

#[test]
fn under_the_water_the_count_goes_down_as_before_on_and_off() {
    for b in [Backports::none(), refill()] {
        let (mut w, mut p) = lake(b);
        dive(&mut p);
        p.living.breath = 300;
        assert_eq!(tick(&mut w, &mut p), 299, "{b:?}");
        assert_eq!(tick(&mut w, &mut p), 298, "{b:?}");
        p.living.breath = 5;
        assert_eq!(tick(&mut w, &mut p), 4, "{b:?}");
    }
}

#[test]
fn back_under_the_water_mid_refill_keeps_the_partial_air() {
    let (mut w, mut p) = lake(refill());
    p.living.breath = 0;
    assert_eq!(tick(&mut w, &mut p), 4);
    assert_eq!(tick(&mut w, &mut p), 8);
    assert_eq!(tick(&mut w, &mut p), 12);
    dive(&mut p);
    assert_eq!(tick(&mut w, &mut p), 11, "the partial air counts down from where it was");
    surface(&mut p);
    assert_eq!(tick(&mut w, &mut p), 15, "and climbs again from there");
}

#[test]
fn a_mob_out_of_the_water_refills_as_well() {
    for (b, want) in [(Backports::none(), 300), (refill(), 44)] {
        let (mut w, _p) = lake(b);
        let mut m = w.new_animal(MobKind::Pig, 8.5, 64.0, 8.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, 8.5, 64.0, 8.5, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        let id = w.next_entity_id;
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.living.breath = 40;
        }
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the pig") };
        assert_eq!(m.living.breath, want, "{b:?}");
    }
}

#[test]
fn a_client_predicts_the_same_rule_out_of_the_water() {
    for (b, want) in [(Backports::none(), 300), (refill(), 4)] {
        let (mut w, p) = lake(b);
        let mut breath = 0;
        w.client_drown_tick(&p.base, &mut breath, &p.living.random, &[], None);
        assert_eq!(breath, want, "{b:?}");
    }
}
