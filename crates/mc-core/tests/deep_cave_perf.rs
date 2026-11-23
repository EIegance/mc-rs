//! The deep cave builder's output must not change when it gets faster (deep cave perf): the deep columns and band biome tags of several seeds and
//! configs (every kind alone, rule / tag / graph / stamp variants, everything on) hashed against `tests/data/deep_cave_hashes.txt`, and the cost per
//! chunk of each, printed (`deep_cave_cost -- --nocapture`).
//! To rewrite the data after an intended change of output (which also needs an `ENGINE_VERSION` bump): `DEEP_CAVE_BLESS=1`, then copy the printed table.

use mc_core::deep_gen::DeepGenerator;
use mc_worldgen_config::stamps::{register, PathPoint, Shape};
use mc_worldgen_config::*;
use std::time::Instant;

/// The CPU time this thread has run, in ns (Linux: the scheduler's count, which a busy machine's other jobs do not inflate); the wall clock elsewhere.
fn cpu_ns() -> u64 {
    if let Ok(s) = std::fs::read_to_string("/proc/thread-self/schedstat") {
        if let Some(n) = s.split_whitespace().next().and_then(|n| n.parse().ok()) {
            return n;
        }
    }
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

const SEEDS: [i64; 3] = [20_261_029, 1, -987_654_321];
const DATA: &str = include_str!("data/deep_cave_hashes.txt");

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
}

fn rules() -> Vec<CaveRule> {
    vec![CaveRule::new(13, CaveFace::Floor, 0.4, 1, 126), CaveRule::new(89, CaveFace::Ceiling, 0.05, 1, 126)]
}

fn tagged(kind: ExtraKind) -> ExtraCarver {
    let mut e = ExtraCarver::new(kind, true);
    e.rules = rules();
    e.band_biome = Some(40);
    e
}

fn stamp_refs() -> Vec<StampRef> {
    let n = 24usize;
    let m = (n - 1) as f64 / 2.0;
    let mut sd = vec![0i8; n * n * n];
    for y in 0..n {
        for z in 0..n {
            for x in 0..n {
                let d = ((x as f64 - m).powi(2) + (y as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() - 7.0;
                sd[(y * n + z) * n + x] = (d * 4.0).round().clamp(-127.0, 127.0) as i8;
            }
        }
    }
    let ball = Stamp::new(mc_worldgen_config::stamps::Shape::Volume { n, cell: 1, unit: 4, sd }).encode();
    let pts = vec![PathPoint { x: -30.0, y: 0.0, z: 0.0, radius: 2.5 }, PathPoint { x: 0.0, y: 4.0, z: 6.0, radius: 3.0 }, PathPoint { x: 30.0, y: 0.0, z: -4.0, radius: 2.5 }];
    let tunnel = Stamp::new(Shape::Path { points: pts }).encode();
    vec![StampRef { name: "ball".into(), sha: register(&ball).unwrap() }, StampRef { name: "tunnel".into(), sha: register(&tunnel).unwrap() }]
}

fn stamps_carver() -> ExtraCarver {
    let mut e = ExtraCarver::new(ExtraKind::Stamps, true);
    e.stamps = stamp_refs().into_iter().map(|r| StampScatter { spacing: 64, chance: 0.9, ..StampScatter::new(r) }).collect();
    e
}

fn graph_recipe() -> ExtraCarver {
    let mut e = ExtraCarver::new(ExtraKind::Recipe, true);
    e.graph = Some(Graph::from_layers(&e.compiled_layers()));
    e.recipe = Vec::new();
    e
}

fn cfg(extra: Vec<ExtraCarver>, mix: bool) -> DeepConfig {
    let mut d = DeepConfig::default();
    d.carvers.extra = extra;
    if mix {
        d.stone_mix = vec![StoneMix::new(13, 0.25, 24.0, -120, -20), StoneMix::new(3, 0.15, 40.0, -100, -10)];
    }
    d
}

fn configs() -> Vec<(String, DeepConfig)> {
    let mut v: Vec<(String, DeepConfig)> = vec![("default".into(), cfg(Vec::new(), false))];
    let kinds = [ExtraKind::Caverns, ExtraKind::NoiseCaves, ExtraKind::Shafts, ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe];
    for k in kinds {
        v.push((format!("{k:?}"), cfg(vec![ExtraCarver::new(k, true)], false)));
        v.push((format!("{k:?}+rules+tag"), cfg(vec![tagged(k)], false)));
    }
    for (name, shape) in [("wide", RiftShape::Wide), ("branching", RiftShape::Branching)] {
        let mut e = ExtraCarver::new(ExtraKind::Rifts, true);
        e.variant = shape;
        v.push((format!("Rifts-{name}"), cfg(vec![e], false)));
    }
    v.push(("FluidZone+Cheese".into(), cfg(vec![ExtraCarver::new(ExtraKind::Cheese, true), ExtraCarver::new(ExtraKind::FluidZone, true)], false)));
    v.push(("Graph-recipe".into(), cfg(vec![graph_recipe()], false)));
    v.push(("Stamps".into(), cfg(vec![stamps_carver()], false)));
    let eight = [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe, ExtraKind::FluidZone];
    v.push(("heavy8".into(), cfg(eight.iter().map(|&k| tagged(k)).collect(), true)));
    let mut all: Vec<ExtraCarver> = eight.iter().map(|&k| tagged(k)).collect();
    all.extend([ExtraCarver::new(ExtraKind::Caverns, true), ExtraCarver::new(ExtraKind::NoiseCaves, true), ExtraCarver::new(ExtraKind::Shafts, true), stamps_carver()]);
    v.push(("all12".into(), cfg(all, true)));
    v
}

/// Configs only the cost test lists (where the time goes).
fn cost_only() -> Vec<(String, DeepConfig)> {
    let eight = [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe, ExtraKind::FluidZone];
    let plain: Vec<ExtraCarver> = eight.iter().map(|&k| ExtraCarver::new(k, true)).collect();
    let rules_only: Vec<ExtraCarver> = eight.iter().map(|&k| ExtraCarver { rules: rules(), ..ExtraCarver::new(k, true) }).collect();
    let tags_only: Vec<ExtraCarver> = eight.iter().map(|&k| ExtraCarver { band_biome: Some(40), ..ExtraCarver::new(k, true) }).collect();
    vec![
        ("mix-only".into(), cfg(Vec::new(), true)),
        ("heavy8-bare".into(), cfg(plain.clone(), false)),
        ("heavy8-bare+mix".into(), cfg(plain, true)),
        ("heavy8-rules".into(), cfg(rules_only, false)),
        ("heavy8-tags".into(), cfg(tags_only, false)),
    ]
}

fn hash_of(g: &DeepGenerator) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for cx in -1..=2 {
        for cz in -1..=2 {
            fnv(&mut h, &g.column(cx, cz));
            fnv(&mut h, format!("{:?}", g.cell_tags(cx, cz)).as_bytes());
        }
    }
    h
}

#[test]
fn deep_cave_output_is_frozen() {
    // (the generators here work from scratch; the next test checks the carve memo against them)
    let mut table = String::new();
    for (name, d) in configs() {
        for seed in SEEDS {
            let g = DeepGenerator::new(seed, &d, -128).with_memo(false);
            table.push_str(&format!("{} {} {:016x}\n", name.replace(' ', "_"), seed, hash_of(&g)));
        }
    }
    if std::env::var("DEEP_CAVE_BLESS").is_ok() {
        panic!("BLESS TABLE:\n{table}");
    }
    // (a Windows checkout may give the data file CRLF line ends)
    assert_eq!(table.trim(), DATA.replace("\r\n", "\n").trim(), "deep cave output changed; the table now is:\n{table}");
}

/// `column` and `cell_tags` share one carve per chunk when a config asks for band biomes; the bytes are the ones each makes alone, in any order.
#[test]
fn the_carve_memo_changes_nothing() {
    let all = configs();
    for name in ["Cheese+rules+tag", "Rifts+rules+tag", "heavy8", "all12"] {
        let d = &all.iter().find(|(n, _)| n == name).unwrap().1;
        for seed in SEEDS {
            let pure = DeepGenerator::new(seed, d, -128).with_memo(false);
            let chunks = [(0, 0), (1, 0), (-1, 1), (2, 2)];
            let want: Vec<_> = chunks.iter().map(|&(cx, cz)| (pure.column(cx, cz), pure.cell_tags(cx, cz))).collect();
            assert!(want.iter().any(|(_, t)| t.is_some()), "{name}: tags");
            // the generator of the chunk's core band and the one of its deep band are different instances
            let a = DeepGenerator::new(seed, d, -128);
            let b = DeepGenerator::new(seed, d, -128);
            for (i, &(cx, cz)) in chunks.iter().enumerate() {
                match i % 3 {
                    // tags first (the core generator), then the column (the band load)
                    0 => {
                        assert_eq!(a.cell_tags(cx, cz), want[i].1, "{name}: tags first");
                        assert_eq!(b.column(cx, cz), want[i].0, "{name}: column after tags");
                    }
                    // the column first, then the tags
                    1 => {
                        assert_eq!(b.column(cx, cz), want[i].0, "{name}: column first");
                        assert_eq!(a.cell_tags(cx, cz), want[i].1, "{name}: tags after column");
                    }
                    // repeated calls
                    _ => {
                        assert_eq!(a.cell_tags(cx, cz), want[i].1);
                        assert_eq!(a.cell_tags(cx, cz), want[i].1);
                        assert_eq!(b.column(cx, cz), want[i].0);
                        assert_eq!(b.column(cx, cz), want[i].0);
                        assert_eq!(a.cell_tags(cx, cz), want[i].1);
                    }
                }
            }
        }
    }
    // the memo is bounded
    let d = &all.iter().find(|(n, _)| n == "Cheese+rules+tag").unwrap().1;
    let g = DeepGenerator::new(5, d, -128);
    for cx in 0..30 {
        for cz in 0..10 {
            g.cell_tags(cx, cz);
        }
    }
    assert!(mc_core::deep_gen::memo_entries() <= 96, "{}", mc_core::deep_gen::memo_entries());
    // a config without band biomes never uses it
    let plain = DeepGenerator::new(5, &all.iter().find(|(n, _)| n == "Cheese").unwrap().1, -128);
    assert!(plain.cell_tags(0, 0).is_none());
}

/// Gen threads share the sharded memo: every thread gets exactly what the memo-free generator makes.
#[test]
fn the_sharded_carve_memo_is_the_same_under_threads() {
    let all = configs();
    let d = all.iter().find(|(n, _)| n == "Cheese+rules+tag").unwrap().1.clone();
    let pure = DeepGenerator::new(9, &d, -128).with_memo(false);
    let want: Vec<_> = (0..12).map(|i| (pure.column(i % 4, i / 4), pure.cell_tags(i % 4, i / 4))).collect();
    std::thread::scope(|s| {
        for t in 0..4 {
            let (d, want) = (&d, &want);
            s.spawn(move || {
                let g = DeepGenerator::new(9, d, -128);
                for k in 0..12 {
                    let i = (k + t * 3) % 12;
                    let (cx, cz) = ((i % 4) as i32, (i / 4) as i32);
                    if (k + t) % 2 == 0 {
                        assert_eq!(g.cell_tags(cx, cz), want[i].1);
                        assert_eq!(g.column(cx, cz), want[i].0);
                    } else {
                        assert_eq!(g.column(cx, cz), want[i].0);
                        assert_eq!(g.cell_tags(cx, cz), want[i].1);
                    }
                }
            });
        }
    });
}

/// Ms per chunk (column, then the tags' second carve) of each config: the best of a few sweeps over 64 chunks.
#[test]
fn deep_cave_cost() {
    let mut out = String::new();
    let only = std::env::var("DEEP_CAVE_ONLY").ok();
    let sweeps: i32 = std::env::var("DEEP_CAVE_SWEEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    for (name, d) in configs().into_iter().chain(cost_only()) {
        if only.as_ref().is_some_and(|o| name != *o) {
            continue;
        }
        let g = DeepGenerator::new(SEEDS[0], &d, -128).with_memo(false);
        let (mut col, mut tags, mut pair) = (f64::MAX, f64::MAX, f64::MAX);
        for sweep in 0..sweeps {
            let t = cpu_ns();
            let mut n = 0usize;
            for cx in -4..4 {
                for cz in -4..4 {
                    n += g.column(cx, cz).len();
                }
            }
            std::hint::black_box(n);
            col = col.min((cpu_ns() - t) as f64 / 1.0e6 / 64.0);
            let t = cpu_ns();
            for cx in -4..4 {
                for cz in -4..4 {
                    std::hint::black_box(g.cell_tags(cx, cz));
                }
            }
            tags = tags.min((cpu_ns() - t) as f64 / 1.0e6 / 64.0);
            // the real flow: the tags for the core band, then the column for the band load (chunks not made before)
            let m = DeepGenerator::new(SEEDS[0], &d, -128);
            let t = cpu_ns();
            let mut n = 0usize;
            for cx in -4..4 {
                for cz in -4..4 {
                    std::hint::black_box(m.cell_tags(cx + 40 * sweep, cz));
                    n += m.column(cx + 40 * sweep, cz).len();
                }
            }
            std::hint::black_box(n);
            pair = pair.min((cpu_ns() - t) as f64 / 1.0e6 / 64.0);
        }
        out.push_str(&format!("COST {name:<28} column {col:6.2} ms  tags {tags:6.2} ms  column+tags {pair:6.2} ms\n"));
    }
    eprintln!("{out}");
}
