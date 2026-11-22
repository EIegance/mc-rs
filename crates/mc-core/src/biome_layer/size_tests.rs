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

/// The biome and its hills variant (the hills are the same patch).
fn family(id: i32) -> Vec<i32> {
    match id {
        DESERT => vec![DESERT, DESERT_HILLS],
        FOREST => vec![FOREST, FOREST_HILLS],
        _ => vec![id],
    }
}

/// (cells of the biome, number of runs of it) along the rows and the columns of a window. Rivers, beaches and edges do not end a run
/// (they cut thin lines through a patch), any other biome and the window's edge do.
fn runs(grid: &[i32], w: i32, h: i32, fam: &[i32]) -> (usize, usize) {
    let (mut cells, mut count) = (0, 0);
    let transparent = |v: i32| v == RIVER || v == FROZEN_RIVER || v == BEACH;
    for (lines, len, step, stride) in [(h, w, 1, w), (w, h, w, 1)] {
        for l in 0..lines {
            let mut in_run = false;
            for k in 0..len {
                let v = grid[(l * stride + k * step) as usize];
                if fam.contains(&v) {
                    cells += 1;
                    if !in_run {
                        count += 1;
                        in_run = true;
                    }
                } else if !transparent(v) {
                    in_run = false;
                }
            }
        }
    }
    (cells, count)
}

/// Mean patch width (cells of a run) and the share of the window, over a few seeds.
fn stats(cfg: &LayerConfig, id: i32) -> (f64, f64) {
    let (mut cells, mut count) = (0usize, 0usize);
    let fam = family(id);
    for seed in [11i64, 4242, -987_654_321] {
        let g = area(cfg, seed, -N / 2, -N / 2, N, N);
        let (c, n) = runs(&g, N, N, &fam);
        cells += c;
        count += n;
    }
    (cells as f64 / count.max(1) as f64, cells as f64 / (6 * N * N) as f64)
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
    // (3 seeds of 1-D runs, speckle included: only the direction; `a_larger_size_is_never_rarer_over_many_seeds` measures patch areas over 24 seeds)
    assert!(a2 > base_area * 1.1, "size 2: patches {base_area} -> {a2}");
    assert!(a3 > base_area * 1.1, "size 3: patches {base_area} -> {a3}");
    for s in [s2, s3] {
        // (3 seeds: one window without the biome moves this a lot; the 24-seed test pins the share)
        assert!(s > base_share * 0.35 && s < base_share * 1.8, "the share of the land stays about the same: {base_share} -> {s}");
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
        for (wx, wz, w, h) in [(-33, -7, 21, 40), (0, 0, 1, 1), (50, 20, 19, 29), (-70, 30, 140, 3), (-70, -50, 3, 3)] {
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
fn sizes_leave_the_ocean_alone() {
    let vanilla = area(&LayerConfig::vanilla(WorldGeneratorType::Default), 77, -100, -100, 200, 200);
    for size in [0.25, 3.0] {
        let sized = area(&with_size(DESERT, size), 77, -100, -100, 200, 200);
        // (a size layer touches land biomes alone)
        // (zooming picks between neighbours by whether they are equal, so a few coast cells move: well under 3 %)
        let moved = vanilla.iter().zip(&sized).filter(|(&o, &v)| o == OCEAN && v != OCEAN).count();
        assert!(moved * 100 < vanilla.len() * 3, "size {size}: {moved} ocean cells became land");
    }
}

/// 4-connected patches of the biome family in a window: (cells, patches, patches under 16 cells).
fn patches(grid: &[i32], w: i32, h: i32, fam: &[i32]) -> (usize, usize, usize) {
    let mut seen = vec![false; grid.len()];
    let (mut cells, mut count, mut tiny) = (0, 0, 0);
    let mut stack = Vec::new();
    for s in 0..grid.len() {
        if seen[s] || !fam.contains(&grid[s]) {
            continue;
        }
        seen[s] = true;
        stack.push(s);
        let mut n = 0;
        while let Some(k) = stack.pop() {
            n += 1;
            let (i, j) = ((k as i32) % w, (k as i32) / w);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (a, b) = (i + di, j + dj);
                if a < 0 || b < 0 || a >= w || b >= h {
                    continue;
                }
                let q = (a + b * w) as usize;
                if !seen[q] && fam.contains(&grid[q]) {
                    seen[q] = true;
                    stack.push(q);
                }
            }
        }
        cells += n;
        count += 1;
        tiny += usize::from(n < 16);
    }
    (cells, count, tiny)
}

/// Per size over many seeds: (cells of the biome, patches, patches under 16 cells, seeds without the biome).
fn size_numbers(id: i32, size: f64, seeds: i64) -> (usize, usize, usize, usize) {
    let fam = family(id);
    let cfg = if size == 1.0 { LayerConfig::vanilla(WorldGeneratorType::Default) } else { with_size(id, size) };
    let (mut cells, mut count, mut tiny, mut empty) = (0usize, 0usize, 0usize, 0usize);
    for seed in 0..seeds {
        let g = area(&cfg, seed * 7919 + 1, -N / 2, -N / 2, N, N);
        let (c, n, t) = patches(&g, N, N, &fam);
        cells += c;
        count += n;
        tiny += t;
        empty += usize::from(n == 0);
    }
    (cells, count, tiny, empty)
}

/// WORLDGEN-FIX-B: a larger size is larger patches, never rarer ones. The coarse cell used to be the biome only if its first cell was (a coastal or
/// foreign first cell dropped the whole cell), so size 4 held 0.80x of the size 1 cells of the desert over these seeds (and a seed in ten none).
/// Now the cells follow the share draw: the biome's share of the land stays (a little above, as bigger patches survive the zooms' smoothing).
#[test]
fn a_larger_size_is_never_rarer_over_many_seeds() {
    for id in [DESERT, FOREST] {
        let (base, base_patches, ..) = size_numbers(id, 1.0, 24);
        let mut last_area = base as f64 / base_patches as f64;
        for size in [2.0, 4.0] {
            let (cells, patches, ..) = size_numbers(id, size, 24);
            let ratio = cells as f64 / base as f64;
            assert!((0.9..1.4).contains(&ratio), "biome {id} size {size}: {ratio:.2}x of the size 1 cells");
            let mean = cells as f64 / patches as f64;
            assert!(mean > last_area * 1.2, "biome {id} size {size}: mean patch area {last_area:.0} -> {mean:.0}");
            last_area = mean;
        }
    }
}

/// A growing biome that is not in the pick table (a rare variant) keeps the representative rule: no share to draw.
#[test]
fn a_growing_biome_without_a_share_still_grows_by_its_representative() {
    let cfg = with_size(MUSHROOM_ISLAND, 2.0);
    let (grow, shrink) = Layer::size_rules(&cfg);
    assert!(shrink.is_empty());
    assert!(grow.iter().all(|r| r.grow && r.share == 0));
}

/// Prints the measurement table; with `WGFIXB_PANIC=1` (`remote.py test ... --env WGFIXB_PANIC=1`, where a passing test's output is not shown) it fails with it.
fn report(lines: &[String]) {
    let text = lines.join("\n");
    assert!(std::env::var("WGFIXB_PANIC").is_err(), "\n{text}");
    eprintln!("{text}");
}

/// WGFIXB measurement table: per biome and size, the cells (share of the land), the patch count and the mean patch area.
#[test]
fn wgfixb_size_measure() {
    let mut lines = Vec::new();
    for id in [DESERT, FOREST] {
        let base = size_numbers(id, 1.0, 24).0;
        for size in [1.0, 2.0, 4.0] {
            let (cells, count, tiny, empty) = size_numbers(id, size, 24);
            lines.push(format!(
                "WGFIXB biome {id} size {size}: cells {cells} ({:.2}x of size 1), patches {count}, mean area {:.1}, tiny (<16) {tiny}, seeds without it {empty}/24",
                cells as f64 / base.max(1) as f64,
                cells as f64 / count.max(1) as f64
            ));
        }
    }
    report(&lines);
}

/// WGFIXB diagnostic: what surrounds the patches of the desert family under 16 cells (strict 4-connected components): ocean, river, beach, window
/// edge, another land biome; and a few crops. `WGFIXB_PANIC=1` shows the lines.
#[test]
fn wgfixb_tiny_diag() {
    let fam = family(DESERT);
    let mut lines = Vec::new();
    for size in [1.0, 4.0] {
        let cfg = if size == 1.0 { LayerConfig::vanilla(WorldGeneratorType::Default) } else { with_size(DESERT, size) };
        // classes: ocean, river, beach, edge, land (the most of the cells around the patch)
        let mut classes = [0usize; 5];
        let mut crops = 0;
        let mut sizes = [0usize; 6]; // 1, 2-3, 4-7, 8-15, 16-63, 64+
        for seed in 0..8i64 {
            let g = area(&cfg, seed * 7919 + 1, -N / 2, -N / 2, N, N);
            let mut seen = vec![false; g.len()];
            for s in 0..g.len() {
                if seen[s] || !fam.contains(&g[s]) {
                    continue;
                }
                let mut comp = vec![s];
                seen[s] = true;
                let mut k = 0;
                while k < comp.len() {
                    let (i, j) = ((comp[k] as i32) % N, (comp[k] as i32) / N);
                    k += 1;
                    for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (a, b) = (i + di, j + dj);
                        if a < 0 || b < 0 || a >= N || b >= N {
                            continue;
                        }
                        let q = (a + b * N) as usize;
                        if !seen[q] && fam.contains(&g[q]) {
                            seen[q] = true;
                            comp.push(q);
                        }
                    }
                }
                let n = comp.len();
                sizes[match n {
                    1 => 0,
                    2..=3 => 1,
                    4..=7 => 2,
                    8..=15 => 3,
                    16..=63 => 4,
                    _ => 5,
                }] += 1;
                if n >= 16 {
                    continue;
                }
                let mut around = [0usize; 5];
                for &c in &comp {
                    let (i, j) = ((c as i32) % N, (c as i32) / N);
                    for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (a, b) = (i + di, j + dj);
                        if a < 0 || b < 0 || a >= N || b >= N {
                            around[3] += 1;
                            continue;
                        }
                        let v = g[(a + b * N) as usize];
                        if fam.contains(&v) {
                            continue;
                        }
                        around[match v {
                            OCEAN | 24 | FROZEN_OCEAN => 0,
                            RIVER | FROZEN_RIVER => 1,
                            BEACH => 2,
                            _ => 4,
                        }] += 1;
                    }
                }
                let top = (0..5).max_by_key(|&c| around[c]).unwrap();
                classes[top] += 1;
                if size == 4.0 && crops < 4 && n >= 4 {
                    crops += 1;
                    let (ci, cj) = ((comp[0] as i32) % N, (comp[0] as i32) / N);
                    lines.push(format!("crop seed {seed} size {n} at ({ci},{cj}) (biome ids, hex)"));
                    for dj in -6..=6 {
                        let mut r = String::new();
                        for di in -10..=10 {
                            let (a, b) = (ci + di, cj + dj);
                            r.push_str(&if a < 0 || b < 0 || a >= N || b >= N { " .".to_string() } else { format!("{:2x}", g[(a + b * N) as usize]) });
                        }
                        lines.push(r);
                    }
                }
            }
        }
        lines.push(format!("WGFIXB size {size}: patches by cells [1, 2-3, 4-7, 8-15, 16-63, 64+] = {sizes:?}; tiny patches by main neighbour [ocean, river, beach, edge, land] = {classes:?}"));
    }
    report(&lines);
}

/// Patches of the family where a river up to 3 cells wide does not end one: (cells, patches, patches under 16 cells). A river cut through a
/// desert leaves the desert on both sides: they are one patch (union of the cells a straight line of river cells apart).
fn patches_bridged(grid: &[i32], w: i32, h: i32, fam: &[i32]) -> (usize, usize, usize) {
    fn find(p: &mut [usize], mut a: usize) -> usize {
        while p[a] != a {
            p[a] = p[p[a]];
            a = p[a];
        }
        a
    }
    let mut parent: Vec<usize> = (0..grid.len()).collect();
    let is_fam = |k: usize| fam.contains(&grid[k]);
    let river = |v: i32| v == RIVER || v == FROZEN_RIVER;
    for j in 0..h {
        for i in 0..w {
            let k = (i + j * w) as usize;
            if !is_fam(k) {
                continue;
            }
            for (di, dj) in [(1, 0), (0, 1)] {
                let (mut a, mut b) = (i + di, j + dj);
                let mut skipped = 0;
                while a < w && b < h && river(grid[(a + b * w) as usize]) && skipped < 3 {
                    a += di;
                    b += dj;
                    skipped += 1;
                }
                if a < w && b < h {
                    let q = (a + b * w) as usize;
                    if is_fam(q) {
                        let (x, y) = (find(&mut parent, k), find(&mut parent, q));
                        parent[x] = y;
                    }
                }
            }
        }
    }
    // (a patch that touches the window's edge is cut by it: its cells count, it is not a patch of the statistics)
    let mut sizes = std::collections::HashMap::new();
    let mut edge = std::collections::HashSet::new();
    for k in 0..grid.len() {
        if is_fam(k) {
            let root = find(&mut parent, k);
            *sizes.entry(root).or_insert(0usize) += 1;
            let (i, j) = ((k as i32) % w, (k as i32) / w);
            if i == 0 || j == 0 || i == w - 1 || j == h - 1 {
                edge.insert(root);
            }
        }
    }
    let inner: Vec<usize> = sizes.iter().filter(|(r, _)| !edge.contains(*r)).map(|(_, &n)| n).collect();
    (inner.iter().sum(), inner.len(), inner.iter().filter(|&&n| n < 16).count())
}

/// The window of the patch statistics (cells, 4 blocks each: 6144 blocks): a size 4 patch is 1024 cells wide.
const BIG: i32 = 1536;

/// `area` with the keep layers left out when `off`.
fn area_keep(cfg: &LayerConfig, off: bool, seed: i64, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
    KEEP_OFF.with(|k| k.set(off));
    let g = area(cfg, seed, x, z, w, h);
    KEEP_OFF.with(|k| k.set(false));
    g
}

/// WGFIXB: the same table as `wgfixb_size_measure` with the rivers bridged (a river does not end a patch), with and without the keep layer, and the
/// biome map of a seed at size 1 and size 4 (one character per cell: `0` + the biome id) for the shots.
#[test]
fn wgfixb_size_maps() {
    let mut lines = Vec::new();
    for id in [DESERT, FOREST] {
        let fam = family(id);
        let mut base = 0usize;
        for (size, off) in [(1.0, false), (2.0, false), (4.0, false), (4.0, true)] {
            let cfg = if size == 1.0 { LayerConfig::vanilla(WorldGeneratorType::Default) } else { with_size(id, size) };
            let (mut cells, mut npatch, mut tiny, mut strict_tiny) = (0, 0, 0, 0);
            for seed in 0..6i64 {
                let g = area_keep(&cfg, off, seed * 7919 + 1, -BIG / 2, -BIG / 2, BIG, BIG);
                let (c, n, t) = patches_bridged(&g, BIG, BIG, &fam);
                cells += c;
                npatch += n;
                tiny += t;
                strict_tiny += patches(&g, BIG, BIG, &fam).2;
            }
            if size == 1.0 {
                base = cells;
            }
            lines.push(format!(
                "WGFIXB bridged biome {id} size {size} keep {}: cells {cells} ({:.2}x), patches {npatch}, mean area {:.1}, under 16 cells {tiny} ({:.0}%), strict under 16 {strict_tiny}",
                if off { "off" } else { "on" },
                cells as f64 / base.max(1) as f64,
                cells as f64 / npatch.max(1) as f64,
                100.0 * tiny as f64 / npatch.max(1) as f64
            ));
        }
    }
    for (size, off) in [(1.0, false), (4.0, false), (4.0, true)] {
        let cfg = if size == 1.0 { LayerConfig::vanilla(WorldGeneratorType::Default) } else { with_size(DESERT, size) };
        let g = area_keep(&cfg, off, 7919 + 1, -256, -256, 512, 512);
        lines.push(format!("MAP size {size} keep {}", if off { "off" } else { "on" }));
        for row in g.chunks(512) {
            lines.push(row.iter().map(|&v| char::from(b'0' + v.clamp(0, 70) as u8)).collect());
        }
    }
    report(&lines);
}
