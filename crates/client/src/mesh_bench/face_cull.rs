//! CULL-FACES: quads, vertex bytes and mesh build time with the option off and on (`face_cull_numbers`, `MC_MESH_BENCH=1`; the rounds interleave the two).
//! Worlds: `explore` (seed 3's spawn area), `forest`, and `built`: the default superflat with a village-like set of lots (stone-and-plank houses with stair roofs,
//! slab floors and doors, fenced paddocks, a redstone yard of repeaters and walls) - what a player's build looks like, where the partial blocks are.

use super::{biome_world, median, resources, BenchWorld, Rng};
use crate::render_world;
use mc_core::chunk::{Chunk, Section};
use mc_core::pos_hash::ChunkMap;
use std::time::Instant;

struct Put<'a>(&'a mut ChunkMap<Chunk>);

impl Put<'_> {
    fn set(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        let Some(c) = self.0.get_mut(&(x >> 4, z >> 4)) else { return };
        let sy = (y >> 4) as usize;
        if c.sections[sy].is_none() {
            c.sections[sy] = Some(Box::new(Section::new(sy as i32 * 16, true)));
        }
        let s = c.sections[sy].as_mut().unwrap();
        s.set_block(x & 15, y & 15, z & 15, id);
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// The superflat round `(cx, cz)` (7 x 7 columns) built over with lots of 12 x 12 blocks.
pub fn built_world(flat: &ChunkMap<Chunk>, (cx, cz): (i32, i32)) -> BenchWorld {
    let mut chunks = flat.clone();
    let mut rng = Rng(0x5DEE_CE66_D1CE_4E5B);
    let mut p = Put(&mut chunks);
    let (x0, z0) = ((cx - 3) * 16 + 2, (cz - 3) * 16 + 2);
    let y0 = 4; // the first air layer of the default superflat (bedrock, 2 dirt, grass)
    for lx in 0..9 {
        for lz in 0..9 {
            let (ox, oz) = (x0 + lx * 12, z0 + lz * 12);
            match rng.below(4) {
                // a house: slab floor, cobble corners and plank walls, a door, windows, a stair roof of rows, a slab eave
                0 | 1 => {
                    let (w, d) = (8, 6 + rng.below(3) as i32);
                    for x in 0..w {
                        for z in 0..d {
                            p.set(ox + x, y0, oz + z, 44, 0);
                            let edge = x == 0 || x == w - 1 || z == 0 || z == d - 1;
                            if edge {
                                for y in 1..4 {
                                    let corner = (x == 0 || x == w - 1) && (z == 0 || z == d - 1);
                                    let id = if corner { 4 } else if y == 2 && (x + z) % 3 == 0 { 20 } else { 5 };
                                    p.set(ox + x, y0 + y, oz + z, id, 0);
                                }
                            }
                        }
                    }
                    p.set(ox + 3, y0 + 1, oz, 64, 1);
                    p.set(ox + 3, y0 + 2, oz, 64, 8);
                    // the roof: two rows of stairs rising to a ridge of slabs, gable ends of planks
                    for z in -1..=d {
                        for k in 0..4 {
                            p.set(ox + k - 1, y0 + 4 + k, oz + z, 53, 0);
                            p.set(ox + w - k, y0 + 4 + k, oz + z, 53, 1);
                        }
                        p.set(ox + w / 2 - 1, y0 + 8, oz + z, 44, 0);
                    }
                }
                // a fenced paddock with a gate and a trough of slabs
                2 => {
                    for i in 0..10 {
                        for (x, z) in [(i, 0), (i, 9), (0, i), (9, i)] {
                            if (x, z) != (0, 4) {
                                p.set(ox + x, y0, oz + z, 85, 0);
                            }
                        }
                    }
                    p.set(ox, y0, oz + 4, 107, 0);
                    for i in 2..6 {
                        p.set(ox + i, y0, oz + 3, 44, 8);
                        p.set(ox + i, y0, oz + 6, 126, 0);
                    }
                    for i in 0..10 {
                        p.set(ox + i, y0 + 1, oz, 85, 0);
                    }
                }
                // a redstone yard: a stone slab with rows of repeaters between stone, walls and an anvil
                _ => {
                    for x in 0..10 {
                        for z in 0..10 {
                            p.set(ox + x, y0, oz + z, 1, 0);
                            if z % 2 == 1 && x % 3 != 0 {
                                p.set(ox + x, y0 + 1, oz + z, [93, 94, 149][rng.below(3)], rng.below(16) as i32);
                            } else if x % 3 == 0 && z % 2 == 0 {
                                p.set(ox + x, y0 + 1, oz + z, 139, 0);
                            } else if rng.below(9) == 0 {
                                p.set(ox + x, y0 + 1, oz + z, 145, rng.below(12) as i32);
                            }
                        }
                    }
                }
            }
        }
    }
    let keys: Vec<(i32, i32, i32)> = chunks.keys().copied().filter(|&(x, z)| (x - cx).abs() <= 3 && (z - cz).abs() <= 3).flat_map(|(x, z)| (0..=1).map(move |sy| (x, sy, z))).collect();
    eprintln!("[mesh_bench] built: synthetic village-like lots, {} columns", chunks.len());
    BenchWorld { name: "built", chunks, keys }
}

fn quads(v: &[render_world::CompiledChunk]) -> (usize, usize) {
    let q = v.iter().flat_map(|c| c.layers.iter().flatten()).map(|l| l.vertex_count as usize / 4).sum();
    let b = v.iter().flat_map(|c| c.layers.iter().flatten()).map(|l| l.data.len() * 4).sum();
    (q, b)
}

#[test]
fn face_cull_numbers() {
    if std::env::var("MC_MESH_BENCH").ok().as_deref() != Some("1") {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let started = mc_core::server::start_with(3, mc_core::biome_layer::WorldGeneratorType::Default, true);
    let explore = started.world.chunk_map().clone();
    let flat = mc_core::server::start_flat(42, "", true);
    let (fx, fz) = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
    let worlds = vec![BenchWorld { name: "explore", chunks: explore, keys: Vec::new() }, biome_world("forest", 4, 8), built_world(flat.world.chunk_map(), (fx, fz))];
    for w in &worlds {
        let mut times: [Vec<u64>; 2] = [Vec::new(), Vec::new()];
        let mut counts = [(0, 0); 2];
        for round in 0..=5 {
            let order = if round % 2 == 0 { [false, true] } else { [true, false] };
            for on in order {
                crate::face_cull::set_enabled(on);
                let t = Instant::now();
                let v = render_world::compile_all(&w.chunks, &atlas, &colors, true, 2, true);
                let us = t.elapsed().as_micros() as u64;
                if round > 0 {
                    times[on as usize].push(us);
                }
                counts[on as usize] = quads(&v);
            }
        }
        crate::face_cull::set_enabled(false);
        let (off, on) = (median(&mut times[0]), median(&mut times[1]));
        let pct = |a: usize, b: usize| 100.0 * (b as f64 - a as f64) / a.max(1) as f64;
        eprintln!(
            "FACECULL {:<8} quads {:>8} -> {:>8} ({:+.2} %) | vertex bytes {:>10} -> {:>10} ({:+.2} %) | compile_all {:>8} us -> {:>8} us ({:+.1} %)",
            w.name,
            counts[0].0,
            counts[1].0,
            pct(counts[0].0, counts[1].0),
            counts[0].1,
            counts[1].1,
            pct(counts[0].1, counts[1].1),
            off,
            on,
            pct(off as usize, on as usize)
        );
    }
}
