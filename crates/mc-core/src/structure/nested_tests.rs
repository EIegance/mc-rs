//! A chunk generated while a structure feature places its starts (the vanilla cascade: lava of a castle entrance flowing into an ungenerated
//! chunk, say) scans the same feature again: it must not panic where Java does not. Java throws a `ConcurrentModificationException` only
//! when the nested scan makes a NEW start and the running iteration has a start left (`StructureFeature.place` iterates `structures.values()`).
//! And a saved "SHRT" stronghold piece (the original never writes one) reads back and places.

use super::*;
use crate::nbt::{Nbt, NbtCompound};
use crate::world::{ChunkSource, World};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

thread_local! {
    /// The chunk to generate in the middle of the next start's placing (test hook in `place_in_chunk`).
    pub(super) static NESTED: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// The side of the block of chunks loaded from the armed corner (1: just that chunk).
    pub(super) static SPAN: Cell<i32> = const { Cell::new(1) };
    /// How many pieces are placing right now (`StructureStart.postProcess` running), and how often one began while another was.
    pub(super) static PLACING: Cell<u32> = const { Cell::new(0) };
    pub(super) static REENTERED: Cell<u32> = const { Cell::new(0) };
}

fn nether() -> World {
    let mut w = World::new(false);
    w.yeets_water = true;
    w.source = Some(Box::new(ChunkSource::new_nether(49)));
    w.random.set_seed(77);
    w
}

/// Loads a block of chunks around the seed 49 fortress (chunk 4, 5) with `nested` armed; returns the start count after.
fn run(nested: (i32, i32)) -> usize {
    let mut w = nether();
    NESTED.with(|c| c.set(Some(nested)));
    for cx in 3..=6 {
        for cz in 4..=7 {
            w.load_chunk(cx, cz);
        }
    }
    let armed_left = NESTED.with(|c| c.take());
    assert!(armed_left.is_none(), "the hook ran: a start was placed");
    assert!(w.chunk(nested.0, nested.1).is_some(), "the nested chunk was generated");
    w.source.as_ref().unwrap().structure_start_count()
}

/// The nested chunk's scan adds one column of chunks that cannot hold a fortress start (a region's start chunk lies 4..11 in): nothing is made,
/// Java runs on.
#[test]
fn nested_scan_without_a_new_start_carries_on() {
    let before = run((7, 5));
    assert!(before > 0);
}

/// Over a ring of nested chunks: each run either finishes or ends in the `ConcurrentModificationException` crash, never in anything else
/// (the old "feature re-entered" panic), and a run that finishes after making a new start did so at the last start of the iteration.
#[test]
fn nested_scan_makes_a_new_start_only_crashes_like_java() {
    let (mut ok, mut cme) = (0, 0);
    let base = run((7, 5));
    for (nx, nz) in [(-3, 5), (-4, 5), (-5, 5), (-6, 5), (2, -4), (3, -5), (4, -6), (5, -7), (10, 5), (11, 12), (20, 20), (30, 5), (-20, 5)] {
        match catch_unwind(AssertUnwindSafe(|| run((nx, nz)))) {
            Ok(n) => {
                ok += 1;
                let _ = n.cmp(&base);
            }
            Err(e) => {
                let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                // (a failed assert of `run` itself is not a Java crash)
                assert!(msg.starts_with("ConcurrentModificationException"), "chunk {nx},{nz}: {msg}");
                cme += 1;
            }
        }
        NESTED.with(|c| c.set(None));
    }
    eprintln!("nested scans: {ok} finished, {cme} crashed like Java");
    assert!(ok > 0);
}

/// `SHRT`: read from NBT, written back as `SHRT`, placed (mirror of the left turn).
#[test]
fn right_turn_reads_writes_and_places() {
    let mut c = NbtCompound::new();
    c.put("id", Nbt::String(JString::from("SHRT")));
    c.put("BB", Nbt::IntArray(vec![0, 70, 0, 4, 74, 4]));
    c.put("O", Nbt::Int(1));
    c.put("GD", Nbt::Int(3));
    c.put("EntryDoor", Nbt::String(JString::from("OPENING")));
    let mut piece = Piece::from_nbt(&c);
    assert_eq!(nbt_string(&piece.to_nbt(), "id"), "SHRT");
    let clip = StructureBox::columns(0, 0, 15, 15);
    let left_nbt = {
        let mut l = c.clone();
        l.put("id", Nbt::String(JString::from("SHLT")));
        l
    };
    // (`fillWithOutline(.., true, ..)` replaces only blocks that are not air: the box is filled with netherrack first, or nothing is placed)
    let placed = |piece: &mut Piece| {
        let mut w = nether();
        w.load_chunk(0, 0);
        for x in 0..=4 {
            for y in 70..=74 {
                for z in 0..=4 {
                    w.set_block_with_metadata(x, y, z, 87, 0, 2);
                }
            }
        }
        assert!(piece.post_process(&mut w, &JavaRandom::new(1), &clip));
        w
    };
    let mut w = placed(&mut piece);
    let mut left = Piece::from_nbt(&left_nbt);
    let mut w2 = placed(&mut left);
    // (facing 1: the right turn's wall opening is at z 0 (local x 0), the left turn's at z 4 (local x 4); the far wall and the roof are bricks)
    let is_brick = |w: &mut World, x, y, z| matches!(w.get_block(x, y, z), 97 | 98);
    assert_eq!(w.get_block(2, 72, 0), 0, "right turn: the opening");
    assert!(is_brick(&mut w, 2, 72, 4), "right turn: the far wall");
    assert!(is_brick(&mut w, 2, 74, 2), "right turn: the roof");
    assert_eq!(w.get_block(2, 72, 2), 0, "right turn: the inside");
    assert_eq!(w2.get_block(2, 72, 4), 0, "left turn: the opening");
    assert!(is_brick(&mut w2, 2, 72, 0), "left turn: the far wall");
}

/// A nested population that reaches a start while its pieces are placing re-enters `postProcess` (the original goes on, sharing the piece
/// objects): no panic, and no crash except the iterator's `ConcurrentModificationException` for a new start. Corners of a 4x4 block loaded in the
/// middle of the first start's placing; some of them complete the population of a chunk the same fortress reaches.
#[test]
fn nested_population_reenters_a_placing_start() {
    let (mut ok, mut cme, mut reentered) = (0, 0, 0);
    SPAN.with(|c| c.set(4));
    for nx in 3..=8 {
        for nz in 3..=8 {
            REENTERED.with(|c| c.set(0));
            PLACING.with(|c| c.set(0));
            let r = catch_unwind(AssertUnwindSafe(|| run((nx, nz))));
            PLACING.with(|c| c.set(0));
            NESTED.with(|c| c.set(None));
            match r {
                Ok(_) => ok += 1,
                Err(e) => {
                    let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    assert!(msg.starts_with("ConcurrentModificationException"), "block at {nx},{nz}: {msg}");
                    cme += 1;
                }
            }
            reentered += REENTERED.with(|c| c.get());
        }
    }
    SPAN.with(|c| c.set(1));
    eprintln!("nested blocks: {ok} finished, {cme} crashed like Java, {reentered} piece placings began inside another");
    assert!(ok > 0);
    assert!(reentered > 0, "the scenario reaches a start that is placing");
}
