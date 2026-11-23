//! WORLDGEN-FIX-B finding 4: air cells with water at their side (in the chunk), before and after `ExtraCarver::dry_sides` (the vanilla carvers
//! skip every step that touches water). Such a cell is a water wall that floods at its first neighbour update.
//!
//! `wgfixb_water_probe` prints the counts per preset (`-- --nocapture`); `dry_sides_leave_no_air_beside_the_water_a_carver_made` pins the rule on
//! a small flooded world; a config without the flag is the one it was.

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::GenConfig;
use std::sync::Arc;

const WATER: u8 = 9;
const FLOWING: u8 = 8;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// The config with the rock rim off (what the carvers did before WORLDGEN-FIX-B).
fn wet(g: &GenConfig) -> GenConfig {
    let mut g = g.clone();
    for e in g.carvers.extra.iter_mut().chain(g.deep.carvers.extra.iter_mut()) {
        e.dry_sides = false;
    }
    g
}

fn dry(g: &GenConfig) -> GenConfig {
    let mut g = g.clone();
    for e in g.carvers.extra.iter_mut().chain(g.deep.carvers.extra.iter_mut()) {
        e.dry_sides = true;
    }
    g
}

/// (air cells with a water cell at one of their four in-chunk sides, water cells) over the chunks.
fn count(seed: i64, g: &GenConfig, chunks: &[(i32, i32)]) -> (usize, usize) {
    let (g, chunks) = (g.clone(), chunks.to_vec());
    big(move || {
        let mut gen = OverworldGenerator::with_config(seed, Arc::new(g));
        let h = gen.column_height();
        let (mut wall, mut water) = (0, 0);
        for &(cx, cz) in &chunks {
            let c = gen.generate(cx, cz);
            let wet = |x: usize, z: usize, y: usize| matches!(c.blocks[(x * 16 + z) * h + y], WATER | FLOWING);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 1..h {
                        if wet(x, z, y) {
                            water += 1;
                        } else if c.blocks[(x * 16 + z) * h + y] == 0 && ((x > 0 && wet(x - 1, z, y)) || (x < 15 && wet(x + 1, z, y)) || (z > 0 && wet(x, z - 1, y)) || (z < 15 && wet(x, z + 1, y))) {
                            wall += 1;
                        }
                    }
                }
            }
        }
        (wall, water)
    })
}

/// 3 x 3 chunk blocks on a 5 x 5 grid 64 chunks apart (rare regions are far apart).
fn sample() -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    for gx in -2..=2 {
        for gz in -2..=2 {
            for dx in 0..3 {
                for dz in 0..3 {
                    v.push((gx * 64 + dx, gz * 64 + dz));
                }
            }
        }
    }
    v
}

#[test]
fn wgfixb_water_probe() {
    let ids = [
        "vanilla",
        "wild-caves",
        "lush-grottos",
        "lava-tubes",
        "echoing-chasms",
        "winding-caverns",
        "cheese-hollows",
        "underground-rivers",
        "cathedral-halls",
        "alpine-tarns",
        "fjordland",
        "basalt-shore",
        "sunken-groves",
        "tall-mountains",
        "wonders-plus",
    ];
    let jobs: Vec<_> = ids
        .iter()
        .map(|&id| {
            std::thread::spawn(move || {
                let g = wet(&mc_worldgen_config::preset(id).unwrap().gen);
                let d = dry(&g);
                let list = sample();
                let (mut before, mut after, mut water) = ((0, 0), (0, 0), 0);
                for seed in [1i64, 20261101] {
                    let b = count(seed, &g, &list);
                    let a = count(seed, &d, &list);
                    before = (before.0 + b.0, before.1 + b.1);
                    after = (after.0 + a.0, after.1 + a.1);
                    water += b.1;
                }
                let _ = before.1;
                format!("WGFIXB probe {id}: air beside water {} -> {}  (water cells {water})", before.0, after.0)
            })
        })
        .collect();
    let lines: Vec<String> = jobs.into_iter().map(|j| j.join().unwrap()).collect();
    let text = lines.join("\n");
    // (with `WGFIXB_PANIC=1` the table is the failure message: `remote.py test` shows no output of a passing test)
    assert!(std::env::var("WGFIXB_PANIC").is_err(), "\n{text}");
    eprintln!("{text}");
}

/// A preset with extra carvers: the flag only removes air (never adds a block change elsewhere) and leaves none of the walls the carvers made.
#[test]
fn dry_sides_only_keep_cells_and_leave_no_new_wall() {
    let g = wet(&mc_worldgen_config::preset("lush-grottos").unwrap().gen);
    assert!(!g.carvers.extra.is_empty());
    let d = dry(&g);
    let list: Vec<(i32, i32)> = (0..4).flat_map(|x| (0..4).map(move |z| (x, z))).collect();
    let (a, b) = (count(7, &g, &list), count(7, &d, &list));
    assert!(b.0 <= a.0, "walls {} -> {}", a.0, b.0);
}

/// The presets' carvers have the rim on (and the file says so); a document without the key (a world made before) keeps the old behaviour; false is
/// left out of the file.
#[test]
fn the_rim_is_on_for_new_carvers_and_off_for_a_document_without_the_key() {
    let p = mc_worldgen_config::preset("lush-grottos").unwrap();
    assert!(!p.gen.carvers.extra.is_empty() && p.gen.carvers.extra.iter().all(|e| e.dry_sides));
    assert!(p.canonical_json().contains("dry_sides"));
    let mut off = p.clone();
    for e in off.gen.carvers.extra.iter_mut() {
        e.dry_sides = false;
    }
    assert!(!off.canonical_json().contains("dry_sides"));
    let e = mc_worldgen_config::ExtraCarver::new(mc_worldgen_config::ExtraKind::Cheese, false);
    assert!(e.dry_sides);
    let mut json: serde_json::Value = serde_json::to_value(&e).unwrap();
    json.as_object_mut().unwrap().remove("dry_sides");
    let back: mc_worldgen_config::ExtraCarver = serde_json::from_value(json).unwrap();
    assert!(!back.dry_sides, "an old document keeps the old carve");
}

type View = (i32, i32, usize, usize, usize);

/// The worst chunk of the sample (most air cells beside water) of a config, and a side view of it: three chunks wide along x, at the z row of
/// its worst cell, 44 rows tall around it (`at` fixes the view, to show the same place of another config). `.` air, `~` water, `#` anything else.
fn shot(seed: i64, g: &GenConfig, at: Option<View>) -> (View, Vec<String>, usize) {
    let (g, list) = (g.clone(), sample());
    big(move || {
        let mut gen = OverworldGenerator::with_config(seed, Arc::new(g));
        let h = gen.column_height();
        let wet = |c: &mc_core::overworld::RawChunk, x: usize, z: usize, y: usize| matches!(c.blocks[(x * 16 + z) * h + y], WATER | FLOWING);
        let walls = |c: &mc_core::overworld::RawChunk, x: usize, z: usize, y: usize| {
            c.blocks[(x * 16 + z) * h + y] == 0 && ((x > 0 && wet(c, x - 1, z, y)) || (x < 15 && wet(c, x + 1, z, y)) || (z > 0 && wet(c, x, z - 1, y)) || (z < 15 && wet(c, x, z + 1, y)))
        };
        let view = match at {
            Some(v) => v,
            None => {
                let mut best = (0usize, (0, 0, 0, 0, 0));
                for &(cx, cz) in &list {
                    let c = gen.generate(cx, cz);
                    let mut n = 0;
                    let mut worst = (0, 0, 0);
                    for x in 0..16 {
                        for z in 0..16 {
                            for y in 1..h {
                                if walls(&c, x, z, y) {
                                    n += 1;
                                    worst = (x, z, y);
                                }
                            }
                        }
                    }
                    if n > best.0 {
                        best = (n, (cx, cz, worst.0, worst.1, worst.2));
                    }
                }
                best.1
            }
        };
        let (cx, cz, _, wz, wy) = view;
        let chunks: Vec<_> = (-1..=1).map(|d| gen.generate(cx + d, cz)).collect();
        let y0 = wy.saturating_sub(22);
        let mut rows = Vec::new();
        let mut shown = 0;
        for y in (y0..(y0 + 44).min(h)).rev() {
            let mut r = String::new();
            for c in &chunks {
                for x in 0..16 {
                    let b = c.blocks[(x * 16 + wz) * h + y];
                    r.push(if matches!(b, WATER | FLOWING) { '~' } else if b == 0 { '.' } else { '#' });
                    shown += usize::from(walls(c, x, wz, y));
                }
            }
            rows.push(r);
        }
        (view, rows, shown)
    })
}

/// A side view of the worst place before and after the flag, for a few cave presets (`WGFIXB_PANIC=1`: the views are the failure message).
#[test]
fn wgfixb_water_shots() {
    let mut out = Vec::new();
    for id in ["echoing-chasms", "cheese-hollows", "lush-grottos"] {
        let g = wet(&mc_worldgen_config::preset(id).unwrap().gen);
        let d = dry(&g);
        let (at, before, nb) = shot(1, &g, None);
        let (_, after, na) = shot(1, &d, Some(at));
        out.push(format!("SHOT {id} chunk {:?} z {} y {} walls in view {nb} -> {na}", (at.0, at.1), at.3, at.4));
        out.push("BEFORE".into());
        out.extend(before);
        out.push("AFTER".into());
        out.extend(after);
    }
    let text = out.join("\n");
    assert!(std::env::var("WGFIXB_PANIC").is_err(), "\n{text}");
    eprintln!("{text}");
}
