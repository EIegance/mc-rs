//! BP-DUST (`bp_dust_dots`): a right-click switches a lone redstone dust between a dot and a cross; a dot powers only down, a cross all four sides;
//! a connected dust takes no click; the crosses are saved with the chunk; with the switch off the dust is 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::world::mining::BlockUse;
use mc_backports::{Backports, Feature};

const DUST: i32 = 55;
const LEVER: i32 = 69;
const TORCH: i32 = 76;

fn on() -> Backports {
    Backports::none().with(Feature::DustDots, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks with the backports `b`.
fn plateau(b: Backports) -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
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
            c.populate_height_map(true);
            w.insert_chunk(c);
        }
    }
    w.backports = b;
    w
}

/// A dust at (x, 64, z); with `powered` a lit redstone torch under the stone below it powers it (15).
fn dust(w: &mut World, x: i32, z: i32, powered: bool) {
    if powered {
        assert!(w.set_block_with_metadata(x, 62, z, TORCH, 5, 3));
    }
    assert!(w.set_block_with_metadata(x, 64, z, DUST, 0, 3));
}

fn click(w: &mut World, x: i32, z: i32) -> BlockUse {
    w.block_use(x, 64, z, 0, 0.0, None)
}

/// What the four neighbours at the sides of the dust (2, 64, 2) get from it (north, south, west, east).
fn sides(w: &mut World) -> [i32; 4] {
    // (a stone block beside the dust asks it for its direct signal; the cells are air at first)
    let mut out = [0; 4];
    for (i, (dx, dz)) in [(0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().enumerate() {
        w.set_block_with_metadata(2 + dx, 64, 2 + dz, 1, 0, 2);
        out[i] = w.get_direct_neighbor_signal(2 + dx, 64, 2 + dz);
        w.set_block_with_metadata(2 + dx, 64, 2 + dz, 0, 0, 2);
    }
    out
}

#[test]
fn a_right_click_switches_a_lone_dust_between_dot_and_cross() {
    let mut w = plateau(on());
    dust(&mut w, 2, 2, false);
    assert!(!w.dust_is_cross(2, 64, 2), "a dust is a dot when it is placed");
    assert_eq!(click(&mut w, 2, 2), BlockUse::Used);
    assert!(w.dust_is_cross(2, 64, 2));
    assert_eq!(w.chunk(0, 0).unwrap().dust_cross.len(), 1);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Used);
    assert!(!w.dust_is_cross(2, 64, 2), "and a dot again");
    assert!(w.chunk(0, 0).unwrap().dust_cross.is_empty(), "nothing stays marked");
    // a click on anything else is not taken by it
    assert_eq!(click(&mut w, 5, 5), BlockUse::Nothing);
    // the dust itself, asked directly (the server's way for a click with an item in hand that placed nothing)
    assert!(w.dust_use(2, 64, 2) && w.dust_is_cross(2, 64, 2));
    assert!(!w.dust_use(5, 64, 5), "no dust there");
}

#[test]
fn a_dust_with_anything_beside_it_ignores_the_click() {
    let mut w = plateau(on());
    // beside another dust
    dust(&mut w, 2, 2, false);
    dust(&mut w, 3, 2, false);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Nothing);
    assert_eq!(click(&mut w, 3, 2), BlockUse::Nothing);
    assert!(!w.dust_is_cross(2, 64, 2) && !w.dust_is_cross(3, 64, 2));
    // beside a lever (a signal source), on the far side of the plateau
    dust(&mut w, 8, 8, false);
    assert!(w.set_block_with_metadata(8, 64, 9, LEVER, 5, 3));
    assert_eq!(click(&mut w, 8, 8), BlockUse::Nothing);
    // a cross that gets a neighbour takes no click either (and the one beside it is not a cross)
    dust(&mut w, 12, 12, false);
    assert_eq!(click(&mut w, 12, 12), BlockUse::Used);
    dust(&mut w, 13, 12, false);
    assert_eq!(click(&mut w, 12, 12), BlockUse::Nothing);
    assert!(!w.dust_is_cross(13, 64, 12));
}

#[test]
fn a_dot_powers_only_the_block_under_it_and_a_cross_all_four_sides() {
    let mut w = plateau(on());
    dust(&mut w, 2, 2, true);
    // the dust asked from the block under it (direction 1): both shapes
    assert_eq!(w.get_direct_signal(2, 64, 2, 1), 15);
    // the sides: a dot nothing, a cross every side
    assert_eq!(sides(&mut w), [0, 0, 0, 0], "a dot");
    assert_eq!(click(&mut w, 2, 2), BlockUse::Used);
    assert_eq!(sides(&mut w), [15, 15, 15, 15], "a cross");
    assert_eq!(w.get_direct_signal(2, 64, 2, 1), 15);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Used);
    assert_eq!(sides(&mut w), [0, 0, 0, 0], "a dot again");
    // the unpowered dust gives nothing in either shape
    let mut w = plateau(on());
    dust(&mut w, 2, 2, false);
    assert_eq!(sides(&mut w), [0, 0, 0, 0]);
}

#[test]
fn with_the_switch_off_the_lone_dust_is_1_6_4s_and_takes_no_click() {
    let mut w = plateau(Backports::none());
    dust(&mut w, 2, 2, true);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Nothing);
    assert!(!w.dust_use(2, 64, 2));
    assert!(w.chunk(0, 0).unwrap().dust_cross.is_empty());
    assert_eq!(sides(&mut w), [15, 15, 15, 15], "1.6.4's lone dust powers all four sides");
    // a cell that a world kept from a time the switch was on changes nothing
    w.dust_set_cell(2, 64, 2, true);
    assert_eq!(sides(&mut w), [15, 15, 15, 15]);
    // the master switch off is the empty set: the same
    let mut w = plateau(Backports::from_settings(&|k| (k == "backports").then_some(false)));
    dust(&mut w, 2, 2, true);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Nothing);
    assert_eq!(sides(&mut w), [15, 15, 15, 15]);
}

#[test]
fn the_dust_taking_the_signal_of_a_connected_line_is_unchanged_by_the_switch() {
    // two dust side by side with power 15 at the west one: the line powers what 1.6.4's line powers, dot and cross cells aside
    for b in [on(), Backports::none()] {
        let mut w = plateau(b);
        dust(&mut w, 2, 2, true);
        dust(&mut w, 3, 2, false);
        w.set_block_with_metadata(1, 64, 2, 1, 0, 2);
        w.set_block_with_metadata(4, 64, 2, 1, 0, 2);
        // the line runs east-west: it powers the blocks at its two ends, not the ones beside it
        assert_eq!(w.get_direct_neighbor_signal(1, 64, 2), 15);
        assert_eq!(w.get_direct_neighbor_signal(4, 64, 2), 14);
        w.set_block_with_metadata(2, 64, 1, 1, 0, 2);
        assert_eq!(w.get_direct_neighbor_signal(2, 64, 1), 0);
    }
}

#[test]
fn the_crosses_are_saved_and_loaded_with_their_chunk() {
    let mut w = plateau(on());
    dust(&mut w, 2, 2, false);
    dust(&mut w, 9, 9, false);
    dust(&mut w, -3, -3, false);
    for (x, z) in [(2, 2), (-3, -3)] {
        assert_eq!(click(&mut w, x, z), BlockUse::Used);
    }
    // (the chunk (0, 0) has one cross and one dot, the chunk (-1, -1) a cross at local 13, 13)
    for (cx, cz, cross, dot) in [(0, 0, (2, 2), (9, 9)), (-1, -1, (13, 13), (0, 0))] {
        let level = w.chunk(cx, cz).unwrap().write_nbt(0, true, &[]);
        let back = Chunk::load_level(level, cx, cz, true, &mut Vec::new()).expect("a valid chunk").expect("a chunk");
        assert!(back.is_cross(cross.0, 64, cross.1), "chunk ({cx}, {cz})");
        assert!(!back.is_cross(dot.0, 64, dot.1));
        assert_eq!(back.cross_positions(), vec![(cross.0, 64, cross.1)]);
        assert_eq!(back.get_block(cross.0, 64, cross.1), DUST);
    }
    // a chunk with no cross has no tag at all (the file is as 1.6.4 wrote it), and a cell without a dust is not saved
    let mut other = plateau(on());
    assert!(!other.chunk(0, 0).unwrap().write_nbt(0, true, &[]).contains("MCRS.Cross"));
    other.chunk_mut(0, 0).unwrap().set_cross(5, 64, 5, true);
    assert!(!other.chunk(0, 0).unwrap().write_nbt(0, true, &[]).contains("MCRS.Cross"), "no dust there");
}

#[test]
fn a_cross_goes_with_its_dust() {
    let mut w = plateau(on());
    dust(&mut w, 2, 2, false);
    assert_eq!(click(&mut w, 2, 2), BlockUse::Used);
    assert!(w.set_block_with_metadata(2, 64, 2, 0, 0, 3));
    assert!(w.chunk(0, 0).unwrap().dust_cross.is_empty(), "the mark went when the dust did");
    dust(&mut w, 2, 2, false);
    assert!(!w.dust_is_cross(2, 64, 2), "a new dust there is a dot");
    // a stale mark (a dust that went while the switch was off) is not a cross for a block that is not a dust
    w.dust_set_cell(6, 64, 6, true);
    assert!(!w.dust_is_cross(6, 64, 6));
}

#[test]
fn clicks_and_marks_in_chunks_that_are_not_loaded_do_nothing() {
    let mut w = plateau(on());
    assert!(!w.dust_set_cell(400, 64, 400, true), "no chunk there");
    assert!(!w.dust_is_cross(400, 64, 400));
    assert!(!w.dust_set_cell(400, 64, 400, false));
    assert!(w.chunk(25, 25).is_none());
}
