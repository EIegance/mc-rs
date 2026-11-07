//! DEEP-HUNT: the SRV-FARM path memo (`path_memo.rs`) over the rows of a deep and tall world (-128..512). It used to be off there; its sections
//! are now indexed by their signed number, and a search that read outside the world's rows is still never stored.
use super::*;
use crate::chunk::Chunk;

/// A deep and tall world (rows -128..512) with a stone floor at y -61 over -40..40 (chunks -3..=3 loaded).
fn deep_world() -> World {
    let mut w = World::new(true);
    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..40 {
        for z in -40..40 {
            w.set_block_with_metadata(x, -61, z, 1, 0, 2);
        }
    }
    w
}

fn deep_mob(x: f64, y: f64, z: f64) -> EntityBase {
    let mut e = EntityBase::default();
    e.set_size(0.6, 1.8);
    e.set_position(x, y, z);
    e.on_ground = true;
    e
}

fn find(w: &mut World, e: &EntityBase, target: (f64, f64, f64)) -> Option<Path> {
    w.find_path_to_entity(e, false, &Navigation::new(), target, 16.0, 3)
}

/// The answer of a search that does not ask the memo.
fn fresh(w: &mut World, e: &EntityBase, target: (f64, f64, f64)) -> Option<Path> {
    w.path_memo.enabled = false;
    let p = find(w, e, target);
    w.path_memo.enabled = true;
    p
}

#[test]
fn the_memo_hits_below_y_zero() {
    let mut w = deep_world();
    w.path_memo.verify = true;
    let e = deep_mob(2.5, -60.0, 2.5);
    let t = (12.5, -60.0, 2.5);
    let want = fresh(&mut w, &e, t);
    assert!(want.as_ref().is_some_and(|p| p.length > 5), "a path along the floor at y -60");
    // the first search notes the key, the second stores, the third is a hit (and `verify` runs the search again and compares)
    for _ in 0..3 {
        assert_eq!(find(&mut w, &e, t), want);
    }
    assert_eq!((w.path_memo.stores, w.path_memo.hits), (1, 1), "stored and hit in the Deep");

    // an edit in a section the search never read (another chunk, a surface section): the entry stays
    w.set_block_with_metadata(40, -61, 40, 1, 0, 3);
    w.set_block_with_metadata(5, 200, 5, 1, 0, 3);
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 2);

    // a wall built in the Deep across the way (a section the search read): stale, the search runs again and goes round
    w.path_memo.verify = false;
    let hits = w.path_memo.hits;
    for z in -8..8 {
        for y in -60..-57 {
            w.set_block_with_metadata(7, y, z, 1, 0, 3);
        }
    }
    let around = fresh(&mut w, &e, t);
    assert_ne!(around, want);
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(w.path_memo.hits, hits, "stale entry: no hit");
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(w.path_memo.hits, hits + 2, "stored again, then hit");
    // the wall removed again: the first answer is back, from a fresh search
    for z in -8..8 {
        for y in -60..-57 {
            w.set_block_with_metadata(7, y, z, 0, 0, 3);
        }
    }
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, hits + 2);
}

#[test]
fn a_deep_chunk_that_comes_back_is_not_trusted() {
    let mut w = deep_world();
    let e = deep_mob(2.5, -60.0, 2.5);
    let t = (12.5, -60.0, 2.5);
    for _ in 0..3 {
        find(&mut w, &e, t);
    }
    assert_eq!(w.path_memo.hits, 1);
    // chunk (0, 0) comes back as a copy (new section objects, so new stamps) with a wall in its Deep section
    let c = w.chunks.remove(&(0, 0)).unwrap();
    let mut copy = c.clone();
    for z in 0..16 {
        for y in -60..-57 {
            assert!(copy.set_block(6, y, z, 1, 0, true));
        }
    }
    w.insert_chunk(copy);
    let want = fresh(&mut w, &e, t);
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 1, "no hit on the copy's sections");
}

#[test]
fn a_search_that_reads_below_the_bottom_row_is_not_stored() {
    // the bottom row is -128; a mob standing on a floor at -128 makes the search read the row below, which no section stamp covers
    let mut w = deep_world();
    for x in -40..40 {
        for z in -40..40 {
            w.set_block_with_metadata(x, -128, z, 1, 0, 2);
        }
    }
    let e = deep_mob(2.5, -127.0, 2.5);
    let t = (12.5, -127.0, 2.5);
    let want = fresh(&mut w, &e, t);
    for _ in 0..5 {
        assert_eq!(find(&mut w, &e, t), want);
    }
    assert_eq!((w.path_memo.stores, w.path_memo.hits), (0, 0), "a search that read outside the rows is never kept");
}

#[test]
fn the_budget_is_part_of_the_key_and_cuts_the_search() {
    let mut w = deep_world();
    let e = deep_mob(2.5, -60.0, 2.5);
    let t = (30.5, -60.0, 2.5);
    // (a range of 40, as a hunter's: the 28 blocks to the target are inside it)
    let find = |w: &mut World, e: &EntityBase, t| w.find_path_to_entity(e, false, &Navigation::new(), t, 40.0, 3);
    let fresh = |w: &mut World, e: &EntityBase, t| {
        w.path_memo.enabled = false;
        let p = find(w, e, t);
        w.path_memo.enabled = true;
        p
    };
    let full = fresh(&mut w, &e, t);
    assert!(full.as_ref().is_some_and(|p| p.length > 20));
    // a budget of 5 expansions ends the search early: the answer is the closest node so far (shorter than the whole way)
    w.path_budget = 5;
    let cut = fresh(&mut w, &e, t);
    assert!(cut.as_ref().is_none_or(|p| p.length < full.as_ref().unwrap().length), "{cut:?}");
    // the memo keeps the two apart
    w.path_budget = 0;
    for _ in 0..3 {
        assert_eq!(find(&mut w, &e, t), full);
    }
    w.path_budget = 5;
    for _ in 0..3 {
        assert_eq!(find(&mut w, &e, t), cut);
    }
    w.path_budget = 0;
    assert_eq!(find(&mut w, &e, t), full);
}
