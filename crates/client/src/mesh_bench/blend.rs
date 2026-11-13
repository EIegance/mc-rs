//! GFXFIX-2: the biome blend radius on the bench worlds. `biome_blend_meshes_are_identical` is the gate (the summed-area tables change no byte against the
//! direct sum, over real biome borders, from the world and from a `MeshInput`-style copy); `biome_blend_bench` (`MC_MESH_BENCH=1`) times a section per radius.

use super::{bench_worlds, copy_for, median, resources, same_mesh, ReadMode, Rng, MODES};
use crate::block_renderer::BIOME_BLEND_TEST;
use crate::render_world;

fn with_radius<T>(r: Option<u8>, f: impl FnOnce() -> T) -> T {
    BIOME_BLEND_TEST.with(|c| c.set(r));
    let v = f();
    BIOME_BLEND_TEST.with(|c| c.set(None));
    v
}

/// The cache on and off give the same mesh for every radius, over the worlds with biome borders (swamp, river, forest, jungle and the synthetic one with a
/// new biome every few blocks), fast and fancy, and from a copy of the 3 x 3 columns (no read escapes it, even at radius 7). The radius changes the
/// colours: radius 1 is not radius 0 or 7 on the synthetic world. The default radius is the option's, 1.
#[test]
fn biome_blend_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 220 } else { 24 };
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let (mut compared, mut drawn, mut differs) = (0usize, 0usize, 0usize);
    for w in worlds.iter().filter(|w| ["forest", "jungle", "swamp", "river", "tint_soup", "explore"].contains(&w.name)) {
        for _ in 0..samples {
            let key = w.keys[rng.below(w.keys.len())];
            let (fancy, ao) = [(true, 2), (false, 0), (true, 1)][rng.below(3)];
            ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
            // (no override: the option's own radius, 1)
            let default = render_world::compile_chunk(&w.chunks, &atlas, &colors, fancy, ao, true, key);
            let vanilla = with_radius(Some(1), || render_world::compile_chunk(&w.chunks, &atlas, &colors, fancy, ao, true, key));
            assert!(same_mesh(&default, &vanilla), "{}: section {key:?} differs between the default and radius 1", w.name);
            for r in 0..=7u8 {
                ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
                let (copy, bound) = copy_for(&w.chunks, key);
                let cached = with_radius(Some(r), || render_world::compile_chunk(&w.chunks, &atlas, &colors, fancy, ao, true, key));
                let cached_copy = with_radius(Some(r), || render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, true, key, Some(&bound), None));
                assert!(!bound.escaped.get(), "{}: section {key:?} at radius {r} reads outside the 3 x 3 columns", w.name);
                ReadMode { mode: 0, margin: 1, cache: false, tint: false, fluid: false, mask: true }.apply();
                let direct = with_radius(Some(r), || render_world::compile_chunk(&w.chunks, &atlas, &colors, fancy, ao, true, key));
                assert!(same_mesh(&direct, &cached), "{}: section {key:?} (fancy {fancy}, ao {ao}) differs at radius {r} with the tables", w.name);
                assert!(same_mesh(&direct, &cached_copy), "{}: section {key:?} differs from its copy at radius {r}", w.name);
                if r == 1 {
                    assert!(same_mesh(&direct, &default), "{}: section {key:?} differs between the tables-off mesh at radius 1 and the default", w.name);
                } else if w.name == "tint_soup" {
                    differs += usize::from(!same_mesh(&direct, &default));
                }
                compared += 1;
            }
            drawn += default.is_some() as usize;
        }
    }
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    eprintln!("biome blend: {compared} section meshes identical with and without the tables ({drawn} sections drawn, {differs} differ from radius 1)");
    assert!(compared > if release { 8 * 5 * 150 } else { 8 * 5 * 8 } && drawn * 4 > compared / 8);
    assert!(differs > 0, "no radius changed the synthetic world's colours");
}

/// `MC_MESH_BENCH=1` (the figures come as the failure message): the time of a section by radius. Every section of the first bench worlds meshed one after
/// the other per radius, rounds interleaved; the sum of the per-section times (median of the rounds), and the share of the sections that have tinted blocks.
#[test]
fn biome_blend_bench() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MC_MESH_BENCH").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    let mut report = String::new();
    for w in bench_worlds(8, 8).into_iter().filter(|w| ["explore", "forest", "jungle", "swamp", "river", "tint_soup"].contains(&w.name)) {
        let radii = [1u8, 0, 2, 3, 4, 5, 6, 7];
        let mut totals: Vec<Vec<u64>> = vec![Vec::new(); radii.len()];
        let mut drawn = 0usize;
        for round in 0..=7 {
            let order: Vec<usize> = if round % 2 == 0 { (0..radii.len()).collect() } else { (0..radii.len()).rev().collect() };
            for i in order {
                let mut ns = 0u64;
                drawn = 0;
                with_radius(Some(radii[i]), || {
                    for &k in &w.keys {
                        let t = std::time::Instant::now();
                        let c = render_world::compile_chunk(&w.chunks, &atlas, &colors, true, 2, true, k);
                        ns += t.elapsed().as_nanos() as u64;
                        drawn += c.is_some() as usize;
                    }
                });
                if round > 0 {
                    totals[i].push(ns);
                }
            }
        }
        let base = median(&mut totals[0]) as f64;
        for (i, r) in radii.iter().enumerate() {
            let t = median(&mut totals[i]);
            report += &format!(
                "BLENDBENCH {:<10} r {r} ({:>2}x{:<2}) sections {:>5} drawn {:>5} | sum {:>9} us | per drawn section {:>7.1} us | vs r 1 {:+.2} %\n",
                w.name,
                2 * r + 1,
                2 * r + 1,
                w.keys.len(),
                drawn,
                t / 1000,
                t as f64 / drawn.max(1) as f64 / 1000.0,
                (t as f64 / base - 1.0) * 100.0
            );
        }
    }
    eprintln!("{report}");
    panic!("{report}");
}
