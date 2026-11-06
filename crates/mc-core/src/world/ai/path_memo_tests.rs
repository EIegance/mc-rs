//! SRV-FARM: the path search memo (`path_memo.rs`) hits when nothing it depends on changed, misses when anything did, and every
//! answer equals a fresh search (and the pre-SP12 reference pathfinder) on random worlds with random edits.
use super::sp12_tests::{world, Lcg};
use super::*;
use crate::chunk::{Chunk, Section};

fn put(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32) {
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x, y & 15, z, id);
}

/// Stone up to y 60 over chunks -3..=3.
fn flat_world() -> World {
    let mut w = World::new(true);
    for cx in -3..=3 {
        for cz in -3..=3 {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..=60 {
                        put(&mut c, x, y, z, 1);
                    }
                }
            }
            w.insert_chunk(c);
        }
    }
    w
}

fn mob(x: f64, z: f64) -> EntityBase {
    let mut e = EntityBase::default();
    e.set_size(0.6, 1.8);
    e.set_position(x, 61.0, z);
    e.on_ground = true;
    e
}

fn find(w: &mut World, e: &EntityBase, target: (f64, f64, f64)) -> Option<Path> {
    w.find_path_to_entity(e, false, &Navigation::new(), target, 16.0, 3)
}

fn reference(w: &mut World, e: &EntityBase, target: (f64, f64, f64)) -> Option<Path> {
    w.ref_find_path(e, false, &Navigation::new(), target, (16.0f32 + 16.0f32) as i32, 16.0, 3).0
}

#[test]
fn hit_miss_and_invalidation() {
    let mut w = flat_world();
    let e = mob(2.5, 2.5);
    let t = (12.5, 61.0, 2.5);
    let want = reference(&mut w, &e, t);
    let p0 = find(&mut w, &e, t);
    assert_eq!(p0, want);
    assert!(p0.as_ref().is_some_and(|p| p.length > 5));
    // the first search of a key only notes it, the second one stores, the third is a hit
    assert_eq!((w.path_memo.stores, w.path_memo.hits), (0, 0));
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!((w.path_memo.stores, w.path_memo.hits), (1, 0));
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!((w.path_memo.stores, w.path_memo.hits), (1, 1));

    // a returned path is a copy: the caller walking it (current) does not change the next answer
    let mut mine = find(&mut w, &e, t).unwrap();
    mine.current = 4;
    mine.nodes.clear();
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 3);

    // a change far away (another chunk, and another section of the same chunk) keeps the entry
    w.set_block_with_metadata(40, 61, 40, 1, 0, 3);
    w.set_block_with_metadata(5, 200, 5, 1, 0, 3);
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 4, "edits outside the sections the search read do not invalidate");

    // a block placed on the way: stale, the search runs again and finds the way round
    let (bx, by, bz) = p0.as_ref().unwrap().nodes[p0.as_ref().unwrap().nodes.len() / 2];
    w.set_block_with_metadata(bx, by, bz, 1, 0, 3);
    w.set_block_with_metadata(bx, by + 1, bz, 1, 0, 3);
    let around = reference(&mut w, &e, t);
    assert_ne!(around, want);
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(w.path_memo.hits, 4, "stale entry: no hit");
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(find(&mut w, &e, t), around);
    assert_eq!(w.path_memo.hits, 6, "stored again, then two hits");
    // broken again: the original path is back
    w.set_block_with_metadata(bx, by, bz, 0, 0, 3);
    w.set_block_with_metadata(bx, by + 1, bz, 0, 0, 3);
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 6);

    // the target one block over, or the mob one block over: other keys
    let hits = w.path_memo.hits;
    for t2 in [(13.5, 61.0, 2.5), (12.5, 61.0, 3.5)] {
        for _ in 0..3 {
            assert_eq!(find(&mut w, &e, t2), reference(&mut w, &e, t2));
        }
    }
    let e2 = mob(3.5, 2.5);
    for _ in 0..3 {
        assert_eq!(find(&mut w, &e2, t), reference(&mut w, &e2, t));
    }
    assert_eq!(w.path_memo.hits, hits + 3, "the moved target / mob searched on their own keys (the third search of each hit)");
    // the same mob a little inside its cell: the same start cell, a hit
    let hits = w.path_memo.hits;
    let e3 = mob(3.7, 2.4);
    assert_eq!(find(&mut w, &e3, t), reference(&mut w, &e3, t));
    assert_eq!(w.path_memo.hits, hits + 1);
}

#[test]
fn a_door_toggled_in_the_way_invalidates() {
    let mut w = flat_world();
    // a wall across x = 8 for z in -8..8, 3 high, with a closed iron-free wooden door at z = 2
    for z in -8..8 {
        for y in 61..64 {
            w.set_block_with_metadata(8, y, z, 1, 0, 3);
        }
    }
    for (y, md) in [(61, 0), (62, 8)] {
        w.set_block_with_metadata(8, y, 2, 64, md, 3);
    }
    let e = mob(2.5, 2.5);
    let t = (12.5, 61.0, 2.5);
    let mut nav = Navigation::new();
    nav.can_open_doors = true;
    nav.can_walk_through_doors = true;
    let run = |w: &mut World| w.find_path_to_entity(&e, false, &nav, t, 16.0, 3);
    let closed = (0..4).map(|_| run(&mut w)).collect::<Vec<_>>();
    assert!(closed.iter().all(|p| *p == closed[0]));
    assert!(w.path_memo.hits >= 1);
    // open it (bit 4 of the lower half): a different set of walls, the memo must not answer from the closed door
    w.set_block_metadata(8, 61, 2, 4, 3);
    let open = (0..4).map(|_| run(&mut w)).collect::<Vec<_>>();
    assert!(open.iter().all(|p| *p == open[0]));
    // the reference for the open door
    let want = w.ref_find_path(&e, false, &nav, t, 32, 16.0, 3).0;
    assert_eq!(open[0], want);
    // close it again
    w.set_block_metadata(8, 61, 2, 0, 3);
    let again = (0..4).map(|_| run(&mut w)).collect::<Vec<_>>();
    assert_eq!(again[3], closed[0]);
}

#[test]
fn a_reloaded_chunk_is_not_trusted() {
    let mut w = flat_world();
    let e = mob(2.5, 2.5);
    let t = (12.5, 61.0, 2.5);
    for _ in 0..3 {
        find(&mut w, &e, t);
    }
    assert_eq!(w.path_memo.hits, 1);
    // chunk (0, 0) comes back as a copy with other blocks: the sections have new identities
    let mut c = w.chunks.remove(&(0, 0)).unwrap();
    put(&mut c, 6, 61, 2, 1);
    put(&mut c, 6, 62, 2, 1);
    let mut copy = c.clone();
    copy.sections[3].as_mut().unwrap().set_block(6, 13, 2, 1);
    w.insert_chunk(copy);
    let want = reference(&mut w, &e, t);
    assert_eq!(find(&mut w, &e, t), want);
    assert_eq!(w.path_memo.hits, 1);
}

/// Random worlds, repeated searches with random edits in between: every answer equals the pre-SP12 reference, and the memo (with
/// `verify`, which also runs the search on each hit and compares) is hit often.
#[test]
fn memoised_answers_equal_fresh_searches_with_random_edits() {
    let mut rng = Lcg(0x51_f4a2);
    let (mut hits, mut stores, mut searches) = (0, 0, 0);
    for round in 0..14 {
        let mut w = world(&mut rng);
        w.path_memo.verify = true;
        let mut cases = Vec::new();
        for _ in 0..10 {
            let mut e = EntityBase::default();
            let (wd, ht) = [(0.6f32, 1.8f32), (0.6, 0.8), (0.9, 1.3), (1.4, 1.6)][rng.next(4) as usize];
            e.set_size(wd, ht);
            e.set_position(rng.next(30) as f64 + 0.5, [62.0, 63.0, 64.0, 62.0][rng.next(4) as usize], rng.next(30) as f64 + 0.5);
            e.on_ground = true;
            let mut nav = Navigation::new();
            nav.can_walk_through_doors = rng.next(2) == 0;
            nav.can_open_doors = rng.next(2) == 0;
            nav.can_float = rng.next(3) == 0;
            nav.can_swim = rng.next(3) == 0;
            let in_water = rng.next(4) == 0;
            let target = (rng.next(36) as f64 - 3.0 + 0.5, (60 + rng.next(8)) as f64, rng.next(36) as f64 - 3.0 + 0.5);
            let range = [8.0f32, 16.0, 24.0, 40.0][rng.next(4) as usize];
            cases.push((e, nav, in_water, target, range));
        }
        for pass in 0..8 {
            for (e, nav, in_water, target, range) in &cases {
                let got = w.find_path_to_entity(e, *in_water, nav, *target, *range, 3);
                let want = w.ref_find_path(e, *in_water, nav, *target, (*range + 16.0f32) as i32, *range, 3).0;
                assert_eq!(got, want, "round {round} pass {pass}");
            }
            // edits near the action: stone, air, glass, fences, a door half, metadata
            for _ in 0..rng.next(6) {
                let (x, y, z) = (rng.next(34) - 2, 60 + rng.next(7), rng.next(34) - 2);
                match rng.next(5) {
                    0 => drop(w.set_block_with_metadata(x, y, z, 1, 0, 3)),
                    1 => drop(w.set_block_with_metadata(x, y, z, 0, 0, 3)),
                    2 => drop(w.set_block_with_metadata(x, y, z, 20, 0, 3)),
                    3 => drop(w.set_block_with_metadata(x, y, z, 85, 0, 3)),
                    _ => drop(w.set_block_metadata(x, y, z, rng.next(16), 3)),
                };
            }
        }
        hits += w.path_memo.hits;
        stores += w.path_memo.stores;
        searches += w.path_memo.searches;
    }
    assert!(stores > 100 && hits > 100 && hits * 8 > searches, "the memo was used: {hits} hits, {stores} stores, {searches} searches");
}
