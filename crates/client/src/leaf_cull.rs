//! Leaf culling for low-end hardware (slice LOWEND-1; **not vanilla**, Rust-only, off by default): the option `cull_leaves`
//! (`off`, or a depth `1` to `4`; `--cull-leaves`, `MC_CULL_LEAVES`, the Extensions screen and the launcher's Extensions page).
//!
//! Fancy leaves draw every face next to another leaf (leaves are not opaque in fancy graphics), so a canopy of N layers draws all the faces
//! inside it. The rule is that of the mods CullLeaves (TeamMidnightDust) and Cull Less Leaves (isXander), without the latter's random rejection:
//!
//! - depth 1 (CullLeaves): a leaf face is not drawn when the block in front of it is a leaf;
//! - depth N (Cull Less Leaves, its `depth`): a leaf face is not drawn when the N blocks in front of it, in its direction, are all leaves
//!   (`CullLessLeaves.shouldCullSide`: `cull &= isLeaves(pos + normal * i)` for `i = 1..=depth`). The outer N - 1 layers of a canopy keep the
//!   fancy look, only the faces deeper inside go.
//!
//! Fast graphics already hides a leaf face against a leaf (the leaves are opaque there), so the option changes nothing in fast mode. Off, the
//! mesh is vanilla's, byte for byte. The mesher reads [`depth`] when it makes its renderer; a change bumps [`generation`], which the game sees
//! and meshes every section again.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// The deepest setting.
pub const MAX_DEPTH: u8 = 4;

static DEPTH: AtomicU8 = AtomicU8::new(0);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The culling depth now: 0 is off.
pub fn depth() -> u8 {
    DEPTH.load(Ordering::Relaxed)
}

/// Sets the depth (0 off, else limited to [`MAX_DEPTH`]); a change counts for [`generation`].
pub fn set_depth(depth: u8) {
    let depth = depth.min(MAX_DEPTH);
    if DEPTH.swap(depth, Ordering::Relaxed) != depth {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many times the depth changed since the start (the game meshes the sections again when its copy is old).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// `off` / `0` is 0; `1` to `4` is the depth. Anything else is `None`.
pub fn parse_depth(text: &str) -> Option<u8> {
    match text.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "false" | "no" => Some(0),
        n => n.parse::<u8>().ok().filter(|n| (1..=MAX_DEPTH).contains(n)),
    }
}

/// The file's text of a depth.
pub fn depth_text(depth: u8) -> String {
    if depth == 0 { "off".to_string() } else { depth.to_string() }
}

/// `--cull-leaves <value>` (wins) or `MC_CULL_LEAVES`: `off` or `1` to `4`. Anything else (missing, garbage) is off.
pub fn parse(arg: Option<&str>, env: Option<&str>) -> u8 {
    arg.or(env).and_then(parse_depth).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_depth_is_off_or_1_to_4() {
        for (text, want) in [("off", 0), ("OFF", 0), ("0", 0), (" 1 ", 1), ("2", 2), ("3", 3), ("4", 4)] {
            assert_eq!(parse_depth(text), Some(want), "{text}");
        }
        for bad in ["5", "-1", "two", "", "1.5", "on"] {
            assert_eq!(parse_depth(bad), None, "{bad}");
        }
        for d in 0..=MAX_DEPTH {
            assert_eq!(parse_depth(&depth_text(d)), Some(d));
        }
    }

    #[test]
    fn the_flag_wins_over_the_variable_and_garbage_is_off() {
        assert_eq!(parse(None, None), 0);
        assert_eq!(parse(Some("2"), None), 2);
        assert_eq!(parse(None, Some("3")), 3);
        assert_eq!(parse(Some("off"), Some("3")), 0, "the flag wins");
        assert_eq!(parse(Some("9"), Some("3")), 0, "a garbage flag is not looked past");
    }

    use crate::mesh_bench::{resources, same_mesh};
    use crate::render_world::{self, CompiledChunk};
    use mc_core::chunk::{Chunk, Section};
    use mc_core::pos_hash::ChunkMap;
    use std::collections::HashMap;

    type Blocks = HashMap<(i32, i32, i32), i32>;

    /// The default superflat's columns around the spawn with `blocks` ((x, y, z) -> id) set in the sections above the ground; the spawn column too.
    fn world_with(blocks: &Blocks) -> (ChunkMap<Chunk>, (i32, i32)) {
        let flat = mc_core::server::start_flat(42, "", true);
        let (cx, cz) = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
        let mut chunks = flat.world.chunk_map().clone();
        for (&(x, y, z), &id) in blocks {
            let c = chunks.get_mut(&(x >> 4, z >> 4)).expect("the spawn area is loaded");
            let sy = (y >> 4) as usize;
            if c.sections[sy].is_none() {
                c.sections[sy] = Some(Box::new(Section::new(sy as i32 * 16, true)));
            }
            c.sections[sy].as_mut().unwrap().set_block(x & 15, y & 15, z & 15, id);
        }
        (chunks, (cx, cz))
    }

    /// The faces (quads) of the sections the `blocks` lie in, meshed at the given depth.
    fn faces(chunks: &ChunkMap<Chunk>, blocks: &Blocks, fancy: bool, depth: u8) -> (usize, Vec<Option<CompiledChunk>>) {
        let (atlas, colors) = resources().expect("client jar");
        crate::block_renderer::CULL_LEAVES_TEST.with(|c| c.set(Some(depth)));
        let mut keys: Vec<(i32, i32, i32)> = blocks.keys().map(|&(x, y, z)| (x >> 4, y >> 4, z >> 4)).collect();
        keys.sort_unstable();
        keys.dedup();
        let meshes: Vec<Option<CompiledChunk>> = keys.iter().map(|&(x, sy, z)| render_world::compile_chunk(chunks, &atlas, &colors, fancy, 2, true, (x, sy, z))).collect();
        crate::block_renderer::CULL_LEAVES_TEST.with(|c| c.set(None));
        let quads = meshes.iter().flatten().flat_map(|m| m.layers.iter().flatten()).map(|l| l.vertex_count as usize / 4).sum();
        (quads, meshes)
    }

    /// Brute force: the faces a fancy mesh draws of air, leaves (18) and logs (17), culling leaf faces by the rule of `leaf_cull.rs`.
    fn expected(blocks: &Blocks, depth: u8) -> usize {
        let at = |p: (i32, i32, i32)| blocks.get(&p).copied().unwrap_or(0);
        let dirs = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
        let mut n = 0;
        for (&p, &id) in blocks {
            for d in dirs {
                let next = (p.0 + d.0, p.1 + d.1, p.2 + d.2);
                let hidden = match id {
                    // a leaf: hidden by an opaque neighbour (a log), or buried under `depth` leaves
                    18 => at(next) == 17 || (depth > 0 && (1..=i32::from(depth)).all(|i| at((p.0 + d.0 * i, p.1 + d.1 * i, p.2 + d.2 * i)) == 18)),
                    // a log: hidden by an opaque neighbour (another log); the leaves round it are not opaque in fancy graphics
                    _ => at(next) == 17,
                };
                n += usize::from(!hidden);
            }
        }
        n
    }

    fn cube(origin: (i32, i32, i32), size: i32) -> Blocks {
        let mut m = HashMap::new();
        for x in 0..size {
            for y in 0..size {
                for z in 0..size {
                    m.insert((origin.0 + x, origin.1 + y, origin.2 + z), 18);
                }
            }
        }
        m
    }

    fn spawn_column() -> (i32, i32) {
        world_with(&HashMap::new()).1
    }

    #[test]
    fn a_5_cube_of_leaves_keeps_the_outer_layers_per_depth() {
        if resources().is_none() {
            eprintln!("no client jar: skipped");
            return;
        }
        let (cx, cz) = spawn_column();
        let blocks = cube((cx * 16 + 5, 100, cz * 16 + 5), 5);
        let (chunks, _) = world_with(&blocks);
        // off: every face, the hidden ones too (6 x 125); depth 1 keeps the skin (6 x 25); depth d keeps the d outer layers of each of the 6 sides
        // (a face stays unless d blocks in a row lie in front of it: 25 x (5 - (5 - d)) faces a side: d = 2: 50, 3: 75, 4: 100)
        for (depth, quads) in [(0u8, 750usize), (1, 150), (2, 300), (3, 450), (4, 600)] {
            let (got, _) = faces(&chunks, &blocks, true, depth);
            assert_eq!(got, quads, "depth {depth}");
            assert_eq!(expected(&blocks, depth), quads, "the brute force, depth {depth}");
        }
    }

    #[test]
    fn a_log_a_cavity_and_a_thin_branch_keep_their_faces() {
        if resources().is_none() {
            eprintln!("no client jar: skipped");
            return;
        }
        let (cx, cz) = spawn_column();
        let o = (cx * 16 + 2, 98, cz * 16 + 2);
        let mut blocks = cube(o, 7);
        // a log stem, a cavity, and a branch one block thick sticking out of the side
        for dy in 0..4 {
            blocks.insert((o.0 + 3, o.1 + dy, o.2 + 3), 17);
        }
        blocks.remove(&(o.0 + 5, o.1 + 4, o.2 + 5));
        blocks.remove(&(o.0 + 1, o.1 + 2, o.2 + 1));
        for x in 7..11 {
            blocks.insert((o.0 + x, o.1 + 3, o.2 + 3), 18);
        }
        let (chunks, _) = world_with(&blocks);
        let mut last = 0;
        for depth in 0..=MAX_DEPTH {
            let (got, _) = faces(&chunks, &blocks, true, depth);
            assert_eq!(got, expected(&blocks, depth), "depth {depth}");
            assert!(depth <= 1 || got > last, "a deeper setting keeps more faces: depth {depth} {got} after {last}");
            last = got;
        }
    }

    #[test]
    fn the_culling_reads_through_the_section_and_chunk_borders() {
        if resources().is_none() {
            eprintln!("no client jar: skipped");
            return;
        }
        let (cx, cz) = spawn_column();
        // a cube over the corner where four columns and two sections meet: 14..19 on x and z, 94..99 on y
        let blocks = cube((cx * 16 + 14, 94, cz * 16 + 14), 5);
        let (chunks, _) = world_with(&blocks);
        for depth in 0..=MAX_DEPTH {
            let (got, _) = faces(&chunks, &blocks, true, depth);
            assert_eq!(got, expected(&blocks, depth), "depth {depth}");
        }
    }

    #[test]
    fn fast_leaves_and_depth_0_are_the_vanilla_mesh() {
        if resources().is_none() {
            eprintln!("no client jar: skipped");
            return;
        }
        let (cx, cz) = spawn_column();
        let blocks = cube((cx * 16 + 5, 100, cz * 16 + 5), 5);
        let (chunks, _) = world_with(&blocks);
        // (fast graphics: the leaves are opaque and hide against each other already; the option adds nothing)
        let (fast_off, meshes_off) = faces(&chunks, &blocks, false, 0);
        assert_eq!(fast_off, 150);
        for depth in 1..=MAX_DEPTH {
            let (fast_on, meshes_on) = faces(&chunks, &blocks, false, depth);
            assert_eq!(fast_on, fast_off, "fast, depth {depth}");
            assert!(meshes_off.iter().zip(&meshes_on).all(|(a, b)| same_mesh(a, b)), "fast, depth {depth}");
        }
        // fancy with the option at 0 draws every face
        assert_eq!(faces(&chunks, &blocks, true, 0).0, 750);
    }

    /// The face / vertex count and mesh time of the forest and jungle bench worlds at each depth (`MC_MESH_BENCH=1`, release on the VM):
    /// `python -I tools/scripts/remote.py test --vm aws -- --profile release --env MC_MESH_BENCH=1 -k leaf_cull_bench`.
    #[test]
    fn leaf_cull_bench() {
        if std::env::var("MC_MESH_BENCH").ok().as_deref() != Some("1") {
            return;
        }
        let Some((atlas, colors)) = resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        for (name, biome) in [("forest", 4), ("jungle", 21)] {
            let w = crate::mesh_bench::biome_world(name, biome, 8);
            let mut best = [u128::MAX; 5];
            let mut sums = [(0usize, 0usize, 0usize); 5];
            for round in 0..5 {
                for depth in 0..=MAX_DEPTH {
                    crate::block_renderer::CULL_LEAVES_TEST.with(|c| c.set(Some(depth)));
                    let started = std::time::Instant::now();
                    let meshes: Vec<Option<CompiledChunk>> = w.keys.iter().map(|&k| render_world::compile_chunk(&w.chunks, &atlas, &colors, true, 2, true, k)).collect();
                    let ns = started.elapsed().as_nanos();
                    best[depth as usize] = best[depth as usize].min(ns);
                    if round == 0 {
                        let layers = meshes.iter().flatten().flat_map(|m| m.layers.iter().flatten());
                        let (verts, bytes) = layers.fold((0usize, 0usize), |(v, b), l| (v + l.vertex_count as usize, b + l.data.len() * 4));
                        sums[depth as usize] = (verts / 4, verts, bytes);
                    }
                }
            }
            crate::block_renderer::CULL_LEAVES_TEST.with(|c| c.set(None));
            for depth in 0..=MAX_DEPTH {
                let (quads, verts, bytes) = sums[depth as usize];
                let (q0, _, b0) = sums[0];
                eprintln!(
                    "[leaf_cull_bench] {name} depth {depth}: {} sections, {quads} quads ({:.1}% of off), {verts} vertices, {bytes} bytes ({:.1}%), compile {:.1} ms (best of 5; {:.1}% of off)",
                    w.keys.len(),
                    100.0 * quads as f64 / q0 as f64,
                    100.0 * bytes as f64 / b0 as f64,
                    best[depth as usize] as f64 / 1e6,
                    100.0 * best[depth as usize] as f64 / best[0] as f64
                );
            }
        }
    }
}
