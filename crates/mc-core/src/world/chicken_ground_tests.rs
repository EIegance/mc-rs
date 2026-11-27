//! PT22-B1: a chicken (server side) that walks on a floor stands on it EXACTLY: the tracker sends `floor(y * 32)`, so a y a hair under the floor's top
//! (3.9999999999999996) reaches the client as one step below it, where the client's own physics let the chicken sink through the floor (not on the
//! ground: the wings flap).
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind};

#[test]
fn a_chicken_walking_on_a_floor_has_exactly_the_height_of_the_floor_on_every_ground_tick() {
    let mut w = World::new(false);
    w.difficulty = 2;
    w.do_mob_spawning = false;
    for cx in -8..=8 {
        for cz in -8..=8 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -30..30 {
        for z in -30..30 {
            w.set_block_with_metadata(x, 63, z, 2, 0, 2);
        }
    }
    let mut ids = Vec::new();
    for i in 0..6 {
        let (x, z) = (f64::from(i) * 1.7 + 0.3, f64::from(i) * 0.9 - 2.1);
        let mut m = w.new_animal(MobKind::Chicken, x, 64.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 64.0, z, 0.0, 0.0);
        ids.push(w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded"));
    }
    let (mut ground, mut off) = (0, Vec::new());
    for t in 0..1200 {
        w.tick_sandbox(vec![(0.5, 64.0, 0.5)]);
        for id in &ids {
            let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { continue };
            if t > 5 && m.base.on_ground {
                ground += 1;
                if m.base.y != 64.0 {
                    off.push(format!("t{t} y={:?} floor(y*32)={}", m.base.y, (m.base.y * 32.0).floor()));
                }
            }
        }
    }
    assert!(ground > 1000, "the chickens stood on the floor for {ground} chicken-ticks");
    assert!(off.is_empty(), "{} of {ground} ground ticks off the floor's height, e.g. {:?}", off.len(), &off[..off.len().min(6)]);
}
