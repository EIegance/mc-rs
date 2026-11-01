//! Biome size (WG-BS): the global size (`zoom_count`) and the per-biome size factors of the layer stack.
use super::*;
use mc_worldgen_config::{BiomePlacement, BiomeSize, Climate};

const N: i32 = 640;

fn area(cfg: &LayerConfig, seed: i64, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
    Layer::init_config(seed, cfg).0.get_area(x, z, w, h)
}

fn with_size(biome: i32, size: f64) -> LayerConfig {
    let mut c = LayerConfig::vanilla(WorldGeneratorType::Default);
    c.biome_sizes.push(BiomeSize { biome, size });
    c
}

/// (cells of the biome, number of 4-connected patches of it) in a window.
fn patches(grid: &[i32], w: i32, h: i32, id: i32) -> (usize, usize) {
    let mut seen = vec![false; grid.len()];
    let (mut cells, mut count) = (0, 0);
    for start in 0..grid.len() {
        if grid[start] != id || seen[start] {
            continue;
        }
        count += 1;
        seen[start] = true;
        let mut stack = vec![start];
        while let Some(k) = stack.pop() {
            cells += 1;
            let (i, j) = ((k as i32) % w, (k as i32) / w);
            for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (ni, nj) = (i + di, j + dj);
                if ni < 0 || nj < 0 || ni >= w || nj >= h {
                    continue;
                }
                let nk = (ni + nj * w) as usize;
                if grid[nk] == id && !seen[nk] {
                    seen[nk] = true;
                    stack.push(nk);
                }
            }
        }
    }
    (cells, count)
}

/// Mean patch area and the share of the window, over a few seeds.
fn stats(cfg: &LayerConfig, id: i32) -> (f64, f64) {
    let (mut cells, mut count) = (0usize, 0usize);
    for seed in [11i64, 4242, -987_654_321] {
        let g = area(cfg, seed, -N / 2, -N / 2, N, N);
        let (c, n) = patches(&g, N, N, id);
        cells += c;
        count += n;
    }
    (cells as f64 / count.max(1) as f64, cells as f64 / (3 * N * N) as f64)
}

fn boundaries(g: &[i32], w: i32, h: i32) -> usize {
    (0..h).flat_map(|j| (0..w - 1).map(move |i| (i, j))).filter(|&(i, j)| g[(i + j * w) as usize] != g[(i + 1 + j * w) as usize]).count()
}

#[test]
fn a_size_of_one_or_no_entry_is_the_vanilla_stack() {
    for seed in [0i64, 7, -123_456_789_012] {
        let vanilla = Layer::init(seed, WorldGeneratorType::Default).0.get_area(-100, 40, 90, 70);
        assert_eq!(area(&LayerConfig::vanilla(WorldGeneratorType::Default), seed, -100, 40, 90, 70), vanilla);
        assert_eq!(area(&with_size(DESERT, 1.0), seed, -100, 40, 90, 70), vanilla, "a size of 1 builds no layer");
        let large = Layer::init(seed, WorldGeneratorType::LargeBiomes).0.get_area(-60, -60, 80, 80);
        let mut c = LayerConfig::vanilla(WorldGeneratorType::Default);
        c.zoom_count = 6;
        assert_eq!(area(&c, seed, -60, -60, 80, 80), large, "global size 6 is the large biomes stack");
    }
}

#[test]
fn the_global_size_doubles_the_width_of_the_regions_per_step() {
    let edges = |zooms: i32| {
        let mut c = LayerConfig::vanilla(WorldGeneratorType::Default);
        c.zoom_count = zooms;
        [99i64, -5, 123_456].iter().map(|&seed| boundaries(&area(&c, seed, -N / 2, -N / 2, N, N), N, N)).sum::<usize>()
    };
    let (e4, e5, e6) = (edges(4) as f64, edges(5) as f64, edges(6) as f64);
    // a region 4 times as wide has a quarter of the boundaries per row (2 times per step)
    assert!(e4 / e6 > 2.5 && e4 / e6 < 7.0, "boundaries at size 4 / size 6 = {}", e4 / e6);
    assert!(e4 > e5 && e5 > e6, "{e4} {e5} {e6}");
}

#[test]
fn a_larger_size_makes_larger_patches_with_the_same_share() {
    let (base_area, base_share) = stats(&LayerConfig::vanilla(WorldGeneratorType::Default), DESERT);
    let (a2, s2) = stats(&with_size(DESERT, 2.0), DESERT);
    let (a3, s3) = stats(&with_size(DESERT, 3.0), DESERT);
    assert!(a2 > base_area * 1.5, "size 2: patches {base_area} -> {a2}");
    assert!(a3 > a2 * 1.1, "size 3 above size 2: {a2} -> {a3}");
    for s in [s2, s3] {
        assert!(s > base_share * 0.6 && s < base_share * 1.5, "the share of the land stays about the same: {base_share} -> {s}");
    }
}

#[test]
fn a_smaller_size_makes_smaller_patches() {
    let (base_area, base_share) = stats(&LayerConfig::vanilla(WorldGeneratorType::Default), FOREST);
    let (half, half_share) = stats(&with_size(FOREST, 0.5), FOREST);
    let (quarter, _) = stats(&with_size(FOREST, 0.25), FOREST);
    assert!(half < base_area * 0.8, "size 0.5: patches {base_area} -> {half}");
    assert!(quarter < half, "size 0.25 below 0.5: {half} -> {quarter}");
    // (the share follows the coarse cells' share of the pick table, about the vanilla one)
    assert!(half_share > base_share * 0.5 && half_share < base_share * 1.6, "{base_share} -> {half_share}");
}

#[test]
fn a_custom_biome_can_be_sized_too() {
    let placed = |size: f64| {
        let mut c = with_size(40, size);
        c.placements.push(BiomePlacement { biome: 40, climate: Climate::Temperate, weight: 2.0 });
        c
    };
    let (base, _) = stats(&placed(1.0), 40);
    let (big, _) = stats(&placed(2.5), 40);
    let (small, _) = stats(&placed(0.5), 40);
    assert!(big > base * 1.5 && small < base, "{small} < {base} < {big}");
}

#[test]
fn sized_stacks_answer_the_same_in_any_window() {
    for size in [3.0, 1.5, 0.5, 0.25] {
        let mut cfg = with_size(DESERT, size);
        cfg.biome_sizes.push(BiomeSize { biome: PLAINS, size: if size > 1.0 { 0.5 } else { 2.0 } });
        let whole = area(&cfg, 31337, -70, -50, 140, 100);
        for (wx, wz, w, h) in [(-33, -7, 21, 40), (0, 0, 1, 1), (50, 20, 19, 29), (-70, 30, 140, 3), (-71, -51, 3, 3)] {
            let part = area(&cfg, 31337, wx, wz, w, h);
            for j in 0..h {
                for i in 0..w {
                    assert_eq!(part[(i + j * w) as usize], whole[((wx + 70 + i) + (wz + 50 + j) * 140) as usize], "size {size} window ({wx},{wz})");
                }
            }
        }
    }
}

#[test]
fn the_order_of_the_size_entries_does_not_matter() {
    let mut a = with_size(DESERT, 2.0);
    a.biome_sizes.push(BiomeSize { biome: TAIGA, size: 0.5 });
    let mut b = with_size(TAIGA, 0.5);
    b.biome_sizes.push(BiomeSize { biome: DESERT, size: 2.0 });
    assert_eq!(area(&a, 5, 0, 0, 120, 120), area(&b, 5, 0, 0, 120, 120));
}

#[test]
fn sizes_never_turn_ocean_into_land() {
    let vanilla = area(&LayerConfig::vanilla(WorldGeneratorType::Default), 77, -100, -100, 200, 200);
    for size in [0.25, 3.0] {
        let sized = area(&with_size(DESERT, size), 77, -100, -100, 200, 200);
        // (a size layer touches land biomes alone: every ocean cell stays)
        assert!(vanilla.iter().zip(&sized).all(|(&o, &v)| o != OCEAN || v == OCEAN), "size {size}");
    }
}
