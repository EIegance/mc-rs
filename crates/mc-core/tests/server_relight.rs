//! The extension `server-relight` (P7-14 v2, a Starlight-style engine): with the option on, the light of every chunk whose 3 x 3
//! chunks are lit equals the light computed from scratch from their blocks and stored height maps
//! ([`mc_core::relight::Dense::relight_all`]), the first time and after any block change. Off (the default) the engine never runs.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::relight::{Dense, Kind};
use mc_core::chunk::Chunk;
use mc_core::world::{ChunkSource, LightType, World};

/// A seed-3 overworld with the option as asked, `radius` chunks loaded around the origin through the real generator (population
/// included).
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

/// A small deterministic generator.
fn lcg(seed: u64) -> impl FnMut(u64) -> i32 {
    let mut rng = seed;
    move |n: u64| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((rng >> 33) % n) as i32
    }
}

fn lit(w: &World, cx: i32, cz: i32) -> bool {
    w.chunk(cx, cz).is_some_and(|c| c.light_lit)
}

/// Whether the 3 x 3 chunks around (cx, cz) are all lit.
fn lit3(w: &World, cx: i32, cz: i32) -> bool {
    (-1..=1).all(|dz| (-1..=1).all(|dx| lit(w, cx + dx, cz + dz)))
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
                    if kind == Kind::Sky && !w.has_sky_light {
                        // (no sky light in the Nether: the reference's sky layer is not the world's)
                        continue;
                    }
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

/// Every chunk with a lit 3 x 3: (wrong cells in all of them, chunks checked); the first wrong chunks are described.
fn total_wrong(w: &World) -> (usize, usize) {
    let (mut wrong, mut n) = (0, 0);
    let mut keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
    keys.sort_unstable();
    let mut told = 0;
    for (cx, cz) in keys {
        if !lit3(w, cx, cz) {
            continue;
        }
        n += 1;
        let v = wrong_cells(w, cx, cz);
        if !v.is_empty() && told < 6 {
            told += 1;
            let c = w.chunk(cx, cz).unwrap();
            let first: Vec<String> = v
                .iter()
                .take(4)
                .map(|&(k, x, y, z, have, want)| {
                    let h = c.height_map[((z & 15) << 4 | (x & 15)) as usize];
                    format!("{k:?}@{},{},{} have {have} want {want} h{h} id{}", x & 15, y, z & 15, c.get_block(x & 15, y, z & 15))
                })
                .collect();
            eprintln!("chunk {cx},{cz}: {} wrong {first:?}", v.len());
        }
        wrong += v.len();
    }
    (wrong, n)
}

#[test]
fn generated_terrain_is_lit_right_the_first_time() {
    let vanilla = world(false, 6);
    // the premise: vanilla's engine leaves stale light in generated terrain
    let mut stale = 0;
    for cz in -5..=5 {
        for cx in -5..=5 {
            stale += wrong_cells(&vanilla, cx, cz).len();
        }
    }
    assert!(stale > 0, "vanilla leaves stale light");
    assert_eq!(vanilla.server_relight_counts(), (0, 0), "off: the engine never runs");
    assert!(vanilla.chunk_map().values().all(|c| !c.light_lit));
    let w = world(true, 6);
    let (wrong, n) = total_wrong(&w);
    let lit_n = w.chunk_map().values().filter(|c| c.light_lit).count();
    eprintln!("vanilla: {stale} stale cells in 11 x 11 chunks; engine: {wrong} wrong in {n} chunks with a lit 3 x 3 ({lit_n} lit of {}); counts {:?}", w.chunk_map().len(), w.server_relight_counts());
    assert!(n >= 81, "the inner 9 x 9 chunks have a lit 3 x 3 ({n})");
    assert_eq!(wrong, 0, "every chunk with a lit 3 x 3 equals the recompute");
    // the outermost ring is not populated (no +x / +z neighbour), so the chunks that depend on it wait
    assert!(!lit(&w, 6, 0) && !lit(&w, -6, 0));
}

#[test]
fn block_changes_keep_the_light_exact() {
    let mut w = world(true, 5);
    let mut next = lcg(987654321);
    // stone, dirt, glass, glowstone, planks, air: placed and removed anywhere in the middle chunks, low (caves, the ground) and
    // high (columns covered and opened)
    let ids = [0, 0, 1, 3, 20, 89, 5];
    for _ in 0..500 {
        let (x, z) = (next(80) - 40, next(80) - 40);
        let y = if next(3) == 0 { 90 + next(60) } else { 40 + next(50) };
        let id = ids[next(ids.len() as u64) as usize];
        w.set_block_with_metadata(x, y, z, id, 0, 2);
    }
    let (wrong, n) = total_wrong(&w);
    eprintln!("after 500 block changes: {wrong} wrong cells in {n} chunks; counts {:?}", w.server_relight_counts());
    assert!(n >= 49);
    assert_eq!(wrong, 0);
}

#[test]
fn a_roof_removed_and_rebuilt_leaves_nothing_stale() {
    // vanilla's S4 case: a 40 x 40 stone roof, removed block by block (its updateLight cut-offs leave cells wrong)
    let mut w = world(true, 5);
    for pass in [1, 0, 1, 0] {
        for x in -20..20 {
            for z in -20..20 {
                w.set_block_with_metadata(x, 120, z, pass, 0, 2);
            }
        }
        let (wrong, n) = total_wrong(&w);
        assert_eq!(wrong, 0, "roof {pass}: {n} chunks");
    }
}

#[test]
fn switching_on_relights_a_vanilla_world_and_changes_only_light() {
    let mut w = world(false, 4);
    type Snap = (Vec<(i32, i32, Vec<i32>, Vec<i32>, Vec<i32>)>, usize, i32);
    let snapshot = |w: &World| -> Snap {
        let mut keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
        keys.sort_unstable();
        let mut out = Vec::new();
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
            out.push((cx, cz, blocks, meta, c.height_map.clone()));
        }
        (out, w.entity_map.len(), (*w.random).clone().next_int_bounded(1 << 30))
    };
    let before = snapshot(&w);
    w.server_relight = true;
    w.server_relight_queue_loaded();
    let after = snapshot(&w);
    assert!(before == after, "blocks, metadata, heights, entities and the world Random are untouched");
    let (wrong, n) = total_wrong(&w);
    eprintln!("switched on: {wrong} wrong in {n} chunks; counts {:?}", w.server_relight_counts());
    assert!(n >= 25);
    assert_eq!(wrong, 0);
}

#[test]
fn a_chunk_unloaded_and_read_back_meets_its_neighbours_light() {
    let mut w = world(true, 6);
    // glowstone along the border of chunk (1, 0) facing (2, 0): its light runs into (2, 0)
    for z in 2..14 {
        w.set_block_with_metadata(31, 70, z, 89, 0, 2);
        w.set_block_with_metadata(30, 70, z, 0, 0, 2);
        w.set_block_with_metadata(32, 70, z, 0, 0, 2);
    }
    assert_eq!(total_wrong(&w).0, 0);
    // (2, 0) goes; the glowstone is removed while it is away (the decrease cannot reach it), stone dug next to the border
    w.unload_chunk_for_tests(2, 0);
    assert!(w.chunk(2, 0).is_none());
    for z in 2..14 {
        w.set_block_with_metadata(31, 70, z, 0, 0, 2);
        w.set_block_with_metadata(31, 60, z, 0, 0, 2);
    }
    // read back: lit again, its neighbours' border checked
    w.load_chunk(2, 0);
    assert!(lit(&w, 2, 0), "a populated chunk with populated neighbours is lit when read back");
    let (wrong, n) = total_wrong(&w);
    assert_eq!(wrong, 0, "{n} chunks");
}

#[test]
fn the_nether_has_block_light_only() {
    let mut w = World::new(false);
    w.dimension = -1;
    w.source = Some(Box::new(ChunkSource::new_nether(3)));
    w.server_relight = true;
    for cz in -4..=4 {
        for cx in -4..=4 {
            w.load_chunk(cx, cz);
        }
    }
    let (wrong, n) = total_wrong(&w);
    eprintln!("nether: {wrong} wrong in {n}; counts {:?}", w.server_relight_counts());
    assert!(n >= 25);
    assert_eq!(wrong, 0);
}

/// SRL-3 marks: every section whose light the engine changed is marked for the resend (an initial lighting: only the sections that
/// differ from what the chunk held, so a chunk read back with the light it had marks nothing). Off, nothing is ever marked.
#[test]
fn changed_light_is_marked_only_with_the_option() {
    for on in [false, true] {
        let mut w = world(on, 4);
        // the initial lightings changed the generator's straight-down sky light
        assert_eq!(w.light_marks(0, 0).is_some(), on, "a lit chunk's changed sections are marked");
        for cz in -4..=4 {
            for cx in -4..=4 {
                w.light_marks_clear(cx, cz, 0xFFFF);
            }
        }
        assert!(!w.light_marks_any());
        // a torch in the open above the terrain
        let top = (0..250).rev().find(|&y| w.get_block(8, y, 8) != 0).unwrap();
        w.set_block_with_metadata(8, top + 1, 8, 1, 0, 3);
        w.set_block_with_metadata(8, top + 2, 8, 50, 5, 3);
        assert_eq!(w.get_light(LightType::Block, 8, top + 2, 8), 14);
        assert_eq!(w.light_marks(0, 0).is_some_and(|(m, t)| m & 1 << ((top + 2) >> 4) != 0 && t == w.time), on, "the torch's section");
        if on {
            for cz in -4..=4 {
                for cx in -4..=4 {
                    w.light_marks_clear(cx, cz, 0xFFFF);
                }
            }
            // read back with the light it had: nothing changed, nothing marked
            w.unload_chunk_for_tests(2, 0);
            w.load_chunk(2, 0);
            assert!(lit(&w, 2, 0));
            assert!(!w.light_marks_any(), "{:?}", w.light_marks(2, 0));
            // a chunk that goes away takes its marks along
            w.light_mark(0, 0, 4);
            assert!(w.light_marks(0, 0).is_some());
            w.light_marks_drop_for_tests(0, 0);
            assert_eq!(w.light_marks(0, 0), None);
        }
    }
}


/// What the engine costs (wall time, release; printed): the initial lighting of a chunk, and a block change.
#[test]
fn the_engine_costs_little() {
    let mut w = world(false, 7);
    w.server_relight = true;
    let t = std::time::Instant::now();
    w.server_relight_queue_loaded();
    let lightings = w.server_relight_counts().0;
    let mut init_ms = t.elapsed().as_secs_f64() * 1000.0 / lightings as f64;
    // (a wall-clock bound: a loaded machine stretches one run, a real slowdown shows in every run, so a slow first run is
    // measured again on fresh worlds and the best counts)
    for _ in 0..2 {
        if init_ms < 50.0 {
            break;
        }
        let mut again = world(false, 7);
        again.server_relight = true;
        let t = std::time::Instant::now();
        again.server_relight_queue_loaded();
        init_ms = init_ms.min(t.elapsed().as_secs_f64() * 1000.0 / again.server_relight_counts().0 as f64);
    }
    let mut vanilla = world(false, 7);
    let mut next = lcg(4242);
    let changes: Vec<(i32, i32, i32, i32)> = (0..2000).map(|_| (next(96) - 48, 40 + next(80), next(96) - 48, [0, 1, 20, 89][next(4) as usize])).collect();
    let mut ms = [0.0; 2];
    for (i, world) in [&mut vanilla, &mut w].into_iter().enumerate() {
        let t = std::time::Instant::now();
        for &(x, y, z, id) in &changes {
            world.set_block_with_metadata(x, y, z, id, 0, 2);
        }
        ms[i] = t.elapsed().as_secs_f64() * 1000.0 / changes.len() as f64;
    }
    eprintln!("initial lighting {init_ms:.3} ms per chunk ({lightings} chunks); a block change: vanilla {:.4} ms, engine {:.4} ms", ms[0], ms[1]);
    assert!(init_ms < 50.0);
    assert_eq!(total_wrong(&w).0, 0);
    // (a runner that hides passing tests' output shows the numbers with SRL_COST=1)
    assert!(std::env::var("SRL_COST").is_err(), "initial lighting {init_ms:.3} ms per chunk; block change vanilla {:.4} ms, engine {:.4} ms", ms[0], ms[1]);
}

/// RELIGHT-HANG: thousands of loaded chunks that are not ready (unpopulated: what a fast flight at render distance 32 leaves behind)
/// stay queued once each, in the order they came, and every load's flush stays linear in them (it was quadratic: one player move's loads
/// ran past the 90 s server watchdog).
#[test]
fn many_waiting_chunks_stay_queued_once_and_flush_fast() {
    let mut w = World::new(true);
    w.server_relight = true;
    const N: i32 = 4000;
    // a strip of chunks two apart: none has its -x neighbour, so none is ever ready
    for i in 0..N {
        w.insert_chunk(Chunk::empty(i * 2, 0));
    }
    assert_eq!(w.server_relight_pending(), N as usize, "each waiting chunk once");
    let t0 = std::time::Instant::now();
    for i in 0..N {
        w.insert_chunk(Chunk::empty(i * 2, 10));
    }
    assert_eq!(w.server_relight_pending(), 2 * N as usize);
    // (generous: the quadratic flush took minutes here)
    assert!(t0.elapsed().as_secs() < 30, "the flushes took {:?}", t0.elapsed());
}
