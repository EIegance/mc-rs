//! SERVER_PERF SP12: the memoised and pooled path search equals the plain one (same path, same `closest`, same pool counter,
//! same loaded chunks) on random worlds of open ground, walls, doors, water, lava, rails, fences and gates.
use super::*;
use crate::chunk::{Chunk, Section};

fn put(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32, md: i32) {
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x, y & 15, z, id);
    s.set_metadata(x, y & 15, z, md);
}

pub(super) struct Lcg(pub u64);
impl Lcg {
    pub(super) fn next(&mut self, n: u32) -> i32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as u32 % n) as i32
    }
}

pub(super) fn world(rng: &mut Lcg) -> World {
    let mut w = World::new(true);
    let kinds: [(i32, i32); 28] = [
        (1, 0), (9, 0), (8, 0), (11, 0), (64, 0), (64, 4), (64, 8), (96, 0), (66, 0), (85, 0), (107, 4), (139, 0), (20, 0), (70, 0),
        // passable and solid blocks of the id-only classes: tall grass, torch, sign, web, ladder, vine, fire, wire, snow layer, wooden plate,
        // iron door, nether fence, chest, slab, stairs, flowing lava
        (31, 1), (50, 5), (63, 3), (30, 0), (65, 2), (106, 1), (51, 0), (55, 0), (78, 1), (72, 0), (71, 0), (113, 0), (54, 2), (44, 0),
    ];
    for cx in -7..=8 {
        for cz in -7..=8 {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    let ground = 60 + (rng.next(8) / 6);
                    for y in 0..=ground {
                        put(&mut c, x, y, z, 1, 0);
                    }
                    // sprinkles of everything above the ground
                    if rng.next(5) == 0 {
                        let (id, md) = kinds[rng.next(28) as usize];
                        let y0 = ground + 1 + rng.next(2);
                        for y in y0..y0 + 1 + rng.next(3) {
                            put(&mut c, x, y, z, id, md);
                        }
                    }
                    // pits
                    if rng.next(40) == 0 {
                        let id = if rng.next(2) == 0 { 11 } else { 9 };
                        for y in ground - rng.next(4)..=ground {
                            put(&mut c, x, y, z, id, 0);
                        }
                    }
                }
            }
            w.insert_chunk(c);
        }
    }
    w
}

#[test]
fn memo_search_equals_plain_search() {
    let mut rng = Lcg(0x5eed_1234);
    let (mut found, mut none, mut memo_cells) = (0, 0, 0);
    let mut w_stats = (0, 0);
    for round in 0..40 {
        let mut w = world(&mut rng);
        for _ in 0..12 {
            let mut e = EntityBase::default();
            let (wd, ht) = [(0.6f32, 1.8f32), (0.6, 0.8), (0.9, 1.3), (1.4, 1.6), (0.3, 0.7)][rng.next(5) as usize];
            e.set_size(wd, ht);
            e.set_position(rng.next(30) as f64 + 0.5, [62.0, 63.0, 64.0, 62.0, 63.0, 64.0, 62.0, 63.0, 64.0, 62.0, 63.0, 64.0, 2.0, 254.0, 255.0, 0.0][rng.next(16) as usize], rng.next(30) as f64 + 0.5);
            e.lava_blind = rng.next(6) == 0;
            e.on_ground = true;
            let mut nav = Navigation::new();
            nav.can_walk_through_doors = rng.next(2) == 0;
            nav.can_open_doors = rng.next(2) == 0;
            nav.can_float = rng.next(3) == 0;
            nav.can_swim = rng.next(3) == 0;
            let in_water = rng.next(4) == 0;
            let (tx, ty, tz) = (rng.next(40) - 5, [60 + rng.next(8), 60 + rng.next(8), 60 + rng.next(8), 60 + rng.next(8), 60 + rng.next(8), 60 + rng.next(8), 60 + rng.next(8), 0, 255, 254][rng.next(10) as usize], rng.next(40) - 5);
            let range = [4.0f32, 10.0, 16.0, 24.0, 40.0, 60.0, 70.0][rng.next(7) as usize];
            let safe_fall = 3;
            let to_entity = rng.next(3) == 0;
            let mut results = Vec::new();
            let mut traces = Vec::new();
            for memo in [false, true, true] {
                let mut s = w.path_search.take().unwrap_or_default();
                s.use_memo = memo;
                w.path_search = Some(s);
                let (pool_before, chunks_before) = (w.vec3_pool.clone(), w.chunks.map().len());
                let p = if to_entity {
                    w.find_path_to_entity(&e, in_water, &nav, (tx as f64 + 0.5, ty as f64, tz as f64 + 0.5), range, safe_fall)
                } else {
                    w.find_path_to(&e, in_water, &nav, tx, ty, tz, range, safe_fall)
                };
                assert_eq!(format!("{pool_before:?}"), format!("{:?}", w.vec3_pool), "pool counter, round {round}");
                assert_eq!(chunks_before, w.chunks.map().len(), "chunks loaded, round {round}");
                if memo {
                    memo_cells += w.path_search.as_ref().unwrap().memo.bands.len();
                }
                results.push(p);
                traces.push(w.path_search.as_ref().unwrap().trace.clone());
            }
            // the pathfinder as it was before PATH-PERF: same path, same pops in the same order
            let (reference, ref_trace) = if to_entity {
                w.ref_find_path(&e, in_water, &nav, (tx as f64 + 0.5, ty as f64, tz as f64 + 0.5), (range + 16.0f32) as i32, range, safe_fall)
            } else {
                let t = ((tx as f32 + 0.5f32) as f64, (ty as f32 + 0.5f32) as f64, (tz as f32 + 0.5f32) as f64);
                w.ref_find_path(&e, in_water, &nav, t, (range + 8.0f32) as i32, range, safe_fall)
            };
            assert_eq!(reference, results[0], "round {round}: old pathfinder vs plain");
            for t in &traces {
                assert_eq!(&ref_trace, t, "round {round}: pop order");
            }
            if let Some(s) = w.path_search.as_ref() {
                w_stats = (w_stats.0 + s.dense_stats.0, w_stats.1 + s.dense_stats.1);
            }
            assert_eq!(results[0], results[1], "round {round}: memo vs plain");
            assert_eq!(results[0], results[2], "round {round}: reused memo vs plain");
            match &results[0] {
                Some(p) if p.length > 1 => found += 1,
                _ => none += 1,
            }
        }
    }
    let (began, left) = w_stats;
    assert!(began > 100 && left > 5 && left < began, "dense node index: began {began}, left {left}");
    assert!(memo_cells > 10_000, "the memo was used: {memo_cells} bands");
    assert!(found > 50 && none > 20, "the scenarios should mix paths and failures: {found} paths, {none} without");
}

/// Time of the searches without / with the memo, alternating, equal results asserted. With `SP12_BENCH` set (testpar `--env
/// SP12_BENCH=1`, release profile) it runs 5 rounds and fails with the table as its message; without, one quick round.
#[test]
fn sp12_bench() {
    let bench = std::env::var_os("SP12_BENCH").is_some();
    let mut report = String::new();
    let mut rng = Lcg(0xbeef);
    let mut w = world(&mut rng);
    let mut cases = Vec::new();
    for _ in 0..if bench { 600 } else { 40 } {
        let mut e = EntityBase::default();
        e.set_size(0.6, 1.8);
        e.set_position(rng.next(30) as f64 + 0.5, 62.0, rng.next(30) as f64 + 0.5);
        e.on_ground = true;
        let target = (rng.next(40) as f64 + 0.5, 62.0, rng.next(40) as f64 + 0.5);
        let range = [10.0f32, 16.0, 16.0, 24.0][rng.next(4) as usize];
        cases.push((e, target, range));
    }
    let nav = Navigation::new();
    for round in 0..if bench { 5 } else { 1 } {
        let mut ms = [0.0f64; 3];
        let mut results = [0usize; 3];
        // the pathfinder before PATH-PERF
        let t = std::time::Instant::now();
        for (e, target, range) in &cases {
            results[2] += w.ref_find_path(e, false, &nav, *target, (*range + 16.0f32) as i32, *range, 3).0.map_or(0, |p| p.nodes.len());
        }
        ms[2] = t.elapsed().as_secs_f64() * 1000.0;
        for (i, memo) in [false, true].into_iter().enumerate() {
            let mut s = w.path_search.take().unwrap_or_default();
            s.use_memo = memo;
            w.path_search = Some(s);
            let t = std::time::Instant::now();
            for (e, target, range) in &cases {
                results[i] += w.find_path_to_entity(e, false, &nav, *target, *range, 3).map_or(0, |p| p.nodes.len());
            }
            ms[i] = t.elapsed().as_secs_f64() * 1000.0;
        }
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0], results[2]);
        report += &format!(
            "round {round}: old {:.1} ms, new without memo {:.1} ms, new {:.1} ms (old / new {:.2}x)\n",
            ms[2], ms[0], ms[1], ms[2] / ms[1]
        );
    }
    assert!(!bench, "bench result:\n{report}");
}

/// `within_range` is `sqrt_f(d) < range` for every squared distance a search can make and ranges around the usual ones.
#[test]
fn within_range_equals_the_root_test() {
    let ranges = [0.0f32, 1.0, 4.0, 10.0, 16.0, 24.0, 28.1, 28.100002, 38.4, 40.0, 60.0, 96.5, 1.0e6, f32::INFINITY, f32::NAN, -3.0];
    for range in ranges {
        let rb = range_bounds(range);
        for d in 0..200_000u32 {
            let d = d as f32;
            assert_eq!(within_range(d, range, rb), sqrt_f(d) < range, "d {d} range {range}");
        }
    }
    // squares of the ranges and their neighbours in f32
    for range in [5.0f32, 7.5, 12.25, 33.0, 64.0, 91.0] {
        let rb = range_bounds(range);
        let sq = range * range;
        let (mut lo, mut hi) = (sq, sq);
        for _ in 0..64 {
            lo = f32::from_bits(lo.to_bits() - 1);
            hi = f32::from_bits(hi.to_bits() + 1);
            for d in [lo, hi, sq] {
                assert_eq!(within_range(d, range, rb), sqrt_f(d) < range, "d {d} range {range}");
            }
        }
    }
}
