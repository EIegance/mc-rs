//! SRV-RANDOM-TICK: the random-tick loop of `tick_chunks` and the leaf decay search do exactly what the vanilla-shaped code they replaced
//! did - the same blocks, the same draws of `World.random` and of the tick LCG, the same stale centre cell of the decay region - on random
//! forests with decay flags, over the edge of the loaded area; and the block-table bit sets give the answers of the block rows.
use super::*;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// A world of 10 x 10 chunks (-5..=4, the content in the middle 8 x 8) with a random forest of leaves (decay flags set on some, the player's bit on a few), logs, crops, grass and
/// a cactus here and there on a stone and grass floor, one player in the middle. `fill` is the extent of the content in chunks round 0.
fn forest(seed: u64, fill: i32, log_chance: u64) -> World {
    let mut w = World::new(true);
    for cx in -5..=4 {
        for cz in -5..=4 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut r = Lcg(seed);
    let e = fill * 16;
    for x in -e..e {
        for z in -e..e {
            for y in 56..60 {
                w.set_block_with_metadata(x, y, z, 1, 0, 0);
            }
            let top = if r.next(6) == 0 { 60 } else { 59 };
            w.set_block_with_metadata(x, 60, z, 2, 0, 0);
            if top == 60 {
                // a hill one block high, so some leaves sit on a section border (y 63 / 64 below)
                w.set_block_with_metadata(x, 61, z, 2, 0, 0);
            }
            match r.next(40) {
                0 => {
                    w.set_block_with_metadata(x, 62, z, 59, r.next(8) as i32, 0);
                }
                1 => {
                    w.set_block_with_metadata(x, 62, z, 81, 0, 0);
                }
                2 => {
                    w.set_block_with_metadata(x, 62, z, 6, 0, 0);
                }
                _ => {}
            }
        }
    }
    // the canopy rows 62..70: mostly leaves, some air; a log column now and then; the metadata: decay flag (8), player's (4), type
    for x in -e..e {
        for z in -e..e {
            if r.next(log_chance) == 0 {
                for y in 62..67 {
                    w.set_block_with_metadata(x, y, z, 17, 0, 0);
                }
            }
            for y in 63..70 {
                if w.get_block(x, y, z) == 0 && r.next(100) < 55 {
                    let m = [0, 8, 8, 8, 4, 12, 1, 9][r.next(8) as usize];
                    w.set_block_with_metadata(x, y, z, 18, m, 0);
                }
            }
        }
    }
    w.players = vec![(8.5, 70.0, 8.5)];
    w.random_tick_lcg = 0x5DEECE6;
    w.ambient_sound_cooldown = 300;
    w
}

/// The vanilla search as it was ported: the persistent 32^3 array, the fill of the 9^3 box, four spreading passes.
fn reference_leaves_tick(w: &mut World, region: &mut Vec<i32>, x: i32, y: i32, z: i32) {
    let m = w.get_block_metadata(x, y, z);
    if m & 8 == 0 || m & 4 != 0 {
        return;
    }
    const R: i32 = 4;
    const S: i32 = 32;
    const H: i32 = S / 2;
    let idx = |a: i32, b: i32, c: i32| ((a + H) * S * S + (b + H) * S + c + H) as usize;
    if region.is_empty() {
        *region = vec![0; (S * S * S) as usize];
    }
    if w.is_area_loaded_box(x - R - 1, y - R - 1, z - R - 1, x + R + 1, y + R + 1, z + R + 1) {
        let mut any_prev = false;
        for a in -R..=R {
            for b in -R..=R {
                for c in -R..=R {
                    let id = w.get_block(x + a, y + b, z + c);
                    region[idx(a, b, c)] = if id == 17 {
                        any_prev = true;
                        0
                    } else if id == 18 {
                        -2
                    } else {
                        -1
                    };
                }
            }
        }
        const OFFSETS: [isize; 6] = [-(S * S) as isize, (S * S) as isize, -S as isize, S as isize, -1, 1];
        for d in 1..=4 {
            if !any_prev {
                break;
            }
            let mut any = false;
            for a in -R..=R {
                for b in -R..=R {
                    for c in -R..=R {
                        let i = idx(a, b, c);
                        if region[i] == d - 1 {
                            for off in OFFSETS {
                                let j = (i as isize + off) as usize;
                                if region[j] == -2 {
                                    region[j] = d;
                                    any = true;
                                }
                            }
                        }
                    }
                }
            }
            any_prev = any;
        }
    }
    if region[idx(0, 0, 0)] >= 0 {
        w.set_block_metadata(x, y, z, m & -9, 4);
    } else {
        w.break_block(x, y, z);
    }
}

/// The random ticks of one chunk as they were before SRV-RANDOM-TICK (a lookup per section and per draw, the LCG in the world), with the
/// reference leaves.
fn reference_random_tick_sections(w: &mut World, region: &mut Vec<i32>, cx: i32, cz: i32) {
    let (x0, z0) = (cx * 16, cz * 16);
    for sy in 0..16 {
        let ticking = w.chunk(cx, cz).unwrap().sections[sy].as_ref().is_some_and(|s| s.random_ticking_block_count() > 0);
        if !ticking {
            continue;
        }
        for _ in 0..3 {
            let v = w.next_lcg();
            let (lx, lz, ly) = (v & 15, v >> 8 & 15, v >> 16 & 15);
            let s = w.chunk(cx, cz).unwrap().sections[sy].as_ref().unwrap();
            let id = s.get_block(lx, ly, lz);
            let oy = s.offset_y();
            if block::by_id(id).is_some_and(|b| b.ticks_randomly) {
                let (x, y, z) = (lx + x0, ly + oy, lz + z0);
                if id == 18 {
                    reference_leaves_tick(w, region, x, y, z);
                } else {
                    w.tick_block(id, x, y, z, None);
                }
            }
        }
    }
}

/// Blocks, metadata, the world's Random, the LCG, the stale centre cell and the entity count: what the two runs must agree on.
fn state(w: &mut World) -> (u64, i64, i32, usize) {
    state_in(w, -64, 64)
}

fn state_in(w: &mut World, lo: i32, hi: i32) -> (u64, i64, i32, usize) {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for x in lo..hi {
        for z in lo..hi {
            for y in 54..72 {
                h.write_i32(w.get_block(x, y, z) | w.get_block_metadata(x, y, z) << 12);
            }
        }
    }
    (h.finish(), w.random.internal_seed(), w.random_tick_lcg, w.entity_map.len())
}

fn compare(seed: u64, fill: i32, log_chance: u64, ticks: usize) {
    let (mut a, mut b) = (forest(seed, fill, log_chance), forest(seed, fill, log_chance));
    let mut region = Vec::new();
    assert_eq!(state(&mut a), state(&mut b), "the worlds start equal");
    let start = state(&mut a);
    // (the chunks in a scrambled order, the way the ticking set is; the content's 8 x 8; the one-chunk ring round it is loaded, so the neighbour reads of the edge are answered)
    let mut order: Vec<(i32, i32)> = (-4..=3).flat_map(|x| (-4..=3).map(move |z| (x, z))).collect();
    let mut r = Lcg(seed ^ 0xABCDEF);
    for t in 0..ticks {
        for i in (1..order.len()).rev() {
            order.swap(i, r.next(i as u64 + 1) as usize);
        }
        for &(cx, cz) in &order {
            a.random_tick_sections(cx, cz);
            reference_random_tick_sections(&mut b, &mut region, cx, cz);
        }
        let (sa, sb) = (state(&mut a), state(&mut b));
        assert_eq!(sa, sb, "seed {seed}: the worlds differ after tick {t}");
        // the stale centre cell of the decay region is the only state the search keeps
        assert_eq!(a.decay_center, if region.is_empty() { 0 } else { region[16 * 32 * 32 + 16 * 32 + 16] }, "seed {seed}: the centre cell after tick {t}");
    }
    assert_ne!(start, state(&mut a), "seed {seed}: something happened (leaves decayed, crops grew)");
}

#[test]
fn the_random_tick_loop_and_the_decay_search_match_the_ported_vanilla_code() {
    // a dense forest with few logs (most flagged leaves decay), one with many logs (they survive at distance 1 to 4), and content that
    // runs over the edge of the 17 x 17 loaded chunks (the player's 15 x 15 ticking area is inside; the decay box at the border is not)
    compare(1, 4, 200, 60);
    compare(2, 4, 25, 60);
    compare(3, 2, 60, 60);
}

#[test]
fn a_leaf_at_the_edge_of_the_loaded_area_reuses_the_last_centre_cell() {
    // the area check fails (the box reaches an unloaded chunk): vanilla reads the centre of the array as the last call left it
    let build = || {
        let mut w = World::new(true);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        for (x, y, z, id, m) in [(0, 64, 0, 18, 8), (1, 64, 0, 17, 0), (3, 64, 3, 18, 8), (14, 64, 14, 18, 8), (29, 64, 29, 18, 8), (28, 64, 28, 18, 8), (29, 64, 30, 17, 0)] {
            w.set_block_with_metadata(x, y, z, id, m, 0);
        }
        w
    };
    let (mut a, mut b) = (build(), build());
    let mut region = Vec::new();
    // (0,64,0) reaches the log next to it (centre 1); (29,64,29): its box reaches chunk 2, unloaded: the stale 1, it stays; (3,64,3) has no
    // log in reach (-2, decays); (28,64,28) at the edge again: the stale -2, decays; (14,64,14) searched, -2
    for &(x, y, z) in &[(0, 64, 0), (29, 64, 29), (3, 64, 3), (28, 64, 28), (14, 64, 14)] {
        a.leaves_tick(x, y, z);
        reference_leaves_tick(&mut b, &mut region, x, y, z);
        assert_eq!(state_in(&mut a, -16, 32), state_in(&mut b, -16, 32), "after the tick at {x} {y} {z}");
    }
    // a leaf with no flag, or the player's, is not searched
    a.set_block_with_metadata(2, 64, 2, 18, 4, 0);
    a.leaves_tick(2, 64, 2);
    assert_eq!(a.get_block(2, 64, 2), 18);
}

#[test]
fn the_decay_distance_is_the_nearest_log_through_leaves() {
    let mut w = World::new(true);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    // a row of leaves 0..=6 along x at y 64, a log at x = 7: the leaf at x gets 7 - x steps (at most 4), else it decays
    for x in 0..=6 {
        w.set_block_with_metadata(x, 64, 0, 18, 8, 0);
    }
    w.set_block_with_metadata(7, 64, 0, 17, 0, 0);
    let got: Vec<i32> = (0..=6).map(|x| w.decay_distance(x, 64, 0)).collect();
    assert_eq!(got, vec![-2, -2, -2, 4, 3, 2, 1]);
    // not a leaf: a log is 0, anything else -1
    assert_eq!(w.decay_distance(7, 64, 0), 0);
    assert_eq!(w.decay_distance(7, 65, 0), -1);
}

#[test]
fn the_block_table_bit_sets_give_the_answers_of_the_rows() {
    for id in 0..4096 {
        assert_eq!(block::ticks_randomly(id), block::by_id(id).is_some_and(|b| b.ticks_randomly), "ticks_randomly of {id}");
        assert_eq!(block::is_stairs(id), block::by_id(id).is_some_and(|b| b.class == "StairsBlock"), "is_stairs of {id}");
    }
}

/// `LeavesBlock.decayRegion` is the one static array of `Block.LEAVES`: the centre cell a dimension's leaf left carries over to the next world
/// (the statics move between the worlds when the server switches), not only to the next tick of the same one.
#[test]
fn the_stale_decay_centre_travels_with_the_shared_statics() {
    let mut a = World::new(true);
    for cx in -1..=1 {
        for cz in -1..=1 {
            a.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    a.set_block_with_metadata(8, 64, 8, 18, 8, 0);
    // no log in reach: the search finds nothing (centre -2) and the leaf decays
    a.leaves_tick(8, 64, 8);
    assert_eq!(a.decay_center, -2);
    let mut b = World::new(true);
    b.put_statics(a.take_statics());
    assert_eq!(b.decay_center, -2);
}

/// The locked chest (95) ticks randomly and removes itself (`AprilFoolsChestBlock.tick`); the drop damage of the blocks that have one
/// (`getDropItemMetadata`); a falling block of an id that is no block lands without a crash (vanilla's `Block.BY_ID[block]` fails there).
#[test]
fn the_locked_chest_removes_itself_and_odd_falling_blocks_do_not_crash() {
    let mut w = World::new(true);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    w.set_block_with_metadata(3, 70, 3, 95, 0, 0);
    assert!(block::ticks_randomly(95));
    w.tick_block(95, 3, 70, 3, None);
    assert_eq!(w.get_block(3, 70, 3), 0);
    assert_eq!(super::drops::drop_item_metadata(35, 14), 14);
    assert_eq!(super::drops::drop_item_metadata(17, 9), 1);
    assert_eq!(super::drops::drop_item_metadata(21, 0), 4);
    assert_eq!(super::drops::drop_item_metadata(155, 4), 2);
    assert_eq!(super::drops::drop_item_metadata(145, 9), 2);
    assert_eq!(super::drops::drop_item_metadata(1, 7), 0);
    w.set_block_with_metadata(5, 63, 5, 1, 0, 0);
    for tile in [-3, 253, 5000] {
        let mut f = crate::entity::FallingBlockEntity::new(5.5, 64.0, 5.5, tile, 0);
        f.falling_ticks = 5;
        f.base.on_ground = true;
        w.falling_tick_after_move(&mut f);
        assert!(f.base.removed, "tile {tile}");
    }
}
