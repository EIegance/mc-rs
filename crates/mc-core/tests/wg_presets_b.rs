//! WG-PRESETS-B (world gen presets 2, slice 15): our own biomes, Fjordland, the three cave presets and Wonders+ generate what the plan says. The
//! tests find spots with the generator's own biome stack and look at the chunks round them.
//!
//! `PRESETS_B_REPORT=1` makes the tests stop with their numbers as the failure message (how the biomes were tuned); `PRESETS_B_PPM_DIR=<dir>` writes
//! overview pictures of every biome (`<name>.ppm`, 8 pixels a chunk sample, the colour is the top block shaded by the height).

use mc_core::biome_layer::{Layer, WorldGeneratorType};
use mc_core::overworld::{survey_regions, OverworldGenerator, RawChunk};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{preset, GenConfig};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn cfg(id: &str) -> GenConfig {
    preset(id).unwrap_or_else(|| panic!("preset {id}")).gen
}

fn report_or(report: &str) {
    if std::env::var_os("PRESETS_B_REPORT").is_some() {
        panic!("REPORT\n{report}");
    }
}

fn generator(cfg: &GenConfig, seed: i64) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
    g.set_top(cfg.terrain.max_height.max(256));
    g
}

fn surface_y(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| !matches!(b, 0 | 8 | 9)).map_or(0, |p| p as i32)
}

/// The y of the highest block that is not air (water counts).
fn top_any(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| b != 0).map_or(0, |p| p as i32)
}

fn block_at(raw: &RawChunk, x: usize, z: usize, y: i32) -> u8 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h + y as usize]
}

fn cells(c: &GenConfig, seed: i64, half: i32) -> Vec<i32> {
    let (mut mixer, _) = Layer::init_config(seed, &c.layers);
    mixer.get_area(-half, -half, 2 * half, 2 * half)
}

fn id_of(c: &GenConfig, name: &str) -> i32 {
    c.band_biome_named(name).unwrap_or_else(|| panic!("biome {name}")).id
}

/// Spots (seed, x, z) of biome `id`: up to `per_seed` per seed, 600+ blocks apart, with `clear` cells (4 blocks each) of the same biome in every
/// direction.
fn spots(c: &GenConfig, id: i32, seeds: &[i64], per_seed: usize, clear: i32) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(i64, i64, i64)> = Vec::new();
    let half = 500;
    let w = (2 * half) as usize;
    for &seed in seeds {
        let ids = cells(c, seed, half);
        let lo = (clear.max(0) + 8) as usize;
        'scan: for z in (lo..w - lo).step_by(2) {
            for x in (lo..w - lo).step_by(2) {
                if ids[x + z * w] != id {
                    continue;
                }
                let ok = (-clear..=clear).step_by(2).all(|dz| (-clear..=clear).step_by(2).all(|dx| ids[(x as i32 + dx) as usize + (z as i32 + dz) as usize * w] == id));
                if !ok {
                    continue;
                }
                let (bx, bz) = ((x as i64 - half as i64) * 4, (z as i64 - half as i64) * 4);
                if out.iter().all(|s| s.0 != seed || (s.1 - bx).abs() + (s.2 - bz).abs() > 600) {
                    out.push((seed, bx, bz));
                    if out.iter().filter(|s| s.0 == seed).count() >= per_seed {
                        break 'scan;
                    }
                }
            }
        }
    }
    out
}

/// What a window of chunks looks like from above.
#[derive(Default, Debug)]
struct Stats {
    cols: usize,
    mean: f64,
    min: i32,
    max: i32,
    /// Columns whose top block (water counted) is water.
    wet: usize,
    /// The top block of every dry column by block id.
    tops: BTreeMap<u8, usize>,
    /// Columns with the target biome.
    mine: usize,
}

fn stats(g: &mut OverworldGenerator, cx0: i32, cz0: i32, n: i32, biome: i32) -> Stats {
    let mut s = Stats { min: i32::MAX, ..Stats::default() };
    let mut sum = 0i64;
    for cz in cz0..cz0 + n {
        for cx in cx0..cx0 + n {
            let raw = g.generate(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    if i32::from(raw.biomes[x | z << 4]) != biome {
                        continue;
                    }
                    s.mine += 1;
                    let y = surface_y(&raw, x, z);
                    s.cols += 1;
                    sum += i64::from(y);
                    s.min = s.min.min(y);
                    s.max = s.max.max(y);
                    if top_any(&raw, x, z) > y {
                        s.wet += 1;
                    } else {
                        *s.tops.entry(block_at(&raw, x, z, y)).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    s.mean = if s.cols > 0 { sum as f64 / s.cols as f64 } else { 0.0 };
    s
}

fn tops_text(s: &Stats) -> String {
    let mut v: Vec<(&u8, &usize)> = s.tops.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    v.iter().take(6).map(|(b, n)| format!("{b}:{n}")).collect::<Vec<_>>().join(" ")
}

fn share(s: &Stats, id: u8) -> f64 {
    s.tops.get(&id).copied().unwrap_or(0) as f64 / s.cols.max(1) as f64
}

/// With `PRESETS_B_PPM_DIR` set, writes a picture of the 49 x 49 chunk samples round (x, z) (every `step` chunks): the colour is the top block with a
/// hillshade, samples of biome `target` in full colour and the rest dimmed.
fn picture(name: &str, g: &mut OverworldGenerator, x: i64, z: i64, step: i32, target: i32) {
    let Some(dir) = std::env::var_os("PRESETS_B_PPM_DIR") else { return };
    let n = 49;
    let (c0x, c0z) = ((x / 16) as i32 - n / 2 * step, (z / 16) as i32 - n / 2 * step);
    let mut samples = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let raw = g.generate(c0x + i * step, c0z + j * step);
            let y = surface_y(&raw, 8, 8);
            let wet = top_any(&raw, 8, 8) > y;
            samples.push((y, if wet { 8 } else { block_at(&raw, 8, 8, y) }, i32::from(raw.biomes[8 | 8 << 4])));
        }
    }
    let ys: Vec<i32> = samples.iter().map(|s| s.0).collect();
    let (lo, hi) = (ys.iter().copied().filter(|&y| y > 50).min().unwrap_or(0), ys.iter().copied().max().unwrap_or(1).max(1));
    let at = |i: i32, j: i32| ys[(i.clamp(0, n - 1) + j.clamp(0, n - 1) * n) as usize];
    let colour = |i: i32, j: i32| -> [f32; 3] {
        let &(y, top, biome) = &samples[(i + j * n) as usize];
        let base = match top {
            8 | 9 => [0.12, 0.30, 0.65],
            10 | 11 => [0.95, 0.45, 0.05],
            1 => [0.5, 0.5, 0.5],
            2 => [0.30, 0.62, 0.22],
            3 => [0.45, 0.32, 0.20],
            12 => [0.85, 0.80, 0.55],
            13 => [0.55, 0.52, 0.50],
            24 => [0.80, 0.75, 0.50],
            48 => [0.30, 0.45, 0.30],
            78 | 80 => [0.97, 0.97, 1.0],
            79 => [0.55, 0.80, 0.95],
            82 => [0.60, 0.62, 0.70],
            159 => [0.92, 0.90, 0.85],
            172 => [0.62, 0.35, 0.25],
            _ => [0.3, 0.3, 0.3],
        };
        let wet = matches!(top, 8 | 9);
        let relief = 0.7 + 0.4 * ((y - lo).max(0) as f32 / (hi - lo).max(1) as f32);
        let slope = (at(i - 1, j - 1) - at(i + 1, j + 1)) as f32 * 0.02;
        let shade = if wet { 1.0 } else { (relief + slope).clamp(0.45, 1.3) };
        let dim = if biome == target { 1.0 } else { 0.55 };
        [base[0] * shade * dim, base[1] * shade * dim, base[2] * shade * dim]
    };
    let w = (n * 8) as usize;
    let mut out = format!("P6\n{w} {w}\n255\n").into_bytes();
    for py in 0..w {
        for px in 0..w {
            for ch in colour((px / 8) as i32, (py / 8) as i32) {
                out.push((ch.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    std::fs::create_dir_all(&dir).expect("the picture folder");
    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), out).expect("the picture");
}

const SEEDS: [i64; 4] = [101, 202, 303, 404];

/// (biome, cells of the same biome wanted round a spot): the sub-biome is 64 blocks wide, the variants 256, the shore strips are a few cells.
const BIOMES: [(&str, i32); 8] = [
    ("wildflower_meadow", 3),
    ("birch_highlands", 10),
    ("bayou", 10),
    ("karst_spires", 10),
    ("old_growth_taiga", 10),
    ("tidal_shoals", 0),
    ("glacier_coast", 0),
    ("salt_flats", 8),
];

// ---------------------------------------------------------------------------------------------------------------------------------
// rarity

/// The share of the land cells of 4 x 4 km (three seeds) that each new biome takes; each is present, none takes a large part of the land.
#[test]
fn the_new_biomes_appear_at_sensible_shares() {
    big(|| {
        let c = cfg("more-biomes");
        let mut rep = String::new();
        let mut land_total = 0usize;
        let mut count: BTreeMap<i32, usize> = BTreeMap::new();
        for seed in [101i64, 202, 303] {
            for id in cells(&c, seed, 500) {
                if !matches!(id, 0 | 10 | 24) {
                    land_total += 1;
                }
                *count.entry(id).or_insert(0) += 1;
            }
        }
        let mut bad = Vec::new();
        // (biome, lowest, highest share of the land cells in per cent)
        let want: [(&str, f64, f64); 8] = [
            ("wildflower_meadow", 0.8, 5.0),
            ("birch_highlands", 1.0, 8.0),
            ("bayou", 0.3, 5.0),
            ("karst_spires", 1.0, 8.0),
            ("old_growth_taiga", 0.5, 7.0),
            ("tidal_shoals", 0.05, 1.5),
            ("glacier_coast", 0.0, 1.0),
            ("salt_flats", 0.4, 6.0),
        ];
        for (name, lo, hi) in want {
            let id = id_of(&c, name);
            let n = count.get(&id).copied().unwrap_or(0);
            let pct = n as f64 * 100.0 / land_total as f64;
            let _ = writeln!(rep, "{name}: {n} cells = {pct:.2} % of {land_total} land cells (wanted {lo}..{hi})");
            if !(lo..=hi).contains(&pct) {
                bad.push(format!("{name}: {pct:.2} %"));
            }
        }
        report_or(&rep);
        assert!(bad.is_empty(), "{bad:?}\n{rep}");
    });
}

/// Fjordland: about one region per 70-110 km2 (the plan's order for the rare places), alone and in Wonders+.
#[test]
fn fjordland_appears_at_about_its_rate() {
    let mut rep = String::new();
    let mut bad = Vec::new();
    for (id, lo, hi) in [("fjordland", 0.7, 1.8), ("wonders-plus", 0.4, 1.8)] {
        let c = cfg(id);
        let d = c.layers.regions.iter().position(|r| r.name == "Fjordland").unwrap();
        let count: usize = [101i64, 202, 303].iter().map(|&seed| survey_regions(&c.layers, seed, -32000.0, -32000.0, 64000.0)[d].count).sum();
        let per_100 = count as f64 * 100.0 / (3.0 * 64.0 * 64.0);
        let _ = writeln!(rep, "{id}: Fjordland {count} regions = {per_100:.2} per 100 km2 (wanted {lo}..{hi}; one per {:.0} km2)", 100.0 / per_100);
        if !(lo..=hi).contains(&per_100) {
            bad.push(format!("{id}: {per_100:.2}"));
        }
    }
    report_or(&rep);
    assert!(bad.is_empty(), "{bad:?}\n{rep}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the ground of each biome

/// A fjord region of the nearest-to-origin kind for a seed.
fn fjord_spot(c: &GenConfig) -> (i64, (i64, i64)) {
    for seed in 0..400i64 {
        let d = c.layers.regions.iter().position(|r| r.name == "Fjordland").unwrap();
        if let Some(p) = survey_regions(&c.layers, seed, -8192.0, -8192.0, 16384.0).get(d).and_then(|s| s.nearest_to_origin) {
            return (seed, p);
        }
    }
    panic!("no seed has a Fjordland within 8 km")
}

#[test]
fn each_new_biome_has_the_ground_the_plan_describes() {
    big(|| {
        let c = cfg("more-biomes");
        let mut rep = String::new();
        let mut by: BTreeMap<&str, Vec<Stats>> = BTreeMap::new();
        for (name, clear) in BIOMES {
            let id = id_of(&c, name);
            let list = spots(&c, id, &SEEDS, 2, clear);
            let _ = writeln!(rep, "{name} (id {id}): {} spots {:?}", list.len(), list);
            assert!(!list.is_empty(), "no spot for {name}\n{rep}");
            for &(seed, bx, bz) in &list {
                let mut g = generator(&c, seed);
                let n = if clear == 0 { 13 } else { 5 };
                let s = stats(&mut g, (bx / 16) as i32 - n / 2, (bz / 16) as i32 - n / 2, n, id);
                let _ = writeln!(rep, "  seed {seed} ({bx}, {bz}): {} columns, y {}..{} mean {:.1}, wet {}, tops {}", s.cols, s.min, s.max, s.mean, s.wet, tops_text(&s));
                if !by.contains_key(name) {
                    picture(name, &mut g, bx, bz, if clear == 0 { 1 } else { 2 }, id);
                }
                by.entry(name).or_default().push(s);
            }
        }
        // the fjord region
        let f = cfg("fjordland");
        let (seed, (x, z)) = fjord_spot(&f);
        let fid = id_of(&f, "fjordland");
        let mut g = generator(&f, seed);
        let s = stats(&mut g, (x / 16) as i32 - 12, (z / 16) as i32 - 12, 25, fid);
        let _ = writeln!(rep, "fjordland seed {seed} ({x}, {z}): {} columns, y {}..{} mean {:.1}, wet {}, tops {}", s.cols, s.min, s.max, s.mean, s.wet, tops_text(&s));
        picture("fjordland", &mut g, x, z, 2, fid);
        report_or(&rep);
        let all = |name: &str| -> Vec<&Stats> { by.get(name).map(|v| v.iter().collect()).unwrap_or_default() };
        let mean = |name: &str| -> f64 {
            let v = all(name);
            v.iter().map(|s| s.mean * s.cols as f64).sum::<f64>() / v.iter().map(|s| s.cols).sum::<usize>().max(1) as f64
        };
        let tops = |name: &str, block: u8| -> f64 {
            let v = all(name);
            v.iter().map(|s| s.tops.get(&block).copied().unwrap_or(0)).sum::<usize>() as f64 / v.iter().map(|s| s.cols).sum::<usize>().max(1) as f64
        };
        let wet = |name: &str| -> f64 { all(name).iter().map(|s| s.wet).sum::<usize>() as f64 / all(name).iter().map(|s| s.cols).sum::<usize>().max(1) as f64 };
        // meadow: flat grass near the sea line; highlands: hilly; bayou: part water, part land; flats: a white crust
        assert!((62.0..78.0).contains(&mean("wildflower_meadow")) && tops("wildflower_meadow", 2) > 0.8, "{rep}");
        assert!(mean("birch_highlands") > mean("wildflower_meadow") + 3.0, "{rep}");
        assert!((0.1..0.9).contains(&wet("bayou")), "bayou wet share {}\n{rep}", wet("bayou"));
        assert!(tops("salt_flats", 159) > 0.4 && tops("salt_flats", 24) > 0.05, "salt flats crust {}\n{rep}", tops("salt_flats", 159));
        // the glacier: ice faces and snow-covered tops (a snow layer, 78, on top)
        assert!(tops("glacier_coast", 79) > 0.2 && tops("glacier_coast", 78) + tops("glacier_coast", 80) > 0.3, "{rep}");
        // the shoals: sand, about half of it under water
        assert!(tops("tidal_shoals", 12) > 0.15 && (0.25..0.85).contains(&wet("tidal_shoals")), "tidal wet {}\n{rep}", wet("tidal_shoals"));
        // the karst: sinkholes reach far below the ground (the lowest surface y of a spot) and hold a pond
        let deepest = all("karst_spires").iter().map(|s| s.min).min().unwrap_or(99);
        assert!(deepest <= 45 && wet("karst_spires") > 0.003, "karst deepest {deepest}\n{rep}");
        // the fjords: mountains with bare rock and snow, and the sea (8 %) in the inlets
        assert!(s.cols > 20_000 && s.mean > 80.0 && s.max > 110, "{rep}");
        assert!(share(&s, 1) > 0.02 && share(&s, 78) > 0.03 && s.wet as f64 > 0.03 * s.cols as f64, "{rep}");
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// population

fn count_blocks(world: &mut World, cx: i32, cz: i32, n: i32, y0: i32, y1: i32) -> BTreeMap<i32, usize> {
    let mut out = BTreeMap::new();
    for x in cx * 16..(cx + n) * 16 {
        for z in cz * 16..(cz + n) * 16 {
            for y in y0..y1 {
                let b = world.get_block(x, y, z);
                if b != 0 {
                    *out.entry(b).or_insert(0) += 1;
                }
            }
        }
    }
    out
}

fn populate(c: &GenConfig, seed: i64, bx: i64, bz: i64, tall: bool) -> World {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, !tall, Arc::new(c.clone()))));
    if tall {
        world.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    world.seed_unpinned(seed);
    let (ccx, ccz) = ((bx as i32).div_euclid(16), (bz as i32).div_euclid(16));
    for cx in ccx - 3..=ccx + 3 {
        for cz in ccz - 3..=ccz + 3 {
            world.load_chunk(cx, cz);
        }
    }
    world
}

/// Every new biome populates fully round a spot without a panic, and its decoration shows: the meadow has flowers, the highlands birches, the old
/// growth spruces and boulders, the bayou water plants.
#[test]
fn the_new_biomes_populate_and_their_decoration_shows() {
    big(|| {
        let c = cfg("more-biomes");
        let mut rep = String::new();
        let mut counts: BTreeMap<&str, BTreeMap<i32, usize>> = BTreeMap::new();
        for (name, clear) in BIOMES {
            let id = id_of(&c, name);
            let (seed, bx, bz) = spots(&c, id, &SEEDS, 1, clear)[0];
            let mut world = populate(&c, seed, bx, bz, false);
            let (ccx, ccz) = ((bx as i32).div_euclid(16), (bz as i32).div_euclid(16));
            let k = count_blocks(&mut world, ccx - 1, ccz - 1, 3, 40, 130);
            let get = |b: i32| k.get(&b).copied().unwrap_or(0);
            let _ = writeln!(rep, "{name}: seed {seed} at ({bx}, {bz}): logs {} leaves {} flowers {} grass {} mossy {} water {} cane {} lily {} ice {} snow {}", get(17), get(18), get(37) + get(38), get(31), get(48), get(9), get(83), get(111), get(79), get(78));
            counts.insert(name, k);
        }
        let get = |name: &str, b: i32| counts[name].get(&b).copied().unwrap_or(0);
        report_or(&rep);
        assert!(get("wildflower_meadow", 37) + get("wildflower_meadow", 38) > 20, "{rep}");
        assert!(get("birch_highlands", 17) > 100 && get("birch_highlands", 18) > 500, "{rep}");
        assert!(get("old_growth_taiga", 17) > 200 && get("old_growth_taiga", 48) > 20, "{rep}");
        assert!(get("karst_spires", 9) > 100, "{rep}");
        assert!(get("bayou", 17) + get("bayou", 106) > 0 || get("bayou", 83) + get("bayou", 111) > 0, "{rep}");
    });
}

/// A fjord region, and the whole of Wonders+ (all five regions' presets sit in one config), populate without a panic; Wonders+ (tall) in a tall world.
#[test]
fn fjordland_and_wonders_plus_populate() {
    big(|| {
        let mut rep = String::new();
        let f = cfg("fjordland");
        let (seed, (x, z)) = fjord_spot(&f);
        let w = populate(&f, seed, x, z, false);
        drop(w);
        let _ = writeln!(rep, "fjordland: seed {seed} at ({x}, {z}) populated");
        for (id, tall) in [("wonders-plus", false), ("wonders-plus-tall", true)] {
            let c = cfg(id);
            let d = c.layers.regions.iter().position(|r| r.name == "Fjordland").unwrap();
            let (seed, (x, z)) = (0..400i64).find_map(|s| survey_regions(&c.layers, s, -8192.0, -8192.0, 16384.0).get(d).and_then(|r| r.nearest_to_origin).map(|p| (s, p))).expect("a fjord region");
            let w = populate(&c, seed, x, z, tall);
            drop(w);
            let m = id_of(&c, "wildflower_meadow");
            let (s2, mx, mz) = spots(&c, m, &SEEDS, 1, 3)[0];
            let w = populate(&c, s2, mx, mz, tall);
            drop(w);
            let _ = writeln!(rep, "{id}: fjord seed {seed} at ({x}, {z}), meadow seed {s2} at ({mx}, {mz}) populated");
        }
        report_or(&rep);
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// purity

#[test]
fn chunks_do_not_depend_on_the_window_or_the_order() {
    big(|| {
        let c = cfg("more-biomes");
        let mut rep = String::new();
        for (name, clear) in [("karst_spires", 10), ("glacier_coast", 0), ("bayou", 10), ("tidal_shoals", 0)] {
            let (seed, bx, bz) = spots(&c, id_of(&c, name), &SEEDS, 1, clear)[0];
            let (ccx, ccz) = ((bx / 16) as i32, (bz / 16) as i32);
            let probe: Vec<(i32, i32)> = vec![(ccx, ccz), (ccx + 1, ccz), (ccx, ccz - 2), (ccx - 7, ccz + 3), (ccx + 19, ccz - 11)];
            let mut fresh = Vec::new();
            for &(cx, cz) in &probe {
                let raw = generator(&c, seed).generate(cx, cz);
                fresh.push((raw.blocks, raw.biomes, raw.meta));
            }
            let mut g = generator(&c, seed);
            for k in 0..40 {
                g.generate(ccx - 20 + k, ccz + (k % 7) - 3);
            }
            for (i, &(cx, cz)) in probe.iter().enumerate().rev() {
                let raw = g.generate(cx, cz);
                assert!(raw.blocks == fresh[i].0 && raw.biomes == fresh[i].1 && raw.meta == fresh[i].2, "{name}: chunk ({cx}, {cz}) differs by the order it was made in");
            }
            let _ = writeln!(rep, "{name}: {} chunks identical in any order", probe.len());
        }
        report_or(&rep);
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the cave presets

fn carved(c: &GenConfig, seed: i64, from: (i32, i32), n: i32) -> (BTreeMap<u8, usize>, Vec<RawChunk>) {
    let mut g = generator(c, seed);
    let mut chunks = Vec::new();
    for cz in from.1..from.1 + n {
        for cx in from.0..from.0 + n {
            chunks.push(g.generate(cx, cz));
        }
    }
    let mut hist: BTreeMap<u8, usize> = BTreeMap::new();
    for raw in &chunks {
        let h = raw.blocks.len() / 256;
        for col in raw.blocks.chunks(h) {
            for &b in &col[8..100.min(h)] {
                *hist.entry(b).or_insert(0) += 1;
            }
        }
    }
    (hist, chunks)
}

#[test]
fn the_cave_presets_carve_what_they_say() {
    big(|| {
        let mut rep = String::new();
        let seed = 77;
        let vanilla = cfg("vanilla");
        let (v, _) = carved(&vanilla, seed, (-8, -8), 16);
        let get = |h: &BTreeMap<u8, usize>, b: u8| h.get(&b).copied().unwrap_or(0);
        let _ = writeln!(rep, "vanilla: air {} water {} lava {} gravel {} grass {} mossy {} clay {} mushrooms {}", get(&v, 0), get(&v, 9), get(&v, 10) + get(&v, 11), get(&v, 13), get(&v, 2), get(&v, 48), get(&v, 82), get(&v, 39));
        let mut res = BTreeMap::new();
        for id in ["lush-grottos", "lava-tubes", "echoing-chasms"] {
            let c = cfg(id);
            let (h, chunks) = carved(&c, seed, (-8, -8), 16);
            // columns that are open from y 30 to y 90 in a row: a chasm
            let slots = chunks.iter().map(|raw| raw.blocks.chunks(raw.blocks.len() / 256).filter(|col| col[30..90].iter().all(|&b| b == 0)).count()).sum::<usize>();
            let _ = writeln!(rep, "{id}: air {} (+{}) water {} lava {} gravel {} grass {} mossy {} clay {} mushrooms {}; open columns y 30-90: {slots}", get(&h, 0), get(&h, 0) as i64 - get(&v, 0) as i64, get(&h, 9), get(&h, 10) + get(&h, 11), get(&h, 13), get(&h, 2), get(&h, 48), get(&h, 82), get(&h, 39));
            res.insert(id, (h, slots));
        }
        report_or(&rep);
        let (lush, _) = &res["lush-grottos"];
        assert!(get(lush, 0) > get(&v, 0), "{rep}");
        assert!(get(lush, 48) > get(&v, 48) + 50 && get(lush, 2) > get(&v, 2) + 50, "{rep}");
        let (tubes, _) = &res["lava-tubes"];
        assert!(get(tubes, 0) > get(&v, 0) + 50_000 && get(tubes, 13) > get(&v, 13) + 5000, "{rep}");
        assert!(get(tubes, 10) + get(tubes, 11) > get(&v, 10) + get(&v, 11) + 5000, "lava pools: {rep}");
        let (chasm, slots) = &res["echoing-chasms"];
        assert!(*slots > 0, "no chasm in 256 chunks\n{rep}");
        let _ = chasm;
    });
}
