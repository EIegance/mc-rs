//! The bounds the shared `Block` objects keep (P7-2): what `RenderChunk.compile` leaves in a stair's, a fence's and a slab's bounds (the last block
//! of the class rendered in the section's y, z, x order wins), and that worlds given one handle read each other's leftovers.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;
use mc_core::world::World;

/// `getCollisionShape` of the block at a position, relative to the cell.
fn shape(w: &mut World, id: i32, x: i32, y: i32, z: i32) -> [f64; 6] {
    let b = w.collision_shape(id, x, y, z).expect("a box");
    [b.min_x - x as f64, b.min_y - y as f64, b.min_z - z as f64, b.max_x - x as f64, b.max_y - y as f64, b.max_z - z as f64]
}

fn build(w: &mut World) {
    // fences: A alone, then B with C beside it to the east; the loop (y, z, x) ends on C, whose west arm reaches B
    w.set_block_with_metadata(2, 200, 2, 85, 0, 3);
    w.set_block_with_metadata(5, 200, 5, 85, 0, 3);
    w.set_block_with_metadata(6, 200, 5, 85, 0, 3);
    // slabs: a lower half, then an upper half (metadata 8) after it
    w.set_block_with_metadata(3, 200, 8, 44, 0, 3);
    w.set_block_with_metadata(4, 200, 8, 44, 8, 3);
    // a stair facing east (metadata 0) with nothing beside it: the base half, then the inner shape (the upper half of the east side)
    w.set_block_with_metadata(9, 200, 9, 67, 0, 3);
}

#[test]
fn a_section_build_leaves_the_last_fence_slab_and_stair_it_rendered() {
    let mut w = server::start_with(42, WorldGeneratorType::Default, true).world;
    build(&mut w);
    w.render_section_bounds(0, 192, 0);
    assert_eq!(shape(&mut w, 85, 6, 200, 5), [0.0, 0.0, 0.375, 0.625, 1.0, 0.625], "the last fence: its west arm, 1 high");
    assert_eq!(shape(&mut w, 44, 4, 200, 8), [0.0, 0.5, 0.0, 1.0, 1.0, 1.0], "the last slab: the upper half");
    assert_eq!(shape(&mut w, 67, 9, 200, 9), [0.5, 0.5, 0.0, 1.0, 1.0, 1.0], "the stair: the inner shape");
    // the same section built again changes nothing, and another section (no blocks of the classes) leaves them be
    w.render_section_bounds(0, 208, 0);
    assert_eq!(shape(&mut w, 85, 6, 200, 5), [0.0, 0.0, 0.375, 0.625, 1.0, 0.625]);
}

#[test]
fn a_collision_after_the_build_resets_a_stair_to_a_full_cube() {
    let mut w = server::start_with(42, WorldGeneratorType::Default, true).world;
    build(&mut w);
    w.render_section_bounds(0, 192, 0);
    // `StairsBlock.addCollisions` ends with `setShape(0, 0, 0, 1, 1, 1)`: an entity's move beside the stair
    let probe = mc_core::entity::Aabb::new(8.5, 200.0, 8.5, 9.5, 201.0, 9.5);
    let _ = w.get_block_collisions(&probe);
    assert_eq!(shape(&mut w, 67, 9, 200, 9), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn worlds_given_one_handle_read_each_others_leftovers() {
    let mut a = server::start_with(42, WorldGeneratorType::Default, true).world;
    let mut b = server::start_with(42, WorldGeneratorType::Default, true).world;
    build(&mut a);
    build(&mut b);
    b.share_block_bounds(a.block_bounds.clone());
    a.render_section_bounds(0, 192, 0);
    // b never built a section: it reads what a's build left in the block objects
    assert_eq!(shape(&mut b, 85, 6, 200, 5), [0.0, 0.0, 0.375, 0.625, 1.0, 0.625]);
    assert_eq!(shape(&mut b, 44, 4, 200, 8), [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]);
    // a world of its own (no handle given) has its own
    let mut c = server::start_with(42, WorldGeneratorType::Default, true).world;
    build(&mut c);
    assert_ne!(shape(&mut c, 85, 6, 200, 5), [0.0, 0.0, 0.375, 0.625, 1.0, 0.625]);
}
