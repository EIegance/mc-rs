//! D211: what the sandbox shows of the light of naturally generated terrain.
//!
//! - A freshly generated world has the shadows under its overhangs unlit until the first server tick's light-gap pass
//!   (`WorldChunk.tick` -> `lightGaps`). Vanilla's chunks reach the client after that tick; the sandbox meshes the world
//!   first, so it must run the pass (`World::relight_ticking_gaps`) before: the cells darker than `findLight` says go
//!   from some 30 000 to a couple of hundred, the same as the first tick of the whole server gives.
//! - Every light change the live world makes after its chunks were meshed must reach the renderer's dirty log
//!   (`World::light_dirty`, vanilla's `notifyLightChanged`), or a section keeps the mesh it was compiled with and shows a
//!   shadow that the world's light data no longer has: a sandbox-like run (the chunks round a camera, nearest first, two a
//!   tick, `tick_server` with the body as the player) on a world with cliffs, every cell whose light differs after the run
//!   lies in a section the logs marked (positions logged, 3 x 3 x 3 boxes).

mod light_util;

use light_util::under_lit;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::server;
use std::collections::{HashMap, HashSet};

type Snap = HashMap<(i32, i32), Vec<Option<(Option<mc_core::nibbles::Nibbles>, mc_core::nibbles::Nibbles)>>>;

fn snap(w: &mc_core::world::World) -> Snap {
    w.chunk_map()
        .iter()
        .map(|(k, c): (&(i32, i32), &Chunk)| (*k, c.sections.iter().map(|s| s.as_ref().map(|s| (s.sky_light.clone(), s.block_light.clone()))).collect()))
        .collect()
}

fn nib(d: &[u8], i: usize) -> u8 {
    (d[i >> 1] >> ((i & 1) * 4)) & 15
}

/// The sections a logged position marks: those the 3 x 3 x 3 box round it touches.
fn mark(set: &mut HashSet<(i32, i32, i32)>, x: i32, y: i32, z: i32) {
    for dx in [-1, 0, 1] {
        for dy in [-1, 0, 1] {
            for dz in [-1, 0, 1] {
                set.insert(((x + dx) >> 4, (y + dy) >> 4, (z + dz) >> 4));
            }
        }
    }
}

fn seed() -> i64 {
    std::env::var("LIGHT_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(3)
}

#[test]
fn the_first_ticks_light_gap_pass_lights_the_shadows_before_the_first_mesh() {
    let seed = seed();
    let started = server::start_with(seed, WorldGeneratorType::Default, true);
    let (sx, _, sz) = started.spawn;
    let (cx, cz) = (sx >> 4, sz >> 4);
    let mut generated = started.world;
    let (before, _) = under_lit(&mut generated, cx, cz);
    generated.relight_ticking_gaps(cx, cz);
    let (after, _) = under_lit(&mut generated, cx, cz);
    // the whole first tick of a world (what the original server does before it sends a chunk)
    let mut ticked = server::start_with(seed, WorldGeneratorType::Default, true).world;
    ticked.players = vec![(sx as f64 + 0.5, 90.0, sz as f64 + 0.5)];
    ticked.tick_server();
    let (first_tick, _) = under_lit(&mut ticked, cx, cz);
    eprintln!("seed {seed}: cells darker than findLight in the 15 x 15 chunks round the spawn: {before} generated, {after} after the light-gap pass, {first_tick} after a whole first tick");
    assert!(before > 1000, "a generated world has unlit shadows ({before})");
    assert!(after * 20 < before, "the light-gap pass lights them ({after} of {before} left)");
    assert!(first_tick.abs_diff(after) * 10 < after + 10, "the pass alone is the first tick's lighting ({after} against {first_tick})");
}

#[test]
fn every_light_change_is_marked_for_the_renderer() {
    let seed = seed();
    let started = server::start_with(seed, WorldGeneratorType::Default, true);
    let mut w = started.world;
    let (sx, _, sz) = started.spawn;
    let cam = (sx as f64 + 0.5, 90.0, sz as f64 + 0.5);
    let before = snap(&w);
    w.track_dirty = true;
    w.dirty.clear();
    w.light_dirty.clear();
    let (cx, cz) = ((cam.0.floor() as i32) >> 4, (cam.2.floor() as i32) >> 4);
    let mut marked = HashSet::new();
    let mut exact = HashSet::new();
    let ticks: usize = std::env::var("LIGHT_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    for _ in 0..ticks {
        // the sandbox: chunks round the camera, nearest first, two a tick
        let mut loaded = 0;
        'load: for r in 0..=8i32 {
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r || w.is_chunk_loaded_at(cx + dx, cz + dz) {
                        continue;
                    }
                    w.load_chunk(cx + dx, cz + dz);
                    loaded += 1;
                    if loaded == 2 {
                        break 'load;
                    }
                }
            }
        }
        if (cx - 7..=cx + 7).all(|x| (cz - 7..=cz + 7).all(|z| w.is_chunk_loaded_at(x, z))) {
            w.players = vec![(cam.0, cam.1 - 1.62, cam.2)];
            w.tick_server();
            w.players.clear();
        }
        for (x, y, z) in std::mem::take(&mut w.light_dirty) {
            mark(&mut marked, x, y, z);
            exact.insert((x, y, z));
        }
        for (x, y, z) in std::mem::take(&mut w.dirty) {
            mark(&mut marked, x, y, z);
        }
    }
    let after = snap(&w);
    let (mut changed, mut unmarked, mut inexact) = (0usize, 0usize, 0usize);
    let mut examples = Vec::new();
    for (k, secs) in &after {
        for (sy, s) in secs.iter().enumerate() {
            let Some((sky, blk)) = s else { continue };
            // (a chunk that did not exist before is new: it is meshed as a whole)
            let Some(old) = before.get(k).and_then(|o| o[sy].as_ref()) else { continue };
            for i in 0..4096usize {
                let (lx, ly, lz) = ((i & 15) as i32, (i >> 8) as i32, ((i >> 4) & 15) as i32);
                let (x, y, z) = (k.0 * 16 + lx, sy as i32 * 16 + ly, k.1 * 16 + lz);
                let d_sky = match (sky, old.0.as_ref()) {
                    (Some(n), Some(o)) => nib(n, i) != nib(o, i),
                    (Some(n), None) => nib(n, i) != 0,
                    _ => false,
                };
                let d_blk = nib(blk, i) != nib(&old.1, i);
                if !(d_sky || d_blk) {
                    continue;
                }
                changed += 1;
                if !exact.contains(&(x, y, z)) {
                    inexact += 1;
                    if !marked.contains(&(x >> 4, y >> 4, z >> 4)) {
                        unmarked += 1;
                        if examples.len() < 12 {
                            examples.push(format!("({x},{y},{z}) sky {d_sky} block {d_blk}"));
                        }
                    }
                }
            }
        }
    }
    eprintln!("seed {seed}, {ticks} ticks: {changed} cells changed light in chunks that existed before; {inexact} not logged exactly; {unmarked} in unmarked sections");
    assert!(changed > 0);
    assert_eq!(unmarked, 0, "light changes the renderer was never told about: {examples:?}");
}

/// The sandbox's flight east (3 blocks a tick for 120 ticks, then standing), with or without the performance layer's
/// terrain prefetch, as every chunk's saved NBT (blocks, block and sky light, height map).
#[cfg(feature = "perf-layer")]
fn streamed_world(prefetch: bool) -> Vec<((i32, i32), Vec<u8>)> {
    let started = server::start_with(3, WorldGeneratorType::Default, true);
    let mut w = started.world;
    let (x0, z0) = (started.spawn.0 as f64 + 0.5, started.spawn.2 as f64 + 0.5);
    for t in 0..180usize {
        let x = x0 + 3.0 * t.min(120) as f64;
        let (cx, cz) = ((x.floor() as i32) >> 4, (z0.floor() as i32) >> 4);
        if prefetch {
            w.prefetch_around(cx, cz, 9);
        }
        let area = (cx - 7..=cx + 7).all(|a| (cz - 7..=cz + 7).all(|b| w.is_chunk_loaded_at(a, b)));
        let mut loaded = 0;
        'load: for r in 0..=8i32 {
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r || w.is_chunk_loaded_at(cx + dx, cz + dz) {
                        continue;
                    }
                    w.load_chunk(cx + dx, cz + dz);
                    loaded += 1;
                    if loaded == if area { 2 } else { 6 } {
                        break 'load;
                    }
                }
            }
        }
        if (cx - 7..=cx + 7).all(|a| (cz - 7..=cz + 7).all(|b| w.is_chunk_loaded_at(a, b))) {
            w.players = vec![(x, 80.0, z0)];
            w.tick_server();
            w.players.clear();
        }
    }
    let mut out: Vec<((i32, i32), Vec<u8>)> = w
        .chunk_map()
        .iter()
        .map(|(k, c): (&(i32, i32), &Chunk)| {
            let mut root = mc_core::nbt::NbtCompound::new();
            root.put("Level", mc_core::nbt::Nbt::Compound(c.write_nbt(0, true, &[])));
            (*k, mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &root).unwrap())
        })
        .collect();
    out.sort_by_key(|c| c.0);
    out
}

#[cfg(feature = "perf-layer")]
#[test]
fn worker_made_chunks_give_the_same_light_as_inline_ones() {
    let (inline, ahead) = (streamed_world(false), streamed_world(true));
    assert_eq!(inline.iter().map(|c| c.0).collect::<Vec<_>>(), ahead.iter().map(|c| c.0).collect::<Vec<_>>(), "the loaded chunks");
    let bad: Vec<_> = inline.iter().zip(&ahead).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
    eprintln!("{} chunks streamed, {} differ with the prefetch on", inline.len(), bad.len());
    assert!(bad.is_empty(), "chunks that differ with worker-made terrain: {:?}", &bad[..bad.len().min(10)]);
}
