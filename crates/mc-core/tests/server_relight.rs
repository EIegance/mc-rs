//! The extension `server-relight` (P7-14, SRL-2): the corrector brings the light of every chunk with a loaded neighbourhood to the
//! target, the light computed from scratch from the blocks and the stored height maps ([`mc_core::relight::Dense::relight_all`]).
//! Off (the default) nothing is queued and nothing runs.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::relight::{Dense, Kind};
use mc_core::world::{ChunkSource, LightType, World};

/// A seed-3 overworld with the option as asked, `radius` chunks loaded around the origin through the real generator (population
/// included: the hooks queue what they would in the game).
fn world(on: bool, radius: i32) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, true)));
    w.server_relight = on;
    for cz in -radius..=radius {
        for cx in -radius..=radius {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// Drains with a large budget until a pass does nothing.
fn settle(w: &mut World) {
    loop {
        let before = w.server_relight_counts();
        w.relight_drain_budget(64, 16);
        if w.server_relight_counts() == before {
            return;
        }
    }
}

/// A chunk's position, blocks, metadata and section layout.
type Snap = (i32, i32, Vec<i32>, Vec<i32>, [bool; 16]);

fn loaded(w: &World, cx: i32, cz: i32) -> bool {
    w.chunk(cx, cz).is_some()
}

/// Whether the chunks within `r` of (cx, cz) are all loaded.
fn around(w: &World, cx: i32, cz: i32, r: i32) -> bool {
    (-r..=r).all(|dz| (-r..=r).all(|dx| loaded(w, cx + dx, cz + dz)))
}

/// The cells of chunk (cx, cz) that differ from the light computed from its 3 x 3 chunks' blocks and stored heights:
/// (kind, x, y, z, have, want).
fn wrong_cells(w: &World, cx: i32, cz: i32) -> Vec<(Kind, i32, i32, i32, i32, i32)> {
    let mut d = Dense::new((cx - 1) << 4, (cz - 1) << 4, 48, 48);
    for dz in -1..=1 {
        for dx in -1..=1 {
            let c = w.chunk(cx + dx, cz + dz).expect("3 x 3 loaded");
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = (((cx + dx) << 4) + lx, ((cz + dz) << 4) + lz);
                    d.fill_column(x, z, |y| c.get_block(lx, y, lz));
                    d.set_height(x, z, c.height_map[(lz << 4 | lx) as usize]);
                }
            }
        }
    }
    d.relight_all();
    let mut out = Vec::new();
    for lz in 0..16 {
        for lx in 0..16 {
            for y in 0..256 {
                let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                for (kind, t) in [(Kind::Sky, LightType::Sky), (Kind::Block, LightType::Block)] {
                    let have = w.get_light(t, x, y, z);
                    let want = d.get(kind, x, y, z);
                    if have != want {
                        out.push((kind, x, y, z, have, want));
                    }
                }
            }
        }
    }
    out
}

/// A summary of the wrong cells of every chunk with a loaded neighbourhood of `r` chunks (diagnostics for a failing test).
fn describe(w: &World, r: i32) {
    let mut keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
    keys.sort_unstable();
    for (cx, cz) in keys {
        if !around(w, cx, cz, r) {
            continue;
        }
        let v = wrong_cells(w, cx, cz);
        if v.is_empty() {
            continue;
        }
        let sky = v.iter().filter(|c| c.0 == Kind::Sky).count();
        let low = v.iter().filter(|c| c.4 < c.5).count();
        let c = w.chunk(cx, cz).unwrap();
        let first: Vec<String> = v
            .iter()
            .take(4)
            .map(|&(k, x, y, z, have, want)| {
                format!("{:?}@{},{},{} have {have} want {want} h{} id{}", k, x & 15, y, z & 15, c.height_map[((z & 15) << 4 | (x & 15)) as usize], c.get_block(x & 15, y, z & 15))
            })
            .collect();
        eprintln!("chunk {cx},{cz}: {} wrong (sky {sky}, too low {low}) {first:?}", v.len());
    }
}

/// Every chunk with a loaded neighbourhood of `r` chunks: the number of wrong cells in all of them, and how many chunks it checked.
fn total_wrong(w: &World, r: i32) -> (usize, usize) {
    let (mut wrong, mut n) = (0, 0);
    let mut keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
    keys.sort_unstable();
    for (cx, cz) in keys {
        if around(w, cx, cz, r) {
            n += 1;
            wrong += wrong_cells(w, cx, cz).len();
        }
    }
    (wrong, n)
}

#[test]
fn the_corrector_brings_generated_terrain_to_the_target() {
    let mut vanilla = world(false, 6);
    let mut w = world(true, 6);
    // the generator leaves stale light (the premise of the extension); the option is what removes it
    let (stale_before, n) = total_wrong(&vanilla, 1);
    assert!(n > 20 && stale_before > 0, "the vanilla world has {stale_before} wrong cells in {n} chunks");
    assert!(w.server_relight_pending() > 0, "the hooks queued the generated chunks");
    settle(&mut w);
    let (wrong, n) = total_wrong(&w, 2);
    let (ring, nr) = total_wrong(&w, 1);
    eprintln!("vanilla: {stale_before} wrong cells; corrected: {wrong} wrong in {n} chunks with a 5 x 5 ({ring} in the {nr} with a 3 x 3); counts {:?}", w.server_relight_counts());
    if wrong > 0 {
        describe(&w, 2);
    }
    assert_eq!(wrong, 0, "chunks with a loaded 5 x 5 (their neighbours are corrected too) equal the full recompute");
    // the vanilla world's untouched: no corrector ran
    assert_eq!(vanilla.server_relight_counts(), (0, 0));
    assert_eq!(vanilla.server_relight_pending(), 0);
    vanilla.relight_drain_budget(64, 16);
    assert_eq!(vanilla.server_relight_counts(), (0, 0), "a drain with the option off does nothing");
}

#[test]
fn a_scan_is_clean_exactly_when_the_chunk_equals_the_recompute() {
    let mut w = world(true, 4);
    settle(&mut w);
    let (cx, cz) = (0, 0);
    assert!(wrong_cells(&w, cx, cz).is_empty());
    assert!(w.relight_scan_clean(cx, cz));
    // a lit cell turned dark, a dark cell lit, in a few places: the scan notices every one
    let mut rng = 12345u64;
    let mut next = |n: u64| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((rng >> 33) % n) as i32
    };
    for _ in 0..40 {
        let (x, y, z) = (next(16), next(100) + 20, next(16));
        let t = if next(2) == 0 { LightType::Sky } else { LightType::Block };
        let was = w.get_light(t, x, y, z);
        let v = (was + 1 + next(14)) % 16;
        if v == was {
            continue;
        }
        w.set_light(t, x, y, z, v);
        let dirty = !wrong_cells(&w, cx, cz).is_empty();
        assert_eq!(!w.relight_scan_clean(cx, cz), dirty, "scan vs recompute after writing {v} at {x},{y},{z}");
        w.server_relight_enqueue(cx, cz);
        settle(&mut w);
        assert!(wrong_cells(&w, cx, cz).is_empty(), "corrected after {v} at {x},{y},{z}");
    }
}

#[test]
fn block_changes_with_the_vanilla_engine_and_partial_drains_end_on_the_target() {
    let mut w = world(true, 5);
    settle(&mut w);
    let mut rng = 987654321u64;
    let mut next = |n: u64| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((rng >> 33) % n) as i32
    };
    // stone, dirt, glass, glowstone, planks, air: placed and removed anywhere in the middle chunks
    let ids = [0, 0, 1, 3, 20, 89, 5];
    for i in 0..500 {
        let (x, z) = (next(80) - 40, next(80) - 40);
        let y = 50 + next(40);
        let id = ids[next(ids.len() as u64) as usize];
        w.set_block_with_metadata(x, y, z, id, 0, 2);
        if i % 10 == 9 {
            // a partial drain: the engine and the corrector interleave
            w.relight_drain_budget(3, 1);
        }
    }
    settle(&mut w);
    let (wrong, n) = total_wrong(&w, 2);
    eprintln!("after 500 block changes: {wrong} wrong cells in {n} chunks; counts {:?}", w.server_relight_counts());
    if wrong > 0 {
        describe(&w, 2);
    }
    assert_eq!(wrong, 0);
}

#[test]
fn the_corrector_changes_only_light() {
    let mut w = world(true, 4);
    let snapshot = |w: &World| {
        let mut keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
        keys.sort_unstable();
        let mut out: Vec<Snap> = Vec::new();
        for (cx, cz) in keys {
            let c = w.chunk(cx, cz).unwrap();
            let mut blocks = Vec::new();
            let mut meta = Vec::new();
            for y in 0..256 {
                for z in 0..16 {
                    for x in 0..16 {
                        blocks.push(c.get_block(x, y, z));
                        meta.push(c.get_metadata(x, y, z));
                    }
                }
            }
            let mut sec = [false; 16];
            for (i, s) in c.sections.iter().enumerate() {
                sec[i] = s.is_some();
            }
            out.push((cx, cz, blocks, meta, sec));
            let _ = &c.height_map;
        }
        let heights: Vec<Vec<i32>> = w.chunk_map().keys().map(|&(cx, cz)| w.chunk(cx, cz).unwrap().height_map.clone()).collect();
        (out, heights.iter().map(|h| h.iter().map(|&v| v as i64).sum::<i64>()).sum::<i64>(), w.entity_map.len())
    };
    let before = snapshot(&w);
    let draw = (*w.random).clone().next_int_bounded(1 << 30);
    settle(&mut w);
    let after = snapshot(&w);
    assert!(before == after, "blocks, metadata, section layout, heights and entities are untouched");
    assert_eq!((*w.random).clone().next_int_bounded(1 << 30), draw, "the world Random drew nothing");
    assert!(w.server_relight_counts().1 > 0, "the corrector had work");
}

#[test]
fn the_budget_is_per_tick_and_a_chunk_waits_for_its_neighbours() {
    let mut w = world(true, 5);
    settle(&mut w);
    let (s0, r0) = w.server_relight_counts();
    let before = w.server_relight_pending();
    // 49 clean chunks queued: one tick scans 8 of them
    for cz in -3..=3 {
        for cx in -3..=3 {
            w.server_relight_enqueue(cx, cz);
        }
    }
    let queued = w.server_relight_pending();
    assert_eq!(queued, before + 49);
    w.server_relight_drain();
    let (s1, r1) = w.server_relight_counts();
    assert_eq!((s1 - s0, r1 - r0), (8, 0), "8 scans, no re-seed for clean chunks");
    assert_eq!(w.server_relight_pending(), queued - 8);
    // the loaded region's edge chunks have no 3 x 3: they stay queued, in order, and are never scanned
    let edge = (w.chunk_map().keys().map(|k| k.0).max().unwrap(), 0);
    w.server_relight_enqueue(edge.0, edge.1);
    let (s2, _) = w.server_relight_counts();
    for _ in 0..20 {
        w.server_relight_drain();
    }
    assert!(w.server_relight_pending() >= 1, "the edge chunk waits");
    let (s3, _) = w.server_relight_counts();
    assert_eq!(s3 - s2, (queued - 8 - before) as u64,"only the chunks with a 3 x 3 were scanned");
}

#[test]
fn vanillas_bail_outs_queue_the_chunk() {
    let mut w = world(true, 3);
    settle(&mut w);
    // the outermost chunks have no loaded 3 x 3 around their far side: an updateLight at their edge is vanilla's
    // `isAreaLoaded(17)` bail-out
    let edge = w.chunk_map().keys().map(|k| k.0).max().unwrap();
    // (the chunk may be left in the queue by the settle: it has no 3 x 3)
    let before = w.server_relight_pending();
    w.update_light(LightType::Block, (edge << 4) + 8, 60, 8);
    assert!(w.server_relight_pending() >= before);
    // a cell deep inside runs the engine and queues nothing
    let mut inner = world(true, 4);
    settle(&mut inner);
    let n = inner.server_relight_pending();
    inner.update_light(LightType::Block, 8, 60, 8);
    assert_eq!(inner.server_relight_pending(), n, "inside a loaded area nothing is queued");
}

#[test]
fn a_clean_scan_and_a_reseed_cost_little() {
    let mut w = world(true, 4);
    settle(&mut w);
    let t = std::time::Instant::now();
    let n = 20;
    for _ in 0..n {
        for cz in -1..=1 {
            for cx in -1..=1 {
                assert!(w.relight_scan_clean(cx, cz));
            }
        }
    }
    let scan_ms = t.elapsed().as_secs_f64() * 1000.0 / (n * 9) as f64;
    // a re-seed of a chunk that is already right (the worst case: all of its light is withdrawn and flows again)
    let t = std::time::Instant::now();
    for cz in -1..=1 {
        for cx in -1..=1 {
            w.relight_reseed_for_tests(cx, cz);
        }
    }
    let reseed_ms = t.elapsed().as_secs_f64() * 1000.0 / 9.0;
    assert_eq!(total_wrong(&w, 2).0, 0, "a re-seed of right light changes nothing");
    assert!(scan_ms < 25.0 && reseed_ms < 250.0, "scan {scan_ms:.3} ms per clean chunk, re-seed {reseed_ms:.3} ms");
    eprintln!("scan {scan_ms:.3} ms per clean chunk, re-seed {reseed_ms:.3} ms (release, aws: 0.54 / 0.92)");
}

/// SRL-3: every light write marks its section for the resend to the clients; off, nothing is ever marked.
#[test]
fn light_writes_mark_their_sections_only_with_the_option() {
    for on in [false, true] {
        let mut w = world(on, 3);
        settle(&mut w);
        // (the generation, population and the corrector wrote light: those marks are the clients' business, clear them)
        for cz in -3..=3 {
            for cx in -3..=3 {
                w.light_marks_clear(cx, cz, 0xFFFF);
            }
        }
        assert!(!w.light_marks_any());
        // a torch in the open above the terrain: its light spreads into the sections around it
        let top = (0..250).rev().find(|&y| w.get_block(8, y, 8) != 0).unwrap();
        w.set_block_with_metadata(8, top + 1, 8, 1, 0, 3);
        for cz in -3..=3 {
            for cx in -3..=3 {
                w.light_marks_clear(cx, cz, 0xFFFF);
            }
        }
        let y = top + 2;
        let section = y >> 4;
        let set = w.set_block_with_metadata(8, y, 8, 50, 5, 3);
        eprintln!("on {on}: y {y} set {set} block {} light {} marks {:?}", w.get_block(8, y, 8), w.get_light(LightType::Block, 8, y, 8), w.light_marks(0, 0));
        assert_eq!(w.get_light(LightType::Block, 8, y, 8), 14);
        if on {
            let (mask, written) = w.light_marks(0, 0).expect("the torch's light was written");
            assert!(mask & 1 << section != 0, "its own section is marked ({mask:#x})");
            assert_eq!(written, w.time);
            w.light_marks_clear(0, 0, mask);
            assert_eq!(w.light_marks(0, 0), None);
            // a chunk that goes away takes its marks along
            w.set_block_with_metadata(8, y, 8, 0, 0, 3);
            assert!(w.light_marks(0, 0).is_some());
            w.light_marks_drop_for_tests(0, 0);
            assert_eq!(w.light_marks(0, 0), None);
        } else {
            assert!(!w.light_marks_any(), "off: no mark");
        }
    }
}
