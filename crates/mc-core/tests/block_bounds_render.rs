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

// ---- INTEG-SCAN (CLIENT-PLAN-3): the table pass equals the one-by-one scans

/// Blocks the scans care about (fences, slabs, stairs, chests, furnaces, ...) and some they do not, with air most of the time.
fn scatter(w: &mut World, ox: i32, oy: i32, oz: i32, seed: u64) {
    const POOL: [i32; 22] = [0, 0, 0, 0, 0, 1, 3, 85, 113, 44, 126, 67, 53, 108, 109, 134, 54, 61, 130, 52, 116, 145];
    let mut s = seed;
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let pick = (s >> 33) as usize % (POOL.len() * 6);
                if pick < POOL.len() {
                    w.set_block_with_metadata(ox + x, oy + y, oz + z, POOL[pick], (s >> 20) as i32 & 15, 3);
                }
            }
        }
    }
}

fn bounds_of(w: &World) -> Vec<(i32, [f64; 6])> {
    (0..4096).filter_map(|id| w.block_bounds.get(&id).map(|b| (id, b))).collect()
}

fn entity_keys(w: &World, cx: i32, cz: i32) -> Vec<(i32, i32, i32)> {
    let c = w.chunk(cx, cz).expect("chunk");
    let mut v = Vec::new();
    for y in 0..256 {
        for z in 0..16 {
            for x in 0..16 {
                if c.block_entities.get(&mc_core::chunk::BlockPos { x, y, z }).is_some() {
                    v.push((x, y, z));
                }
            }
        }
    }
    v
}

#[test]
fn the_class_table_is_what_the_registry_says_for_every_id() {
    let t = mc_core::world::class_table();
    for id in 0..4096i32 {
        let be = id != 0 && mc_core::block::by_id(id).is_some_and(|b| b.has_block_entity);
        let shape = matches!(id, 85 | 113 | 44 | 126) || mc_core::block::is_stairs(id);
        assert_eq!(t[id as usize] & mc_core::world::ENTITY_CLASS != 0, be, "block entity class of {id}");
        assert_eq!(t[id as usize] & mc_core::world::SHAPE_CLASS != 0, shape && id != 0, "shape class of {id}");
    }
}

#[test]
fn the_table_pass_leaves_the_same_shapes_and_block_entities_as_the_cell_scan() {
    for seed in [1u64, 7, 99] {
        let mut a = server::start_with(42, WorldGeneratorType::Default, true).world;
        let mut b = server::start_with(42, WorldGeneratorType::Default, true).world;
        for sy in [64, 192] {
            scatter(&mut a, 0, sy, 0, seed + sy as u64);
            scatter(&mut b, 0, sy, 0, seed + sy as u64);
        }
        for sy in [64, 192, 208, 0] {
            a.render_section_bounds(0, sy, 0);
            b.render_section_bounds_fast(0, sy, 0);
            assert_eq!(bounds_of(&a), bounds_of(&b), "shapes after section {sy} (seed {seed})");
        }
        // block entities: some stored before (a chest that exists is left alone), the rest made
        let _ = a.get_block_entity(1, 64, 1);
        let _ = b.get_block_entity(1, 64, 1);
        for sy in [64, 192, 208] {
            for y in sy..sy + 16 {
                for z in 0..16 {
                    for x in 0..16 {
                        let id = a.get_block(x, y, z);
                        if id != 0 && mc_core::block::by_id(id).is_some_and(|p| p.has_block_entity) {
                            let _ = a.get_block_entity(x, y, z);
                        }
                    }
                }
            }
            b.touch_section_block_entities(0, sy, 0);
        }
        let (ka, kb) = (entity_keys(&a, 0, 0), entity_keys(&b, 0, 0));
        assert!(!ka.is_empty(), "the scatter holds block entities");
        assert_eq!(ka, kb, "block entities (seed {seed})");
    }
}

#[test]
fn a_section_with_no_blocks_does_nothing_and_does_not_panic() {
    let mut w = server::start_with(42, WorldGeneratorType::Default, true).world;
    // (a section above the terrain: no shape, no block entity)
    w.render_section_bounds_fast(0, 240, 0);
    w.touch_section_block_entities(0, 240, 0);
    let before = bounds_of(&w);
    w.render_section_bounds_fast(0, 224, 0);
    assert_eq!(before, bounds_of(&w));
}
