//! The box a hit chip is placed in (`ParticleManager.handleBlockMining` reads `getMinX()` .. `getMaxZ()` of the block, the fields the
//! `Block.rayTrace` that found it left) per block and state: `World::hit_chip_bounds`. Each case names the Java method that sets the box.

use super::*;
use crate::chunk::Chunk;

const X: i32 = 2;
const Y: i32 = 64;
const Z: i32 = 2;
const FULL: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// Stone up to y 63 over 3 x 3 chunks.
fn plateau() -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

/// The chip box of block `id` / `meta` at (X, Y, Z) with the neighbours `around` ((dx, dz, id) of a block next to it) placed.
fn chip(id: i32, meta: i32, around: &[(i32, i32, i32)]) -> [f64; 6] {
    let mut w = plateau();
    for &(dx, dz, other) in around {
        assert!(w.set_block_with_metadata(X + dx, Y, Z + dz, other, 0, 3));
    }
    assert!(w.set_block_with_metadata(X, Y, Z, id, meta, 3));
    // (the placement's own updates may have changed the state, a rail without a slope to climb: the metadata set again, silently)
    w.set_block_metadata(X, Y, Z, meta, 0);
    w.hit_chip_bounds(X, Y, Z)
}

fn near(a: [f64; 6], b: [f64; 6]) -> bool {
    a.iter().zip(b.iter()).all(|(p, q)| (p - q).abs() < 1e-6)
}

/// The cases that differ from the table, collected so one run shows every one of them.
thread_local! {
    static FAILS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn check(name: &str, id: i32, meta: i32, around: &[(i32, i32, i32)], want: [f64; 6]) {
    let got = chip(id, meta, around);
    if !near(got, want) {
        FAILS.with(|f| f.borrow_mut().push(format!("{name} (id {id}, meta {meta}): got {got:?}, want {want:?}")));
    }
}

#[test]
fn the_chip_box_is_the_box_the_ray_trace_leaves_per_block_and_state() {
    // (name, id, meta, neighbours, box) - the Java method that sets the box is in the comment of each group
    // TrapdoorBlock.updateShape(metadata): 3/16 plate at the bottom, or the top with bit 8; open (bit 4): on the wall by metadata & 3
    check("closed floor trapdoor", 96, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.1875, 1.0]);
    check("closed ceiling trapdoor", 96, 8, &[], [0.0, 0.8125, 0.0, 1.0, 1.0, 1.0]);
    check("open trapdoor, facing 0", 96, 4, &[], [0.0, 0.0, 0.8125, 1.0, 1.0, 1.0]);
    check("open trapdoor, facing 1", 96, 5, &[], [0.0, 0.0, 0.0, 1.0, 1.0, 0.1875]);
    check("open trapdoor, facing 2", 96, 6, &[], [0.8125, 0.0, 0.0, 1.0, 1.0, 1.0]);
    check("open trapdoor, facing 3", 96, 7, &[], [0.0, 0.0, 0.0, 0.1875, 1.0, 1.0]);
    // SlabBlock.updateShape: the half by bit 8; the double slab is a full cube
    check("bottom slab", 44, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]);
    check("top slab", 44, 8, &[], [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]);
    check("double slab", 43, 0, &[], FULL);
    check("wooden bottom slab", 126, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]);
    check("wooden top slab", 126, 8, &[], [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]);
    // SnowLayerBlock.updateShape: 2 * (1 + layers) / 16.0F high
    check("1 snow layer", 78, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.125, 1.0]);
    check("4 snow layers", 78, 3, &[], [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]);
    check("8 snow layers", 78, 7, &[], FULL);
    // CarpetBlock.updateShape: 1 * (1 + 0) / 16.0F high
    check("carpet", 171, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]);
    // BedBlock.updateShape: setDefaultShape, 9/16 high
    check("bed", 26, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.5625, 1.0]);
    // DoorBlock.updateShape(combined metadata): a closed door of metadata 0 is a 3/16 board on the west side
    {
        let mut w = plateau();
        assert!(w.set_block_with_metadata(X, Y, Z, 64, 0, 3));
        assert!(w.set_block_with_metadata(X, Y + 1, Z, 64, 8, 3));
        let got = w.hit_chip_bounds(X, Y, Z);
        if !near(got, [0.0, 0.0, 0.0, 0.1875, 1.0, 1.0]) {
            FAILS.with(|f| f.borrow_mut().push(format!("closed door: got {got:?}")));
        }
    }
    // FenceBlock.updateShape: the post 3/8 .. 5/8, stretched to the sides a fence or a solid block is on
    check("lone fence", 85, 0, &[], [0.375, 0.0, 0.375, 0.625, 1.0, 0.625]);
    check("fence with an east neighbour", 85, 0, &[(1, 0, 85)], [0.375, 0.0, 0.375, 1.0, 1.0, 0.625]);
    check("fence with a north and a west neighbour", 85, 0, &[(0, -1, 85), (-1, 0, 85)], [0.0, 0.0, 0.0, 0.625, 1.0, 0.625]);
    // PaneBlock.updateShape: a lone pane is a full cross; with one neighbour a thin bar reaching that side
    check("lone glass pane", 102, 0, &[], [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    check("pane with a south neighbour", 102, 0, &[(0, 1, 102)], [0.4375, 0.0, 0.4375, 0.5625, 1.0, 1.0]);
    check("iron bars with an east neighbour", 101, 0, &[(1, 0, 101)], [0.4375, 0.0, 0.4375, 1.0, 1.0, 0.5625]);
    // WallBlock.updateShape (Block.rayTrace: no maxY 1.5): the post 1/4 .. 3/4
    check("lone cobblestone wall", 139, 0, &[], [0.25, 0.0, 0.25, 0.75, 1.0, 0.75]);
    // StairsBlock.rayTrace: the loop over the eight octants ends with stairType 7, the upper far corner, whatever the metadata
    check("stairs", 53, 0, &[], [0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
    check("upside-down stairs facing north", 53, 7, &[], [0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
    check("brick stairs", 108, 2, &[], [0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
    // CakeBlock.updateShape: (1 + 2 * bites) / 16 in from the west, 1/16 in from the other sides, 1/2 high
    check("whole cake", 92, 0, &[], [0.0625, 0.0, 0.0625, 0.9375, 0.5, 0.9375]);
    check("cake with 2 bites", 92, 2, &[], [0.3125, 0.0, 0.0625, 0.9375, 0.5, 0.9375]);
    // LadderBlock.updateShape(metadata): a 1/8 board on the wall (2: south)
    check("ladder on the south wall", 65, 2, &[], [0.0, 0.0, 0.875, 1.0, 1.0, 1.0]);
    check("ladder on the west wall", 65, 5, &[], [0.0, 0.0, 0.0, 0.125, 1.0, 1.0]);
    // VineBlock.updateShape: a sheet on the side it grows on (metadata & 2: the +x side)
    check("vine on the +x side", 106, 2, &[], [0.0, 0.0, 0.0, 0.0625, 1.0, 1.0]);
    // ButtonBlock.updateShape: 1/8 deep (1/16 pressed, bit 8), on the wall of metadata & 7
    check("stone button on the west wall", 77, 1, &[], [0.0, 0.375, 0.3125, 0.125, 0.625, 0.6875]);
    check("pressed stone button on the west wall", 77, 9, &[], [0.0, 0.375, 0.3125, 0.0625, 0.625, 0.6875]);
    // LeverBlock.updateShape: the floor lever (metadata 5)
    check("floor lever", 69, 5, &[], [0.25, 0.0, 0.25, 0.75, 0.6, 0.75]);
    // AbstractPressurePlateBlock.updateShape: 1/16 high, 1/32 high when pressed
    check("stone plate", 70, 0, &[], [0.0625, 0.0, 0.0625, 0.9375, 0.0625, 0.9375]);
    check("pressed stone plate", 70, 1, &[], [0.0625, 0.0, 0.0625, 0.9375, 0.03125, 0.9375]);
    // TorchBlock.rayTrace: the standing torch 0.2 wide, 0.6 high (metadata 5)
    check("standing torch", 50, 5, &[], [0.4, 0.0, 0.4, 0.6, 0.6, 0.6]);
    // AbstractRailBlock.rayTrace: flat 1/8, a slope (metadata 2..5) 5/8
    check("flat rail", 66, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.125, 1.0]);
    check("ascending rail", 66, 2, &[], [0.0, 0.0, 0.0, 1.0, 0.625, 1.0]);
    // SignBlock.updateShape: the wall sign is a board (metadata 2: on the south wall)
    check("wall sign", 68, 2, &[], [0.0, 0.28125, 0.875, 1.0, 0.78125, 1.0]);
    // EndPortalFrameBlock, DaylightDetectorBlock.updateShape, the constructors' boxes
    check("daylight detector", 151, 0, &[], [0.0, 0.0, 0.0, 1.0, 0.375, 1.0]);
    // ChestBlock.updateShape: 1/16 in from every side, 7/8 high, towards a chest next to it (north, south, west, east first)
    check("single chest", 54, 0, &[], [0.0625, 0.0, 0.0625, 0.9375, 0.875, 0.9375]);
    check("chest with a north chest", 54, 0, &[(0, -1, 54)], [0.0625, 0.0, 0.0, 0.9375, 0.875, 0.9375]);
    check("chest with an east chest", 54, 0, &[(1, 0, 54)], [0.0625, 0.0, 0.0625, 1.0, 0.875, 0.9375]);
    // AnvilBlock.updateShape: 3/4 wide across its facing
    check("anvil facing 0", 145, 0, &[], [0.125, 0.0, 0.0, 0.875, 1.0, 1.0]);
    check("anvil facing 1", 145, 1, &[], [0.0, 0.0, 0.125, 1.0, 1.0, 0.875]);
    // HopperBlock.updateShape: a full cube
    check("hopper", 154, 0, &[], FULL);
    // PistonBaseBlock.updateShape: a quarter shorter on the head's side when extended; PistonHeadBlock.updateShape: a quarter plate
    check("retracted piston", 33, 1, &[], FULL);
    check("extended piston facing up", 33, 9, &[], [0.0, 0.0, 0.0, 1.0, 0.75, 1.0]);
    check("piston head facing up", 34, 1, &[], [0.0, 0.75, 0.0, 1.0, 1.0, 1.0]);
    // no updateShape / rayTrace in the class: the fields as they are - Block's full cube until a collision query ran (the end portal
    // frame's and the brewing stand's addCollisions end with resetShape(), see the collision test below)
    check("stone", 1, 0, &[], FULL);
    check("cauldron", 118, 0, &[], FULL);
    check("end portal frame, fresh", 120, 0, &[], FULL);
    check("brewing stand, fresh", 117, 0, &[], FULL);
    let fails = FAILS.with(|f| f.borrow().clone());
    assert!(fails.is_empty(), "{} cases differ:
{}", fails.len(), fails.join("
"));
}

#[test]
fn a_collision_query_leaves_the_reset_shape_for_the_next_chip() {
    // EndPortalFrameBlock.addCollisions / BrewingStandBlock.addCollisions end with resetShape(): 13/16 and 1/8 high
    for (id, top) in [(120, 0.8125), (117, 0.125)] {
        let mut w = plateau();
        assert!(w.set_block_with_metadata(X, Y, Z, id, 0, 3));
        let around = crate::entity::Aabb::new(X as f64, Y as f64, Z as f64, X as f64 + 1.0, Y as f64 + 1.0, Z as f64 + 1.0);
        let _ = w.get_block_collisions(&around);
        assert!(near(w.hit_chip_bounds(X, Y, Z), [0.0, 0.0, 0.0, 1.0, top, 1.0]), "block {id}");
    }
}

#[test]
fn a_stairs_chip_box_is_the_same_whatever_the_ray_did_before() {
    // another stair's collision (octant boxes) left other bounds in the shared fields; the trace that found this one resets them
    let mut w = plateau();
    assert!(w.set_block_with_metadata(X, Y, Z, 53, 0, 3));
    w.block_bounds.insert(53, [0.0, 0.0, 0.0, 0.5, 0.5, 0.5]);
    assert!(near(w.hit_chip_bounds(X, Y, Z), [0.5, 0.5, 0.5, 1.0, 1.0, 1.0]));
}

#[test]
fn nothing_to_hit_gives_a_full_cube_and_no_panic() {
    let mut w = plateau();
    assert_eq!(w.hit_chip_bounds(X, Y, Z), FULL, "air");
    assert_eq!(w.hit_chip_bounds(X, -5, Z), FULL, "below the world");
    assert_eq!(w.hit_chip_bounds(X, 1000, Z), FULL, "above the world");
    assert!(w.set_block_with_metadata(X, Y, Z, 9, 0, 3));
    assert_eq!(w.hit_chip_bounds(X, Y, Z), FULL, "water");
}

#[test]
fn the_modern_trapdoor_switch_does_not_change_the_chip_box() {
    for modern in [false, true] {
        let mut w = plateau();
        w.modern_trapdoors = modern;
        assert!(w.set_block_with_metadata(X, Y, Z, 96, 0, 3));
        assert!(near(w.hit_chip_bounds(X, Y, Z), [0.0, 0.0, 0.0, 1.0, 0.1875, 1.0]), "modern {modern}");
    }
}
