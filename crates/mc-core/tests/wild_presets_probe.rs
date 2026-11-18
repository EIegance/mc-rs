//! The eight wild single-biome presets (WG-PRESETS-D) in a world made entirely of their biome (`layers.test_bed`): the terrain has the character
//! the preset promises (lakes, oases, steps, towers) and nothing floats. `WILD_PROBE=1` fails the test with a report of the numbers (for tuning).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::initial_config;
use std::collections::BTreeMap;
use std::sync::Arc;

const N: i32 = 12;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

#[derive(Default, Debug)]
struct Stats {
    cols: usize,
    min_ground: i32,
    max_ground: i32,
    water_cols: usize,
    /// columns whose highest non-air block is deeper than 2 under a lake/ocean surface: the water depth
    deep_water_cols: usize,
    top: BTreeMap<i32, usize>,
    /// non-wood, non-leaf solid blocks with air below them and a solid block somewhere lower in the column (overhangs, arches, floating junk)
    overhang: usize,
    /// columns in which a block with nothing solid at all below it exists (floating islands)
    floating_cols: usize,
    /// share of columns whose ground height equals the east neighbour's (flat steps)
    flat_pairs: usize,
    height_hist: BTreeMap<i32, usize>,
    /// y of the highest water block in the columns whose highest block is water
    water_top: BTreeMap<i32, usize>,
}

fn probe(preset: &'static str, seed: i64) -> Stats {
    let mut cfg = initial_config(preset, WorldGeneratorType::Default).expect("preset").gen;
    let id = cfg.band_biomes[0].id;
    cfg.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: id, cx: 0, cz: 0, radius: 1 << 24 });
    let sea = cfg.terrain.sea_level;
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg))));
    world.seed_unpinned(seed);
    for cx in -N / 2 - 1..N / 2 + 1 {
        for cz in -N / 2 - 1..N / 2 + 1 {
            world.load_chunk(cx, cz);
        }
    }
    let span = N * 16;
    let (x0, z0) = (-span / 2, -span / 2);
    let mut s = Stats { min_ground: i32::MAX, max_ground: i32::MIN, ..Stats::default() };
    let mut heights = vec![0i32; (span * span) as usize];
    for dx in 0..span {
        for dz in 0..span {
            let (x, z) = (x0 + dx, z0 + dz);
            let col: Vec<i32> = (0..128).map(|y| world.get_block(x, y, z)).collect();
            // ground: the highest block that is not air, water, ice-on-water, snow layer, leaves or log (tree parts)
            let top_any = col.iter().rposition(|&b| b != 0).unwrap_or(0) as i32;
            let ground = col.iter().rposition(|&b| !matches!(b, 0 | 8 | 9 | 78 | 17 | 18 | 106 | 31 | 32 | 37 | 38 | 175)).unwrap_or(0) as i32;
            heights[(dx * span + dz) as usize] = ground;
            s.cols += 1;
            s.min_ground = s.min_ground.min(ground);
            s.max_ground = s.max_ground.max(ground);
            *s.height_hist.entry(ground).or_default() += 1;
            let tb = col[top_any as usize];
            *s.top.entry(if matches!(tb, 17 | 18 | 78 | 31 | 32 | 37 | 38 | 175 | 106) { col[ground as usize] } else { tb }).or_default() += 1;
            if matches!(col[ground as usize + 1..].iter().find(|&&b| b != 0), Some(8 | 9)) || matches!(col[top_any as usize], 8 | 9) {
                s.water_cols += 1;
                if col[top_any as usize] == 9 || col[top_any as usize] == 8 {
                    *s.water_top.entry(top_any).or_default() += 1;
                }
                if ground < sea - 3 {
                    s.deep_water_cols += 1;
                }
            }
            // overhangs / floating: scanning down from the top, a solid (not wood / leaf / plant) block over air
            let solid = |b: i32| !matches!(b, 0 | 8 | 9 | 10 | 11 | 78 | 17 | 18 | 106 | 31 | 32 | 37 | 38 | 175 | 39 | 40 | 81 | 83 | 86 | 103 | 111 | 51);
            for y in (0..128usize).rev() {
                if solid(col[y]) {
                    if y > 0 && col[y - 1] == 0 && !col[..y].iter().any(|&b| solid(b)) {
                        s.floating_cols += 1;
                        break;
                    }
                    if y > 0 && col[y - 1] == 0 && col[..y].iter().any(|&b| solid(b)) {
                        s.overhang += 1;
                    }
                }
            }
        }
    }
    for dx in 0..span - 1 {
        for dz in 0..span {
            if heights[(dx * span + dz) as usize] == heights[((dx + 1) * span + dz) as usize] {
                s.flat_pairs += 1;
            }
        }
    }
    s
}

fn report(preset: &'static str, seed: i64) -> String {
    let s = probe(preset, seed);
    let n = s.cols as f64;
    let mut wt: Vec<(i32, usize)> = s.water_top.iter().map(|(&k, &v)| (k, v)).collect();
    wt.sort_by_key(|t| std::cmp::Reverse(t.1));
    wt.truncate(4);
    let mut top: Vec<(i32, usize)> = s.top.iter().map(|(&k, &v)| (k, v)).collect();
    top.sort_by_key(|t| std::cmp::Reverse(t.1));
    top.truncate(6);
    let mut modes: Vec<(i32, usize)> = s.height_hist.iter().map(|(&k, &v)| (k, v)).collect();
    modes.sort_by_key(|t| std::cmp::Reverse(t.1));
    modes.truncate(6);
    format!(
        "{preset} seed {seed}: ground {}..{}, water {:.1}% (deep {:.1}%), flat pairs {:.0}%, overhang cells {}, floating cols {}, top blocks {:?}, height modes {:?}, water tops {:?}, ground 64..=70 cols {}",
        s.min_ground,
        s.max_ground,
        100.0 * s.water_cols as f64 / n,
        100.0 * s.deep_water_cols as f64 / n,
        100.0 * s.flat_pairs as f64 / n,
        s.overhang,
        s.floating_cols,
        top,
        modes,
        wt,
        s.height_hist.range(64..=70).map(|(_, v)| v).sum::<usize>()
    )
}

const WILDS: [&str; 14] = [
    "alpine-tarns",
    "maple-ridges",
    "terraced-hills",
    "red-arches",
    "basalt-shore",
    "fungal-hollow",
    "dune-sea",
    "ice-needles",
    "cenote-jungle",
    "hollow-hills",
    "geyser-basin",
    "windcut-steppe",
    "crevasse-glacier",
    "sunken-groves",
];

#[test]
fn the_wild_biomes_have_their_terrain() {
    big(|| {
        let mut lines = Vec::new();
        for preset in WILDS {
            for seed in [12345i64, 7] {
                lines.push(report(preset, seed));
            }
        }
        if std::env::var_os("WILD_PROBE").is_some() {
            panic!("probe report:\n{}", lines.join("\n"));
        }
        for preset in WILDS {
            let s = probe(preset, 12345);
            assert!(s.max_ground > s.min_ground, "{preset}: flat world");
            assert!(s.max_ground < 126, "{preset}: ground reaches the height limit ({})", s.max_ground);
            assert!(s.floating_cols < s.cols / 200, "{preset}: floating blocks in {} columns", s.floating_cols);
            let stone = *s.top.get(&1).unwrap_or(&0);
            assert!(stone < s.cols * 9 / 10, "{preset}: bare stone almost everywhere");
        }
        // the oases of the dunes reach the water (the lakes of the tarns are the region's: see the test below)
        assert!(probe("dune-sea", 12345).water_cols > 0, "no oasis water");
    });
}

/// `WILD_SCAN=1`: for each preset the first seed (of 0..200) whose biome stack has a cell of the biome within 2 km of the origin (for the place rows of the frozen test).
#[test]
fn scan_seeds_for_the_wild_biomes() {
    if std::env::var_os("WILD_SCAN").is_none() {
        return;
    }
    big(|| {
        let mut out = Vec::new();
        for preset in WILDS {
            let cfg = initial_config(preset, WorldGeneratorType::Default).expect("preset").gen;
            let id = cfg.band_biomes[0].id;
            let found: Vec<i64> = (0..200i64)
                .filter(|&seed| {
                    let (mut mixer, _) = mc_core::biome_layer::Layer::init_config(seed, &cfg.layers);
                    let ids = mixer.get_area(-500, -500, 1000, 1000);
                    (8..992).step_by(2).any(|z| (8..992).step_by(2).any(|x| ids[x + z * 1000] == id))
                })
                .take(4)
                .collect();
            out.push(format!("{preset}: seeds {found:?}"));
        }
        panic!("scan:
{}", out.join("
"));
    });
}

/// What the real Alpine Tarns region holds (not the test bed: the lake is the terrain of a region, read off its radial distance).
struct Tarn {
    small: Vec<(usize, f64)>,
    map: String,
    seed: i64,
    r: i32,
    /// areas (surface blocks) of the water bodies, largest first (bodies under 64 blocks left out)
    lakes: Vec<usize>,
    /// water depth of the deepest column
    deepest: i32,
    /// the highest ground in the ring 40..160 blocks round the lakes, and the mean ground of that ring
    rim_max: i32,
    rim_mean: f64,
    max_ground: i32,
}

fn tarn(seed: i64) -> Tarn {
    let cfg = initial_config("alpine-tarns", WorldGeneratorType::Default).expect("preset").gen;
    let sea = cfg.terrain.sea_level;
    let layers = cfg.layers.clone();
    let fp = mc_core::overworld::region_footprints(&cfg.layers, seed, -6000.0, -6000.0, 12000.0);
    let &(_, cx, cz, rad) = fp.iter().filter(|f| f.0 == 0).min_by(|a, b| (a.1 * a.1 + a.2 * a.2).total_cmp(&(b.1 * b.1 + b.2 * b.2))).expect("a tarn region within 6 km");
    let (cx, cz, r) = (cx as i32, cz as i32, (rad * 1.2) as i32);
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg))));
    world.seed_unpinned(seed);
    for x in (cx - r).div_euclid(16)..=(cx + r).div_euclid(16) {
        for z in (cz - r).div_euclid(16)..=(cz + r).div_euclid(16) {
            world.load_chunk(x, z);
        }
    }
    // a grid of every second column over the square of the region
    let n = r as usize + 1;
    let (mut water, mut ground) = (vec![false; n * n], vec![0i32; n * n]);
    let mut deepest = 0;
    // which 16-block cells lie inside the region (the real, wobbled footprint)
    let m = (2 * r as usize) / 16 + 1;
    let inside: Vec<bool> = (0..m * m).map(|k| mc_core::overworld::region_at(&layers, seed, (cx - r + 16 * (k / m) as i32 + 8) as f64, (cz - r + 16 * (k % m) as i32 + 8) as f64).is_some_and(|h| h.0 == 0)).collect();
    for i in 0..n {
        for j in 0..n {
            if !inside[(2 * i / 16).min(m - 1) * m + (2 * j / 16).min(m - 1)] {
                ground[i * n + j] = 63;
                continue;
            }
            let (x, z) = (cx - r + 2 * i as i32, cz - r + 2 * j as i32);
            let mut top = None;
            for y in (0..128).rev() {
                let b = world.get_block(x, y, z);
                if !matches!(b, 0 | 17 | 18 | 78 | 31 | 32 | 37 | 38 | 175 | 106) {
                    top = Some((y, b));
                    break;
                }
            }
            let (y, b) = top.unwrap_or((0, 1));
            if matches!(b, 8 | 9 | 79) {
                water[i * n + j] = true;
                let mut y2 = y;
                while y2 > 0 && matches!(world.get_block(x, y2, z), 8 | 9 | 79) {
                    y2 -= 1;
                }
                ground[i * n + j] = y2;
                deepest = deepest.max(y - y2);
            } else {
                ground[i * n + j] = y;
            }
        }
    }
    // connected water bodies (4-neighbour flood fill)
    let mut label = vec![usize::MAX; n * n];
    let mut lakes: Vec<(usize, Vec<usize>)> = Vec::new();
    for s in 0..n * n {
        if !water[s] || label[s] != usize::MAX {
            continue;
        }
        let id = lakes.len();
        let (mut stack, mut cells) = (vec![s], Vec::new());
        label[s] = id;
        while let Some(c) = stack.pop() {
            cells.push(c);
            let (i, j) = (c / n, c % n);
            for (di, dj) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (a, b) = (i as i32 + di, j as i32 + dj);
                if a < 0 || b < 0 || a >= n as i32 || b >= n as i32 {
                    continue;
                }
                let k = a as usize * n + b as usize;
                if water[k] && label[k] == usize::MAX {
                    label[k] = id;
                    stack.push(k);
                }
            }
        }
        lakes.push((cells.len() * 4, cells));
    }
    lakes.retain(|l| l.0 >= 64);
    lakes.sort_by_key(|l| std::cmp::Reverse(l.0));
    // the small ponds: area and the distance of the centroid from the centre as a share of the nominal radius
    let small: Vec<(usize, f64)> = lakes.iter().filter(|l| l.0 < 1500 && l.0 >= 200).map(|l| { let (si, sj) = l.1.iter().fold((0.0, 0.0), |a, &c| (a.0 + (c / n) as f64, a.1 + (c % n) as f64)); let (ci, cj) = (si / l.1.len() as f64 - r as f64 / 2.0, sj / l.1.len() as f64 - r as f64 / 2.0); (l.0, 2.0 * (ci * ci + cj * cj).sqrt() / (r as f64 / 1.2)) }).collect();
    // the ring round the lakes: land 20..80 grid steps (40..160 blocks) from any lake cell, by a distance map grown from the lake cells (chessboard)
    let mut dist = vec![i32::MAX; n * n];
    let mut queue: std::collections::VecDeque<usize> = lakes.iter().flat_map(|l| l.1.iter().copied()).collect();
    for &c in &queue {
        dist[c] = 0;
    }
    while let Some(c) = queue.pop_front() {
        let (i, j) = ((c / n) as i32, (c % n) as i32);
        if dist[c] >= 80 {
            continue;
        }
        for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= n as i32 || b >= n as i32 {
                continue;
            }
            let k = a as usize * n + b as usize;
            if dist[k] == i32::MAX {
                dist[k] = dist[c] + 1;
                queue.push_back(k);
            }
        }
    }
    let ring: Vec<i32> = (0..n * n).filter(|&k| (20..=80).contains(&dist[k])).map(|k| ground[k]).collect();
    let rim_max = ring.iter().copied().max().unwrap_or(0);
    let rim_mean = ring.iter().map(|&g| g as f64).sum::<f64>() / ring.len().max(1) as f64;
    let _ = sea;
    // a map of the region, one char per 16 blocks: '~' water, ' ' outside, else the ground above the sea in 8s (0..9)
    let mut map = String::new();
    for jj in (0..n).step_by(16) {
        for ii in (0..n).step_by(16) {
            let k = ii * n + jj;
            map.push(if !inside[(2 * ii / 16).min(m - 1) * m + (2 * jj / 16).min(m - 1)] { ' ' } else if water[k] { '~' } else { char::from_digit(((ground[k] - sea).max(0) / 8).min(9) as u32, 10).unwrap() });
        }
        map.push('\n');
    }
    Tarn {
        small,
        map, seed, r, lakes: lakes.iter().map(|l| l.0).collect(), deepest, rim_max, rim_mean, max_ground: ground.iter().copied().max().unwrap_or(0) }
}

/// Each Alpine Tarns region (the preset's own placement) holds one or two LARGE lakes formed by the terrain (a wide deep basin in a mountain bowl),
/// with the ground round them rising well above the water. `WILD_PROBE=1` fails the test with the numbers.
#[test]
fn the_alpine_tarns_region_holds_one_or_two_large_lakes() {
    big(|| {
        let sea = initial_config("alpine-tarns", WorldGeneratorType::Default).expect("preset").gen.terrain.sea_level;
        let seeds: Vec<i64> = match std::env::var("WILD_SEED") { Ok(v) => vec![v.parse().unwrap()], Err(_) => vec![12345, 7, 42, 1001] };
        let all: Vec<Tarn> = seeds.into_iter().map(tarn).collect();
        let lines: Vec<String> = all
            .iter()
            .map(|t| format!("seed {} r {}: lakes {:?}, small (area, rho) {:?}, deepest {}, rim max {} mean {:.1}, max ground {} (sea {sea})", t.seed, t.r, &t.lakes[..t.lakes.len().min(4)], t.small, t.deepest, t.rim_max, t.rim_mean, t.max_ground))
            .collect();
        if std::env::var_os("WILD_PROBE").is_some() {
            panic!("tarn report: {}
{}", all.iter().take(1).map(|t| t.map.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("
")).collect::<String>(), lines.join("
"));
        }
        for t in &all {
            let ctx = lines.join("\n");
            let big_lakes: Vec<usize> = t.lakes.iter().copied().filter(|&a| a >= 1500).collect();
            assert!((1..=2).contains(&big_lakes.len()), "seed {}: {} large water bodies
{ctx}", t.seed, big_lakes.len());
            assert!(big_lakes[0] >= 40_000, "seed {}: the lake is not grand ({})
{ctx}", t.seed, big_lakes[0]);
            // no scatter of ponds: the water that is not in the large lakes (shore pools) is a sliver
            let pools: usize = t.lakes.iter().copied().filter(|&a| a < 1500).sum();
            assert!(pools * 20 <= big_lakes.iter().sum::<usize>(), "seed {}: many small ponds ({pools} blocks)
{ctx}", t.seed);
            assert!(t.deepest >= 8, "seed {}: the lake is shallow ({})\n{ctx}", t.seed, t.deepest);
            assert!(t.rim_max >= sea + 35 && t.rim_mean >= sea as f64 + 12.0, "seed {}: no rim round the lake\n{ctx}", t.seed);
            assert!(t.max_ground < 126, "seed {}: ground reaches the height limit\n{ctx}", t.seed);
        }
    });
}
