//! WG-PRESETS-A (world gen presets 2, slice 12): the place presets generate what the plan says. Chalk Coasts, Grand Range, Volcanoes, Frontier and
//! Beta Lands, each alone, and Wonders with all of them. The regions are rare; the tests find them with the generator's own placement and look at
//! the chunks round their centres.
//!
//! `PRESETS_A_REPORT=1` makes every test stop with its numbers (and small ASCII maps) as the failure message: how the presets were tuned.
#![allow(clippy::disallowed_methods)] // a test checking against the platform's math; worldgen itself uses mc_jvm::det_math

use mc_core::biome_layer::{Layer, WorldGeneratorType};
use mc_core::overworld::{survey_regions, OverworldGenerator, RawChunk};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{preset, GenConfig, WorldBounds};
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
    if std::env::var_os("PRESETS_A_REPORT").is_some() {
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

fn block_at(raw: &RawChunk, x: usize, z: usize, y: i32) -> u8 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h + y as usize]
}

fn meta_at(raw: &RawChunk, x: usize, z: usize, y: i32) -> u8 {
    let h = raw.blocks.len() / 256;
    let i = (x * 16 + z) * h + y as usize;
    raw.meta.as_ref().map_or(0, |m| (m[i / 2] >> ((i & 1) * 4)) & 15)
}

/// The region of definition `def` nearest the origin for a seed (searching 16 km round it): its centre.
fn nearest(c: &GenConfig, seed: i64, def: usize) -> Option<(i64, i64)> {
    survey_regions(&c.layers, seed, -8192.0, -8192.0, 16384.0).get(def).and_then(|s| s.nearest_to_origin)
}

fn within_8_km(p: (i64, i64)) -> bool {
    p.0 * p.0 + p.1 * p.1 <= 8000 * 8000
}

/// The first seed from `from` whose region `def` lies within 8 km of the origin.
fn seed_with_region(c: &GenConfig, def: usize, from: i64) -> (i64, (i64, i64)) {
    for seed in from..from + 400 {
        if let Some(p) = nearest(c, seed, def).filter(|&p| within_8_km(p)) {
            return (seed, p);
        }
    }
    panic!("no seed in {from}..{} has region {def} within 8 km", from + 400);
}

/// Among the first ten seeds whose region `def` lies within 8 km of the origin, the one with the most land round the region that has every biome of
/// `need` (so the maps show the whole region and not a headland).
fn seed_with_landed_region(c: &GenConfig, def: usize, need: &[i32]) -> (i64, (i64, i64)) {
    let mut best: Option<(usize, i64, (i64, i64))> = None;
    let mut from = 0;
    for _ in 0..10 {
        let (seed, p) = seed_with_region(c, def, from);
        from = seed + 1;
        let (mut mixer, _) = Layer::init_config(seed, &c.layers);
        let ids = mixer.get_area((p.0 / 4) as i32 - 350, (p.1 / 4) as i32 - 350, 700, 700);
        let land = ids.iter().filter(|&&i| !matches!(i, 0 | 10 | 24)).count();
        // (every biome of the region has its share, 200 cells at least)
        let all = need.iter().all(|&b| ids.iter().filter(|&&i| i == b).count() >= 200);
        if all && best.is_none_or(|b| land > b.0) {
            best = Some((land, seed, p));
        }
    }
    let (_, seed, p) = best.expect("a region");
    (seed, p)
}

/// One sample of a coarse map: the middle column of a chunk.
#[derive(Clone, Copy, Debug)]
struct Sample {
    biome: u8,
    y: i32,
    top: u8,
}

/// A square of chunk samples round `(cx, cz)` (blocks), every `step` chunks, `n` x `n` of them. Row `j` is z, column `i` is x.
fn grid(g: &mut OverworldGenerator, cx: i64, cz: i64, n: i32, step: i32) -> Vec<Sample> {
    let (c0x, c0z) = ((cx / 16) as i32 - n / 2 * step, (cz / 16) as i32 - n / 2 * step);
    let mut out = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let raw = g.generate(c0x + i * step, c0z + j * step);
            let y = surface_y(&raw, 8, 8);
            out.push(Sample { biome: raw.biomes[8 | 8 << 4], y, top: block_at(&raw, 8, 8, y) });
        }
    }
    out
}

fn biome_char(c: &GenConfig, id: u8) -> char {
    match id {
        0 | 10 | 24 => '~',
        7 | 11 => 'r',
        16 => 'b',
        1 => '.',
        4 | 18 => 't',
        3 | 20 => 'h',
        2 | 17 => 'd',
        i if i >= 40 && c.band_biomes.iter().any(|b| b.id == i32::from(i)) => char::from(b'A' + (i - 40) % 26),
        _ => '+',
    }
}

fn maps(c: &GenConfig, s: &[Sample], n: i32) -> String {
    let mut out = String::new();
    for j in 0..n {
        let b: String = (0..n).map(|i| biome_char(c, s[(i + j * n) as usize].biome)).collect();
        let h: String = (0..n).map(|i| char::from_digit((s[(i + j * n) as usize].y / 16).clamp(0, 35) as u32, 36).unwrap()).collect();
        let _ = writeln!(out, "{b}   {h}");
    }
    out
}

/// With `PRESETS_A_PPM_DIR` set, writes the map as a picture (8 pixels a sample): the colour is the top block, shaded by the height. How the
/// presets were looked at.
fn picture(name: &str, s: &[Sample], n: i32) {
    let Some(dir) = std::env::var_os("PRESETS_A_PPM_DIR") else { return };
    let (lo, hi) = (s.iter().map(|p| p.y).min().unwrap_or(0), s.iter().map(|p| p.y).max().unwrap_or(1).max(1));
    let colour = |p: &Sample| -> [f32; 3] {
        if matches!(p.biome, 0 | 10 | 24 | 7 | 11) {
            return [0.10, 0.28, 0.62];
        }
        let base = match p.top {
            8 | 9 => [0.12, 0.30, 0.65],
            10 | 11 => [0.95, 0.45, 0.05],
            1 => [0.5, 0.5, 0.5],
            2 => [0.30, 0.62, 0.22],
            3 => [0.45, 0.32, 0.20],
            12 => [0.85, 0.80, 0.55],
            13 => [0.55, 0.52, 0.50],
            78 | 80 => [0.97, 0.97, 1.0],
            79 => [0.55, 0.80, 0.95],
            172 => [0.62, 0.35, 0.25],
            159 => [0.90, 0.88, 0.82],
            _ => [0.3, 0.3, 0.3],
        };
        let shade = 0.65 + 0.5 * ((p.y - lo) as f32 / (hi - lo).max(1) as f32);
        [base[0] * shade, base[1] * shade, base[2] * shade]
    };
    let w = (n * 8) as usize;
    let mut out = format!("P6
{w} {w}
255
").into_bytes();
    for py in 0..w {
        for px in 0..w {
            let p = &s[(px / 8) + (py / 8) * n as usize];
            for ch in colour(p) {
                out.push((ch.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    std::fs::create_dir_all(&dir).expect("the picture folder");
    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), out).expect("the picture");
}

fn legend(c: &GenConfig) -> String {
    c.band_biomes.iter().map(|b| format!("{}={}", char::from(b'A' + (b.id - 40) as u8 % 26), b.name)).collect::<Vec<_>>().join(" ")
}

/// The biggest height step between neighbouring samples of a map (rows and columns) whose both ends lie below `below`, with the two biomes.
fn max_step(s: &[Sample], n: i32, below: i32) -> (i32, (u8, u8)) {
    let at = |i: i32, j: i32| s[(i + j * n) as usize];
    let mut m = (0, (0, 0));
    let mut put = |a: Sample, b: Sample| {
        if a.y < below && b.y < below && (a.y - b.y).abs() > m.0 {
            m = ((a.y - b.y).abs(), (a.biome, b.biome));
        }
    };
    for j in 0..n {
        for i in 0..n {
            if i + 1 < n {
                put(at(i + 1, j), at(i, j));
            }
            if j + 1 < n {
                put(at(i, j + 1), at(i, j));
            }
        }
    }
    m
}

// ---------------------------------------------------------------------------------------------------------------------------------
// rarity

const RATE_SEEDS: [i64; 3] = [101, 202, 303];

/// A 64 km square for three seeds (12 288 km2): the regions per 100 km2 that really appear (the land and climate tests included), in the range each
/// kind was tuned to: Grand Range, Volcano and Beta Lands about one per 70-110 km2, the Frontier about one per 40 km2. In Wonders the later kinds
/// keep 256 blocks clear of the earlier ones and so are a little rarer.
#[test]
fn every_region_appears_at_about_its_configured_rate() {
    let mut rep = String::new();
    // (preset, region, lowest, highest regions per 100 km2)
    let want: [(&str, &str, f64, f64); 8] = [
        ("grand-range", "Grand Range", 0.7, 1.6),
        ("volcanoes", "Volcano", 0.6, 1.4),
        ("frontier", "Frontier", 1.6, 3.5),
        ("beta-lands", "Beta Lands", 0.9, 1.9),
        ("wonders", "Grand Range", 0.7, 1.6),
        ("wonders", "Volcano", 0.3, 0.8),
        ("wonders", "Frontier", 0.5, 1.3),
        ("wonders", "Beta Lands", 0.4, 1.1),
    ];
    let mut bad = Vec::new();
    for (id, name, lo, hi) in want {
        let c = cfg(id);
        let d = c.layers.regions.iter().position(|r| r.name == name).unwrap();
        let count: usize = RATE_SEEDS.iter().map(|&seed| survey_regions(&c.layers, seed, -32000.0, -32000.0, 64000.0)[d].count).sum();
        let per_100 = count as f64 * 100.0 / (3.0 * 64.0 * 64.0);
        let _ = writeln!(rep, "{id}: {name}: {count} regions = {per_100:.2} per 100 km2 (wanted {lo}..{hi}; one per {:.0} km2)", 100.0 / per_100);
        if !(lo..=hi).contains(&per_100) {
            bad.push(format!("{id}/{name}: {per_100:.2} per 100 km2, wanted {lo}..{hi}"));
        }
    }
    report_or(&rep);
    assert!(bad.is_empty(), "{bad:?}\n{rep}");
}

/// Seeds whose region of each kind lies within 8 km of the origin (the Studio's "jump to nearest" finds it at once).
const PINNED: [(&str, i64); 4] = [("grand-range", 0), ("volcanoes", 1), ("frontier", 0), ("beta-lands", 0)];

#[test]
fn each_region_is_found_within_8_km_of_the_origin_for_the_pinned_seeds() {
    let mut rep = String::new();
    for (id, seed) in PINNED {
        let c = cfg(id);
        let p = nearest(&c, seed, 0).expect("a region");
        let _ = writeln!(rep, "{id}: seed {seed}: nearest at {p:?}");
        assert!(within_8_km(p), "{id} seed {seed}: the nearest region is at {p:?}");
    }
    // the frozen rows' seeds: at least one of them has each region within 8 km (so a fresh world of that seed shows one on a short walk)
    for (id, _) in PINNED {
        let c = cfg(id);
        let near: Vec<i64> = [12345i64, 7, 42].into_iter().filter(|&s| nearest(&c, s, 0).is_some_and(within_8_km)).collect();
        let _ = writeln!(rep, "{id}: of the frozen seeds {near:?} have it within 8 km");
        assert!(!near.is_empty(), "{id}: none of the frozen seeds has a region within 8 km\n{rep}");
    }
    report_or(&rep);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Chalk Coasts

fn cells(c: &GenConfig, seed: i64, half: i32) -> Vec<i32> {
    let (mut mixer, _) = Layer::init_config(seed, &c.layers);
    mixer.get_area(-half, -half, 2 * half, 2 * half)
}

/// Spots (seed, x, z) on chalk coasts: up to `per_seed` per seed, 600+ blocks apart. `id` is the chalk biome's id.
fn chalk_spots(c: &GenConfig, id: i32, seeds: &[i64], per_seed: usize) -> Vec<(i64, i64, i64)> {
    let mut spots: Vec<(i64, i64, i64)> = Vec::new();
    'seeds: for &seed in seeds {
        let half = 500;
        let w = (2 * half) as usize;
        let ids = cells(c, seed, half);
        for z in (8..w - 8).step_by(2) {
            for x in (8..w - 8).step_by(2) {
                if ids[x + z * w] == id {
                    let (bx, bz) = ((x as i64 - half as i64) * 4, (z as i64 - half as i64) * 4);
                    if spots.iter().all(|s| s.0 != seed || (s.1 - bx).abs() + (s.2 - bz).abs() > 600) {
                        spots.push((seed, bx, bz));
                        if spots.iter().filter(|s| s.0 == seed).count() >= per_seed {
                            continue 'seeds;
                        }
                    }
                }
            }
        }
    }
    spots
}

#[test]
fn chalk_coasts_replace_some_temperate_beaches_with_cliffs() {
    big(|| {
        let mut rep = String::new();
        // alone, and in Wonders (where the chalk biome has another id)
        for (preset_id, chalk) in [("chalk-coasts", 40), ("wonders", 51)] {
            let c = cfg(preset_id);
            let (mut chalk_total, mut beach_total, mut bad_neighbour) = (0usize, 0usize, 0usize);
            for seed in [11i64, 12, 13, 14] {
                let half = 500;
                let w = (2 * half) as usize;
                let ids = cells(&c, seed, half);
                let ocean = |i: i32| i == 0 || i == 24;
                for z in 6..w - 6 {
                    for x in 6..w - 6 {
                        let id = ids[x + z * w];
                        if id == chalk || id == 16 {
                            let near = (-3i32..=3).any(|dz| (-3i32..=3).any(|dx| ocean(ids[(x as i32 + dx) as usize + (z as i32 + dz) as usize * w])));
                            if near {
                                if id == chalk {
                                    chalk_total += 1;
                                    // never next to desert (2, 17), jungle (21, 22), swamp (6) or snowy land (5, 12, 13, 19): within 2 cells (8 blocks)
                                    let wild = (-2i32..=2).any(|dz| (-2i32..=2).any(|dx| matches!(ids[(x as i32 + dx) as usize + (z as i32 + dz) as usize * w], 2 | 17 | 21 | 22 | 6 | 12 | 13 | 5 | 19)));
                                    bad_neighbour += usize::from(wild);
                                } else {
                                    beach_total += 1;
                                }
                            }
                        }
                    }
                }
            }
            let share = chalk_total as f64 / (chalk_total + beach_total).max(1) as f64;
            let _ = writeln!(rep, "{preset_id}: coast cells chalk {chalk_total}, beach {beach_total} (share {share:.2}); chalk cells with a desert, jungle, swamp or snowy cell within 2 cells: {bad_neighbour}");
            report_or(&rep);
            assert!(chalk_total > 2000, "{rep}");
            assert!((0.1..0.5).contains(&share), "{preset_id}: the chalk share of the coast is {share:.2}\n{rep}");
            // (a beach cell turns to chalk only with temperate land behind it; the strip itself may still touch a biome border now and then)
            assert!((bad_neighbour as f64) < 0.08 * chalk_total as f64, "{preset_id}: {bad_neighbour} of {chalk_total} chalk cells lie next to desert, jungle, swamp or snow\n{rep}");
        }
    });
}

/// Windows of 13 x 13 chunks round chalk coast cells: the cliff, its faces, the stacks in the water.
#[test]
fn the_chalk_cliff_stands_over_the_sea_with_white_faces_and_stacks_in_the_water() {
    big(|| {
        let c = cfg("chalk-coasts");
        let mut rep = String::new();
        let spots = chalk_spots(&c, 40, &[11, 12, 13, 14, 15, 16], 2);
        let (mut faces, mut flint, mut stacks, mut tops, mut maxy, mut chalk_cols, mut platform) = (0usize, 0usize, 0usize, 0usize, 0i32, 0usize, 0usize);
        let mut hist = [0usize; 12];
        let mut foot_gravel = 0usize;
        for &(seed, bx, bz) in &spots {
            let mut g = generator(&c, seed);
            let (c0x, c0z) = ((bx / 16) as i32 - 6, (bz / 16) as i32 - 6);
            let (mut f, mut s, mut ch, mut mx) = (0usize, 0usize, 0usize, 0i32);
            for cz in c0z..c0z + 13 {
                for cx in c0x..c0x + 13 {
                    let raw = g.generate(cx, cz);
                    for x in 0..16 {
                        for z in 0..16 {
                            let y = surface_y(&raw, x, z);
                            let ocean = matches!(raw.biomes[x | z << 4], 0 | 10 | 24);
                            if raw.biomes[x | z << 4] == 40 {
                                chalk_cols += 1;
                                ch += 1;
                                mx = mx.max(y);
                                hist[((y - 56).max(0) / 8).min(11) as usize] += 1;
                                match block_at(&raw, x, z, y) {
                                    159 => tops += 1,
                                    13 if y <= 65 => foot_gravel += 1,
                                    1 if y < 63 => platform += 1,
                                    _ => {}
                                }
                            }
                            if ocean && y >= 66 {
                                s += 1;
                            }
                            for yy in 58..120 {
                                if block_at(&raw, x, z, yy) == 159 {
                                    f += 1;
                                    if meta_at(&raw, x, z, yy) == 8 {
                                        flint += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let _ = writeln!(rep, "seed {seed} at ({bx}, {bz}): chalk columns {ch}, highest {mx}, white blocks {f}, stack columns {s}");
            faces += f;
            stacks += s;
            maxy = maxy.max(mx);
        }
        let _ = writeln!(rep, "heights of chalk columns by 8 from y 56: {hist:?}; chalk face tops {tops} of {chalk_cols}; flint blocks {flint}; shingle tops {foot_gravel}; wave-cut platform tops {platform}");
        report_or(&rep);
        assert!(chalk_cols > 40_000, "{rep}");
        // "not too big": the cliff tops lie 10 to 35 blocks over the sea (63); most of the chalk columns are below 90
        assert!((75..=125).contains(&maxy), "the highest cliff reaches y {maxy}\n{rep}");
        let low: usize = hist[..5].iter().sum();
        assert!(low as f64 > 0.9 * chalk_cols as f64, "the cliffs are too tall: {hist:?}\n{rep}");
        assert!(faces > 500_000 && flint > 50_000, "{rep}");
        assert!(tops > 1000 && foot_gravel > 100, "{rep}");
        assert!(stacks > 500, "{} sea stack columns in {} windows\n{rep}", stacks, spots.len());
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Grand Range

#[test]
fn the_grand_range_climbs_gradually_to_snow_and_ice_over_a_calm_valley() {
    big(|| {
        let mut rep = String::new();
        // (preset, summit range, the lower flank's limit y, its steepest 64-block step, the steepest step anywhere)
        for (id, summit, flank, flank_max, any_max) in [("grand-range", (215, 256), 140, 75, 130), ("grand-range-tall", (350, 450), 230, 160, 260)] {
            let c = cfg(id);
            let (seed, (x, z)) = seed_with_landed_region(&c, 0, &[40, 42, 43]);
            let mut g = generator(&c, seed);
            let n = 49;
            let s = grid(&mut g, x, z, n, 4);
            let max = s.iter().map(|p| p.y).max().unwrap();
            let count = |f: &dyn Fn(&Sample) -> bool| s.iter().filter(|p| f(p)).count();
            let (peaks, valley, foot) = (count(&|p| p.biome == 40), count(&|p| p.biome == 43), count(&|p| p.biome == 42));
            let (snow, ice, grass_top) = (count(&|p| p.top == 80 || p.top == 78), count(&|p| p.top == 79), count(&|p| p.top == 2));
            let (step, step_at) = max_step(&s, n, 10_000);
            let (foot_step, foot_at) = max_step(&s, n, flank);
            let mut valley_ys: Vec<i32> = s.iter().filter(|p| p.biome == 43).map(|p| p.y).collect();
            valley_ys.sort_unstable();
            let median = valley_ys.get(valley_ys.len() / 2).copied().unwrap_or(0);
            picture(id, &s, n);
            let _ = write!(rep, "{id} seed {seed} centre ({x}, {z}); {}\n{}", legend(&c), maps(&c, &s, n));
            let _ = writeln!(rep, "max y {max}; peak samples {peaks}, valley {valley}, foothills {foot}; snow tops {snow}, ice tops {ice}, grass tops {grass_top}; steepest step {step} between biomes {step_at:?} (below y {flank}: {foot_step} between {foot_at:?}); valley median y {median}");
            report_or(&rep);
            assert!(peaks > 30 && valley > 10 && foot > 30, "{rep}");
            assert!((summit.0..=summit.1).contains(&max), "{id}: the summit is y {max}\n{rep}");
            assert!(snow > 0 && ice > 0, "{id}: snow {snow} ice {ice}\n{rep}");
            assert!(foot_step <= flank_max, "{id}: the foot rises {foot_step} blocks between samples 64 blocks apart (a wall)\n{rep}");
            assert!(step <= any_max, "{id}: a step of {step} blocks between samples 64 blocks apart\n{rep}");
            assert!((58..=76).contains(&median), "{id}: the calm valley lies at y {median}\n{rep}");
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Volcanoes

#[test]
fn a_volcano_stands_in_fertile_land_with_a_hollow_cone() {
    big(|| {
        let mut rep = String::new();
        for (id, rim_range) in [("volcanoes", (170, 256)), ("volcanoes-tall", (280, 400))] {
            let c = cfg(id);
            let (seed, (x, z)) = seed_with_landed_region(&c, 0, &[40, 41]);
            let mut g = generator(&c, seed);
            let n = 49;
            let s = grid(&mut g, x, z, n, 3);
            picture(id, &s, n);
            let _ = write!(rep, "{id} seed {seed} centre ({x}, {z}); {}\n{}", legend(&c), maps(&c, &s, n));
            // the rim: the highest surface on a ring round the centre
            let mut rim = 0;
            let mut cone_tops: BTreeMap<u8, usize> = BTreeMap::new();
            let mut lava_spots: Vec<(i32, i32, i32)> = Vec::new();
            let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
            for cz in ccz - 14..=ccz + 14 {
                for cx in ccx - 14..=ccx + 14 {
                    let raw = g.generate(cx, cz);
                    for lx in 0..16 {
                        for lz in 0..16 {
                            let (dx, dz) = (f64::from(cx * 16 + lx as i32) - x as f64, f64::from(cz * 16 + lz as i32) - z as f64);
                            let r = dx.hypot(dz);
                            let y = surface_y(&raw, lx, lz);
                            if (20.0..40.0).contains(&r) {
                                rim = rim.max(y);
                            }
                            // (the crater and its shaft are not the outside of the cone)
                            if r > 45.0 && raw.biomes[lx | lz << 4] == 40 {
                                let top = block_at(&raw, lx, lz, y);
                                *cone_tops.entry(top).or_insert(0) += 1;
                                if top == 10 && lava_spots.len() < 8 {
                                    lava_spots.push((dx as i32, dz as i32, y));
                                }
                            }
                        }
                    }
                }
            }
            // the axis: air from over the lava to the sky, lava only deep
            let raw = g.generate(ccx, ccz);
            let (lx, lz) = ((x as i32).rem_euclid(16) as usize, (z as i32).rem_euclid(16) as usize);
            let top = surface_y(&raw, lx, lz);
            let h = raw.blocks.len() / 256;
            let lava: Vec<usize> = (0..h).filter(|&y| matches!(block_at(&raw, lx, lz, y as i32), 10 | 11)).collect();
            let _ = writeln!(rep, "rim y {rim}; tops on the cone {cone_tops:?} (lava at {lava_spots:?}); axis: surface y {top}, lava rows {:?}..{:?}", lava.first(), lava.last());
            report_or(&rep);
            assert!((rim_range.0..=rim_range.1).contains(&rim), "{id}: the crater rim is at y {rim}\n{rep}");
            assert!(top < 40, "{id}: the shaft is closed, surface y {top} on the axis\n{rep}");
            assert!(lava.first().is_some_and(|&y| y >= 18) && lava.last().is_some_and(|&y| y <= 30), "{id}: lava rows {:?}..{:?}\n{rep}", lava.first(), lava.last());
            // nothing special on the cone's surface: stone, gravel patches, grass and dirt lower down
            let total: usize = cone_tops.values().sum();
            assert!(cone_tops.iter().all(|(b, n)| matches!(b, 1 | 2 | 3 | 13) || (*b == 10 && *n * 1000 < total)), "{id}: tops on the cone {cone_tops:?}\n{rep}");
            assert!(cone_tops.get(&1).copied().unwrap_or(0) > 300 && cone_tops.get(&2).copied().unwrap_or(0) > 300, "{id}: tops on the cone {cone_tops:?}\n{rep}");
        }
    });
}

/// Population of the chunks round a volcano's crater: grass, flowers, mushrooms and small trees live on the ledges inside the hollow, and the ring
/// round the foot is lush.
#[test]
fn the_hollow_has_ledges_of_life_and_the_ring_round_the_foot_is_lush() {
    big(|| {
        let c = cfg("volcanoes");
        let (seed, (x, z)) = seed_with_region(&c, 0, 0);
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(c.clone()))));
        world.seed_unpinned(seed);
        let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
        for cx in ccx - 5..=ccx + 5 {
            for cz in ccz - 5..=ccz + 5 {
                world.load_chunk(cx, cz);
            }
        }
        // (four patches of the ring round the foot)
        for (px, pz) in [(20, 0), (-20, 0), (0, 20), (0, -20)] {
            for cx in ccx + px - 2..=ccx + px + 2 {
                for cz in ccz + pz - 2..=ccz + pz + 2 {
                    world.load_chunk(cx, cz);
                }
            }
        }
        let (x, z) = (x as i32, z as i32);
        let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
        let mut lowest_life = i32::MAX;
        let mut fire = 0;
        for dx in -60..=60 {
            for dz in -60..=60 {
                if dx * dx + dz * dz > 60 * 60 {
                    continue;
                }
                for y in 30..120 {
                    let b = world.get_block(x + dx, y, z + dz);
                    if matches!(b, 2 | 17 | 18 | 31 | 37 | 38 | 39 | 40) && world.get_block(x + dx, y + 1, z + dz) != 1 {
                        *counts.entry(b).or_insert(0) += 1;
                        lowest_life = lowest_life.min(y);
                    }
                    if b == 51 {
                        fire += 1;
                    }
                }
            }
        }
        // the ring: the share of grass-top columns that carry a plant or a tree in the lowlands ring round the foot
        let mut ring = (0usize, 0usize);
        for dx in (-400..=400).step_by(2) {
            for dz in (-400..=400).step_by(2) {
                let r2 = dx * dx + dz * dz;
                let patch = [(320, 0), (-320, 0), (0, 320), (0, -320)].iter().any(|&(px, pz): &(i32, i32)| (dx - px).abs() <= 32 && (dz - pz).abs() <= 32);
                if !(250 * 250..400 * 400).contains(&r2) || !patch {
                    continue;
                }
                let top = world.get_height(x + dx, z + dz) - 1;
                if world.get_block(x + dx, top, z + dz) == 2 {
                    ring.0 += 1;
                    if world.get_block(x + dx, top + 1, z + dz) != 0 {
                        ring.1 += 1;
                    }
                }
            }
        }
        let rep = format!("hollow life {counts:?}, lowest at y {lowest_life}, fire {fire}; ring grass tops {} with a plant {}", ring.0, ring.1);
        report_or(&rep);
        let n = |b: i32| counts.get(&b).copied().unwrap_or(0);
        assert!(n(2) > 500, "ledge grass: {rep}");
        assert!(n(31) > 50 && n(37) + n(38) > 5 && n(39) + n(40) > 20, "plants on the ledges: {rep}");
        assert!(n(17) > 0 && n(18) > 0, "a small tree on a ledge: {rep}");
        assert!(fire == 0, "fire near the lava: {rep}");
        assert!(ring.0 > 1000 && ring.1 as f64 > 0.4 * ring.0 as f64, "the fertile ring: {rep}");
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Frontier

#[test]
fn the_frontier_has_banded_mesas_buttes_valleys_and_hills() {
    big(|| {
        let c = cfg("frontier");
        let (seed, (x, z)) = seed_with_landed_region(&c, 0, &[40, 41, 42, 43]);
        let mut g = generator(&c, seed);
        let n = 61;
        let s = grid(&mut g, x, z, n, 3);
        picture("frontier", &s, n);
        let mut rep = format!("frontier seed {seed} centre ({x}, {z}); {}\n{}", legend(&c), maps(&c, &s, n));
        let mut tops: BTreeMap<u8, usize> = BTreeMap::new();
        for p in &s {
            *tops.entry(p.top).or_insert(0) += 1;
        }
        let mut by_biome: BTreeMap<u8, (usize, i32, i32)> = BTreeMap::new();
        for p in &s {
            let e = by_biome.entry(p.biome).or_insert((0, i32::MAX, 0));
            e.0 += 1;
            e.1 = e.1.min(p.y);
            e.2 = e.2.max(p.y);
        }
        let _ = writeln!(rep, "top blocks {tops:?}\nbiome (count, min y, max y): {by_biome:?}");
        // a window of chunks round the centre: banded blocks (172 / 159) and their metas
        let mut bands: BTreeMap<(u8, u8), usize> = BTreeMap::new();
        let mut butte_cols = 0;
        // 5 x 5 chunks round up to four samples of the highlands and four of the buttes, spread over the map
        let pick = |id: u8| -> Vec<(i32, i32)> {
            let all: Vec<(i32, i32)> = (0..n).flat_map(|j| (0..n).map(move |i| (i, j))).filter(|&(i, j)| s[(i + j * n) as usize].biome == id).collect();
            (0..4).filter_map(|k| all.get(k * all.len() / 4 + all.len() / 8).copied()).collect()
        };
        let (c0x, c0z) = ((x / 16) as i32 - n / 2 * 3, (z / 16) as i32 - n / 2 * 3);
        let mut windows: Vec<(i32, i32)> = pick(40).into_iter().chain(pick(41)).map(|(i, j)| (c0x + i * 3, c0z + j * 3)).collect();
        windows.dedup();
        for (wx, wz) in windows {
            for cz in wz - 2..=wz + 2 {
                for cx in wx - 2..=wx + 2 {
                let raw = g.generate(cx, cz);
                for lx in 0..16 {
                    for lz in 0..16 {
                        let y = surface_y(&raw, lx, lz);
                        for yy in 60..y {
                            let b = block_at(&raw, lx, lz, yy);
                            if b == 159 || b == 172 {
                                *bands.entry((b, meta_at(&raw, lx, lz, yy))).or_insert(0usize) += 1;
                            }
                        }
                        if raw.biomes[lx | lz << 4] == 41 && y >= 85 {
                            butte_cols += 1;
                        }
                    }
                }
            }
            }
        }
        let _ = writeln!(rep, "banded blocks (id, meta): {bands:?}; butte columns over y 85: {butte_cols}");
        report_or(&rep);
        let in_biome = |id: u8| by_biome.get(&id).copied().unwrap_or((0, 0, 0));
        // hardened clay tops, stained clay bands of several colours, buttes standing over the flats
        assert!(bands.contains_key(&(172, 0)), "{rep}");
        assert!(bands.keys().filter(|k| k.0 == 159).count() >= 4, "{rep}");
        assert!(bands.values().sum::<usize>() > 20_000, "{rep}");
        assert!(butte_cols > 200, "{rep}");
        // the highlands are a tableland: the tops at about 110-125; the valleys low and the hills in between
        let (m, v, h) = (in_biome(40), in_biome(42), in_biome(43));
        assert!(m.0 > 100 && v.0 > 100 && h.0 > 30, "{rep}");
        assert!(m.2 >= 105 && m.2 <= 140, "{rep}");
        assert!(v.2 <= 90, "{rep}");
        assert!(tops.get(&172).copied().unwrap_or(0) > 100, "{rep}");
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Beta Lands

#[test]
fn beta_lands_is_a_region_of_beta_biomes() {
    big(|| {
        let c = cfg("beta-lands");
        let (seed, (x, z)) = seed_with_region(&c, 0, 0);
        let mut g = generator(&c, seed);
        let (ccx, ccz) = ((x / 16) as i32, (z / 16) as i32);
        let mut hist: BTreeMap<u8, usize> = BTreeMap::new();
        for cz in ccz - 6..ccz + 6 {
            for cx in ccx - 6..ccx + 6 {
                let raw = g.generate(cx, cz);
                for b in raw.biomes {
                    *hist.entry(b).or_insert(0) += 1;
                }
            }
        }
        let rep = format!("beta lands seed {seed} centre ({x}, {z}): column biomes {hist:?}");
        report_or(&rep);
        let beta: usize = hist.iter().filter(|(b, _)| (40..=50).contains(*b)).map(|(_, n)| *n).sum();
        let total: usize = hist.values().sum();
        assert!(beta as f64 > 0.9 * total as f64, "{rep}");
        assert!(hist.keys().filter(|b| (40..=50).contains(*b)).count() >= 2, "{rep}");
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// everything together

/// Every place preset populates fully (trees, plants, lakes, melons, the hollow's ledges) without a panic, round the centre of its region.
#[test]
fn every_place_preset_populates_round_its_region() {
    big(|| {
        let mut rep = String::new();
        for id in ["chalk-coasts", "grand-range", "volcanoes", "frontier", "beta-lands", "wonders"] {
            let c = cfg(id);
            let (seed, x, z) = if id == "chalk-coasts" {
                chalk_spots(&c, 40, &[11, 12, 13], 1)[0]
            } else {
                let (s, (x, z)) = seed_with_region(&c, 0, 0);
                (s, x, z)
            };
            let mut world = World::new(true);
            world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(c))));
            world.seed_unpinned(seed);
            let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
            for cx in ccx - 3..=ccx + 3 {
                for cz in ccz - 3..=ccz + 3 {
                    world.load_chunk(cx, cz);
                }
            }
            let _ = writeln!(rep, "{id}: seed {seed} at ({x}, {z}) populated");
        }
        report_or(&rep);
    });
}

/// The tall presets populate in a tall world (the high band, cells up to y 440) without a panic.
#[test]
fn the_tall_places_populate_in_a_tall_world() {
    big(|| {
        let mut rep = String::new();
        for id in ["grand-range-tall", "volcanoes-tall", "wonders-tall"] {
            let c = cfg(id);
            let (seed, (x, z)) = seed_with_region(&c, 0, 0);
            let mut world = World::new(true);
            world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(c))));
            world.set_bounds(WorldBounds::TALL);
            world.seed_unpinned(seed);
            let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
            for cx in ccx - 3..=ccx + 3 {
                for cz in ccz - 3..=ccz + 3 {
                    world.load_chunk(cx, cz);
                }
            }
            let top = (0..512).rev().find(|&y| world.get_block(x as i32, y, z as i32) != 0);
            let _ = writeln!(rep, "{id}: seed {seed} at ({x}, {z}) populated; highest block at the centre {top:?}");
            assert!(top.is_some(), "{rep}");
        }
        report_or(&rep);
    });
}

/// A chunk is the same whatever was generated before it: the new fields (regions, ocean distance, formations, strata, the plateau, the cavity) are
/// pure functions of the position.
#[test]
fn chunks_do_not_depend_on_the_window_or_the_order() {
    big(|| {
        let mut rep = String::new();
        for id in ["chalk-coasts", "grand-range", "volcanoes", "frontier", "beta-lands"] {
            let c = cfg(id);
            let (seed, x, z) = if id == "chalk-coasts" {
                chalk_spots(&c, 40, &[11, 12, 13], 1)[0]
            } else {
                let (s, (x, z)) = seed_with_region(&c, 0, 0);
                (s, x, z)
            };
            let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
            // chunks across the region: the centre, a ring of near ones, and a far one
            let probe: Vec<(i32, i32)> = vec![(ccx, ccz), (ccx + 1, ccz), (ccx, ccz - 2), (ccx - 7, ccz + 3), (ccx + 19, ccz - 11), (ccx - 30, ccz + 22)];
            let mut fresh = Vec::new();
            for &(cx, cz) in &probe {
                let mut g = generator(&c, seed);
                let raw = g.generate(cx, cz);
                fresh.push((raw.blocks, raw.biomes, raw.meta));
            }
            // one generator, the same chunks in reverse order after a long walk
            let mut g = generator(&c, seed);
            for k in 0..40 {
                g.generate(ccx - 20 + k, ccz + (k % 7) - 3);
            }
            for (i, &(cx, cz)) in probe.iter().enumerate().rev() {
                let raw = g.generate(cx, cz);
                assert!(raw.blocks == fresh[i].0 && raw.biomes == fresh[i].1 && raw.meta == fresh[i].2, "{id}: chunk ({cx}, {cz}) differs by the order it was made in");
            }
            let _ = writeln!(rep, "{id}: {} chunks identical in any order", probe.len());
        }
        report_or(&rep);
    });
}
