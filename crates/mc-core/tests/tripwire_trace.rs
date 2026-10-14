//! A ray through a tripwire string (block 132): `TripwireBlock.updateShape` sets its bounds from the metadata (a thin
//! band of 0.09375 high on the ground, 0.5 high when suspended, 0.0625..0.15625 when attached to a hook) and its
//! `getCollisionShape` is null, so a ray trace that does not ignore blocks without collision hits the band's top face
//! and one that does passes through. Before the port knew 132 these rays panicked ("ray tracing through block 132").

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;

fn world_with_string(meta: i32) -> mc_core::world::World {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    for x in -2..=2 {
        for z in -2..=2 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
        }
    }
    world.set_block_with_metadata(0, 200, 0, 132, meta, 3);
    world
}

#[test]
fn ray_hits_the_top_of_a_grounded_tripwire() {
    let mut world = world_with_string(0);
    // straight down onto the string: the band is 0..0.09375 of the block (y = 200 .. 200.09375)
    let hit = world.ray_trace((0.5, 205.0, 0.5), (0.5, 195.0, 0.5)).expect("the string is hit");
    assert_eq!((hit.x, hit.y, hit.z), (0, 200, 0));
    assert_eq!(hit.point.1.to_bits(), (200.0f64 + 0.09375f32 as f64).to_bits());
}

#[test]
fn ray_misses_a_grounded_tripwire_above_its_band() {
    let mut world = world_with_string(0);
    // a ray that stays above the band (y >= 200.1) does not meet the string
    assert!(world.ray_trace((0.5, 205.0, 0.5), (0.5, 200.5, 0.5)).is_none());
}

#[test]
fn every_tripwire_state_traces_without_panicking() {
    // metadata bits: 1 powered, 2 suspended (no solid block below), 4 attached to a hook (in updateShape only)
    let mut world = world_with_string(0);
    for meta in 0..16 {
        world.set_block_with_metadata(0, 200, 0, 132, meta, 3);
        let _ = world.ray_trace((0.5, 205.0, 0.5), (0.5, 195.0, 0.5));
        let _ = world.ray_trace((0.5, 200.5, -3.0), (0.5, 200.5, 3.0));
        let _ = world.ray_trace((-3.0, 200.05, 0.5), (3.0, 200.05, 0.5));
    }
}

#[test]
fn a_tripwire_without_collision_is_passed_through_when_asked() {
    let mut world = world_with_string(0);
    // ignoreBlocksWithoutCollision: getCollisionShape is null, so the string is passed; the stone below is hit
    let hit = world.ray_trace_ext((0.5, 205.0, 0.5), (0.5, 195.0, 0.5), true).expect("the stone is hit");
    assert_eq!((hit.x, hit.y, hit.z), (0, 199, 0));
}
