//! `LivingEntity.travel` (1.6.4): on a client world (`isMultiplayer`) a body standing in a chunk that has not arrived (the `EmptyChunk`,
//! not `loaded`) sinks slowly (velocity -0.1, then the 0.98 drag) instead of falling with gravity, and rests at the bottom of the world.

use mc_core::chunk::Chunk;
use mc_core::entity::PlayerEntity;
use mc_core::world::World;

fn client() -> World {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    w
}

fn body(w: &mut World, y: f64) -> PlayerEntity {
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    p.base.eye_height = 1.62;
    p.base.set_position(8.5, y, 8.5);
    p.spawn_protection_ticks = 0;
    p
}

fn tick(w: &mut World, p: &mut PlayerEntity) {
    w.player_travel_input(p, 0.0, 0.0, false, false, false);
}

#[test]
fn a_body_in_a_chunk_that_has_not_arrived_sinks_slowly() {
    let mut w = client();
    let mut p = body(&mut w, 64.0);
    for _ in 0..20 {
        tick(&mut w, &mut p);
    }
    // 19 moves of 0.098 (the first tick still has no velocity); gravity would have taken it down by about 40 blocks
    assert!((p.base.y - (64.0 - 19.0 * 0.098)).abs() < 1e-6, "y = {}", p.base.y);
    assert!((p.base.velocity_y + 0.098).abs() < 1e-9);
}

#[test]
fn the_sink_stops_at_the_bottom_of_the_world() {
    let mut w = client();
    let mut p = body(&mut w, 0.0);
    for _ in 0..5 {
        tick(&mut w, &mut p);
    }
    assert_eq!((p.base.y, p.base.velocity_y), (0.0, 0.0));
}

#[test]
fn once_the_chunk_arrives_gravity_is_back() {
    let mut w = client();
    let mut p = body(&mut w, 64.0);
    tick(&mut w, &mut p);
    assert!((p.base.velocity_y + 0.098).abs() < 1e-9);
    w.insert_chunk(Chunk::empty(0, 0));
    tick(&mut w, &mut p);
    assert!((p.base.velocity_y - (-0.098 - 0.08) * 0.98f32 as f64).abs() < 1e-9, "vy = {}", p.base.velocity_y);
}

/// A server world (not `isMultiplayer`) keeps plain gravity in a loaded chunk.
#[test]
fn a_server_body_is_unchanged() {
    let mut w = World::new(true);
    w.log_changes = false;
    w.insert_chunk(Chunk::empty(0, 0));
    let mut p = body(&mut w, 64.0);
    tick(&mut w, &mut p);
    assert!((p.base.velocity_y + 0.0784).abs() < 1e-3, "vy = {}", p.base.velocity_y);
}
