//! Frozen-output goldens of the world generator (world gen project, WG-A5; PLAN.md section 5, "a version's output never
//! changes once used").
//!
//! For every preset of `mc_worldgen_config` (vanilla and the A3 presets), the 6x6 chunks around the origin are generated with the
//! full population (decoration and structures included) for three fixed seeds, and the FNV hash of those chunks is compared with
//! `tests/data/worldgen_frozen.txt`, one row per (engine version, preset, seed). The test checks the rows of the engine version
//! this code is, and fails when the output changed without a version bump:
//!
//!   engine vN output for preset X changed - bump the engine version (old worlds keep vN) or revert
//!
//! An engine version that has no rows yet (a new bump) is recorded with `WORLDGEN_BLESS=1`. Blessing never overwrites a row of
//! the same engine version: a different hash there means the version must be bumped first. Run it on a VM:
//!
//!   python -I tools/scripts/remote.py test -- --profile release -k worldgen_frozen
//!   python -I tools/scripts/remote.py test -- --profile release -k worldgen_frozen --env WORLDGEN_BLESS=1

#[allow(dead_code)]
#[path = "../examples/worldgen_bench.rs"]
mod bench;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::initial_config;
use mc_worldgen_config::{preset_ids, ENGINE_VERSION, LEGACY_PRESET_IDS};
use std::sync::Arc;

/// The seeds of every preset. (Seeds 99 and 424242 give the same origin area for three of the presets, so they are not used.)
const SEEDS: [i64; 3] = [12345, 7, 42];
/// The chunk area: 6 x 6 chunks around the origin.
const AREA: std::ops::RangeInclusive<i32> = -3..=2;
const DATA_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/worldgen_frozen.txt");
/// The same file compiled in: a cross-built test binary (the Windows exe of the cross-platform determinism check) has no checkout to read.
const DATA: &str = include_str!("data/worldgen_frozen.txt");

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    engine: u32,
    preset: String,
    seed: i64,
    hash: String,
}

/// Parses the golden file: `engine preset seed hash` per line, `#` comments and blank lines ignored.
fn parse(text: &str) -> Vec<Row> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            assert_eq!(f.len(), 4, "worldgen_frozen.txt: bad row {l:?}");
            Row {
                engine: f[0].parse().expect("engine version"),
                preset: f[1].to_string(),
                seed: f[2].parse().expect("seed"),
                hash: f[3].to_string(),
            }
        })
        .collect()
}

fn render(rows: &[Row]) -> String {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| (a.engine, &a.preset, a.seed).cmp(&(b.engine, &b.preset, b.seed)));
    let mut out = String::from(
        "# Frozen worldgen output (WG-A5, docs/extensions/worldgen/PLAN.md section 5). One row per engine version, preset and seed:\n\
         # the FNV hash of the 6x6 chunks around the origin, fully populated. Never edit a row; a changed output bumps the engine\n\
         # version (mc-worldgen-config ENGINE_VERSION) and is recorded with WORLDGEN_BLESS=1.\n\
         # engine preset seed hash\n",
    );
    for r in rows {
        out.push_str(&format!("{} {} {} {}\n", r.engine, r.preset, r.seed, r.hash));
    }
    out
}

/// Runs `f` on a big stack (population recurses deeply); `World` is not `Send`, so everything stays inside.
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// The hash of the chunk area for one preset and seed, generated the way a new world of that preset is (`WorldGenSetup::create`).
fn frozen_hash(preset: &'static str, seed: i64) -> String {
    let cfg = initial_config(preset, WorldGeneratorType::Default).expect("preset");
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg.gen))));
    world.seed_unpinned(seed);
    for cx in AREA {
        for cz in AREA {
            world.load_chunk(cx, cz);
        }
    }
    format!("{:016x}", bench::chunk_hash(&world).0)
}

/// The place rows (WG-PRESETS-A): the chunk area at the origin holds none of a region preset's places for most seeds (a region is rare), so each place
/// preset has a row `<preset>+region` (`+coast` for Chalk Coasts) that hashes the 6 x 6 chunks, fully populated, round the first region of the preset
/// nearest the origin for one pinned seed (round the first chalk coast cell for the coast). Tall presets are made in a tall world.
const PLACE_ROWS: [(&str, &str, i64); 43] = [
    ("chalk-coasts+coast", "chalk-coasts", 11),
    ("grand-range+region", "grand-range", 0),
    ("grand-range-tall+region", "grand-range-tall", 0),
    ("volcanoes+region", "volcanoes", 1),
    ("volcanoes-tall+region", "volcanoes-tall", 1),
    ("frontier+region", "frontier", 0),
    ("beta-lands+region", "beta-lands", 0),
    ("wonders+region", "wonders", 0),
    ("wonders-tall+region", "wonders-tall", 0),
    // WG-PRESETS-B: round the first cell of each new biome (seed 101 has all eight within 2 km of the origin), the first Fjordland region, and the
    // Fjordland region of Wonders+ (the fifth definition) and the tall Grand Range of Wonders+ (tall; the fjord alone makes the same chunks in a tall config)
    ("more-biomes+wildflower_meadow", "more-biomes", 101),
    ("more-biomes+birch_highlands", "more-biomes", 101),
    ("more-biomes+bayou", "more-biomes", 101),
    ("more-biomes+karst_spires", "more-biomes", 101),
    ("more-biomes+old_growth_taiga", "more-biomes", 101),
    ("more-biomes+tidal_shoals", "more-biomes", 101),
    ("more-biomes+glacier_coast", "more-biomes", 101),
    ("more-biomes+salt_flats", "more-biomes", 101),
    ("fjordland+region", "fjordland", 0),
    ("wonders-plus+fjord", "wonders-plus", 0),
    ("wonders-plus-tall+range", "wonders-plus-tall", 0),
    // WG-PRESETS-C: the first massif of each mountain preset (the Jagged Peaks of the combined one), and the first cell of each New Land
    ("jagged-peaks+region", "jagged-peaks", 0),
    ("jagged-peaks-tall+region", "jagged-peaks-tall", 0),
    ("stony-peaks+region", "stony-peaks", 0),
    ("stony-peaks-tall+region", "stony-peaks-tall", 0),
    ("peaks-and-valleys+stony", "peaks-and-valleys", 0),
    ("peaks-and-valleys-tall+stony", "peaks-and-valleys-tall", 0),
    ("new-lands+sandstone_canyons", "new-lands", 101),
    ("new-lands+atoll", "new-lands", 101),
    ("new-lands+highland_lochs", "new-lands", 101),
    // WG-PRESETS-D: the first cell of each wild biome (the formations are the point: boulders, spires, arches), seed 0 (the Ice Needles: seed 1)
    ("alpine-tarns+alpine_tarns", "alpine-tarns", 0),
    ("maple-ridges+maple_ridges", "maple-ridges", 0),
    ("terraced-hills+terraced_hills", "terraced-hills", 0),
    ("red-arches+red_arches", "red-arches", 0),
    ("basalt-shore+basalt_shore", "basalt-shore", 0),
    ("fungal-hollow+fungal_hollow", "fungal-hollow", 0),
    ("dune-sea+dune_sea", "dune-sea", 0),
    ("ice-needles+ice_needles", "ice-needles", 1),
    // WG-PRESETS-E: the first cell of each hollow biome, seed 0 (the Crevasse Glacier: seed 1)
    ("cenote-jungle+cenote_jungle", "cenote-jungle", 0),
    ("hollow-hills+hollow_hills", "hollow-hills", 0),
    ("geyser-basin+geyser_basin", "geyser-basin", 0),
    ("windcut-steppe+windcut_steppe", "windcut-steppe", 0),
    ("crevasse-glacier+crevasse_glacier", "crevasse-glacier", 1),
    ("sunken-groves+sunken_groves", "sunken-groves", 0),
];

/// The block position of the place a row looks at.
fn place_centre(row: &str, preset: &str, seed: i64, cfg: &mc_worldgen_config::GenConfig) -> (i64, i64) {
    // the first cell of a biome (the chalk coast, or a `<preset>+<biome name>` row's biome) of the biome stack, scanning every second cell of 1000 x 1000
    // round the origin
    let target = if preset == "chalk-coasts" { Some(40) } else { row.split_once('+').and_then(|(_, name)| cfg.band_biome_named(name)).map(|b| b.id) };
    if let Some(id) = target {
        let (mut mixer, _) = mc_core::biome_layer::Layer::init_config(seed, &cfg.layers);
        let ids = mixer.get_area(-500, -500, 1000, 1000);
        for z in (8..992).step_by(2) {
            for x in (8..992).step_by(2) {
                if ids[x + z * 1000] == id {
                    return ((x as i64 - 500) * 4, (z as i64 - 500) * 4);
                }
            }
        }
        panic!("no cell of biome {id} for seed {seed} ({row})");
    }
    // a region row: the first definition's region nearest the origin (the Grand Range of the Wonders; a `+fjord` row: the fifth definition of Wonders+, the Fjordland)
    let def = if row.ends_with("+fjord") {
        4
    } else if row.ends_with("+stony") {
        1
    } else {
        0
    };
    // (the second massif of Peaks and Valleys keeps clear of the first and needs temperate land: it is looked for in a 32 km square)
    let half = if def == 1 { 16384.0 } else { 8192.0 };
    let sv = mc_core::overworld::survey_regions(&cfg.layers, seed, -half, -half, 2.0 * half);
    sv[def].nearest_to_origin.unwrap_or_else(|| panic!("no region of {preset} within {} km for seed {seed}", half / 1000.0))
}

fn place_hash(row: &str, preset: &str, seed: i64) -> String {
    let cfg = initial_config(preset, WorldGeneratorType::Default).expect("preset");
    let (x, z) = place_centre(row, preset, seed, &cfg.gen);
    let tall = cfg.gen.terrain.max_height > 256;
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg.gen))));
    if tall {
        world.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    world.seed_unpinned(seed);
    let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
    for cx in ccx - 3..=ccx + 2 {
        for cz in ccz - 3..=ccz + 2 {
            world.load_chunk(cx, cz);
        }
    }
    format!("{:016x}", bench::chunk_hash(&world).0)
}

fn place_rows() -> Vec<(&'static str, i64, String)> {
    PLACE_ROWS.iter().map(|&(row, preset, seed)| (row, seed, place_hash(row, preset, seed))).collect()
}

/// The hash of the deep band (WG-D8) of the chunk area for a deep config and the world's bottom: FNV over the blocks of every deep section. Unlike
/// the rows above it needs no world: the deep generator is a pure function of (seed, chunk, `deep` config, bottom).
fn deep_hash(seed: i64, cfg: &mc_worldgen_config::DeepConfig, bottom: i32) -> String {
    let g = mc_core::deep_gen::DeepGenerator::new(seed, cfg, bottom);
    let mut h = mc_core::deep_gen::FNV_BASIS;
    for cx in AREA {
        for cz in AREA {
            h = mc_core::deep_gen::sections_hash(&g.sections(cx, cz, true), h);
        }
    }
    format!("{h:016x}")
}

/// The deep rows: `deep` (the default config, bottom -128), `deep-bottom-64` (the same with the floor at -64) and `deep-custom` (every kind of
/// feature changed from its default, so a change in one of those code paths shows up too).
fn deep_rows() -> Vec<(&'static str, i64, String)> {
    use mc_worldgen_config::{DeepConfig, OreDist, OreSpec};
    let custom = DeepConfig {
        ceiling_depth: 3,
        ceiling_scale: 9.0,
        floor_thickness: 9,
        lava_lake_chance: 2.0,
        lava_lake_max_y: -60,
        lava_lake_radius: 10,
        ores: vec![OreSpec { block: 56, size: 20, count: 30.0, min_y: -100, max_y: -20, dist: OreDist::Linear, curve: None, exposure: None }, OreSpec { block: 21, size: 10, count: 6.0, min_y: -64, max_y: 40, dist: OreDist::Triangular, curve: None, exposure: None }],
        ..DeepConfig::default()
    };
    let mut out = Vec::new();
    for seed in SEEDS {
        out.push(("deep", seed, deep_hash(seed, &DeepConfig::default(), -128)));
        out.push(("deep-bottom-64", seed, deep_hash(seed, &DeepConfig::default(), -64)));
        out.push(("deep-custom", seed, deep_hash(seed, &custom, -128)));
    }
    out
}

/// The cave builder rows (WG-F6): `cavebuilder-<cave preset>` (the raw chunks of the area, caves and ravines and the extra carvers included, no
/// population: the carvers are what the preset changes) for the surface carvers, and `deep-cavebuilder` (every extra carver kind, a fill and a
/// stone mix in the deep band).
fn cave_builder_rows() -> Vec<(&'static str, i64, String)> {
    use mc_worldgen_config::{apply_cave_preset, CarverConfig, DeepConfig, ExtraCarver, ExtraKind, Fill, GenConfig, StoneMix};
    let mut out = Vec::new();
    for (row, id) in [("cavebuilder-swiss-cheese", "swiss-cheese"), ("cavebuilder-big-caverns", "big-caverns"), ("cavebuilder-long-tunnels", "long-tunnels"), ("cavebuilder-flooded", "flooded"), ("cavebuilder-shafts", "shafts"), ("cavebuilder-lush-grottos", "lush-grottos"), ("cavebuilder-lava-tubes", "lava-tubes"), ("cavebuilder-echoing-chasms", "echoing-chasms")] {
        let cfg = GenConfig { carvers: apply_cave_preset(&CarverConfig::default(), id, false).unwrap(), ..GenConfig::default() };
        for seed in SEEDS {
            let mut g = mc_core::overworld::OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
            let mut h = mc_core::deep_gen::FNV_BASIS;
            for cx in AREA {
                for cz in AREA {
                    for b in g.generate(cx, cz).blocks {
                        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
            }
            out.push((row, seed, format!("{h:016x}")));
        }
    }
    let mut d = DeepConfig::default();
    d.carvers.extra = vec![
        ExtraCarver::new(ExtraKind::Caverns, true),
        ExtraCarver::new(ExtraKind::NoiseCaves, true),
        ExtraCarver { fill: Fill::Water, fill_level: 40, ..ExtraCarver::new(ExtraKind::Shafts, true) },
    ];
    d.carvers.liquid = Fill::Water;
    d.carvers.caves.size = 1.3;
    d.stone_mix = vec![StoneMix::new(13, 0.25, 24.0, -120, -20), StoneMix::new(3, 0.15, 40.0, -100, -10)];
    for seed in SEEDS {
        out.push(("deep-cavebuilder", seed, deep_hash(seed, &d, -128)));
    }
    out
}

/// Every (preset, seed) hash of this engine, presets in registry order, then the deep rows.
fn current_hashes() -> Vec<(&'static str, i64, String)> {
    big(|| {
        let mut out = Vec::new();
        for preset in preset_ids().chain(LEGACY_PRESET_IDS) {
            for seed in SEEDS {
                out.push((preset, seed, frozen_hash(preset, seed)));
            }
        }
        out.extend(deep_rows());
        out.extend(cave_builder_rows());
        out.extend(place_rows());
        out
    })
}

/// The place rows are deterministic, differ from each other, and differ from the vanilla chunks of the same place.
#[test]
fn place_rows_are_deterministic_and_distinct() {
    big(|| {
        let a = place_rows();
        assert_eq!(a, place_rows());
        let mut hashes: Vec<&String> = a.iter().map(|r| &r.2).collect();
        hashes.sort();
        hashes.dedup();
        assert_eq!(hashes.len(), a.len());
        // a place of the preset is not what vanilla makes there
        for &(row, preset, seed) in &PLACE_ROWS {
            let cfg = initial_config(preset, WorldGeneratorType::Default).unwrap();
            let (x, z) = place_centre(row, preset, seed, &cfg.gen);
            let mut world = World::new(true);
            world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(mc_worldgen_config::GenConfig::default()))));
            world.seed_unpinned(seed);
            let (ccx, ccz) = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
            for cx in ccx - 3..=ccx + 2 {
                for cz in ccz - 3..=ccz + 2 {
                    world.load_chunk(cx, cz);
                }
            }
            let vanilla = format!("{:016x}", bench::chunk_hash(&world).0);
            let mine = a.iter().find(|r| r.0 == row).unwrap();
            assert_ne!(mine.2, vanilla, "{row}: the place is what vanilla makes");
        }
    });
}

/// The cave builder rows are deterministic and distinct.
#[test]
fn cave_builder_rows_are_deterministic_and_distinct() {
    let a = cave_builder_rows();
    assert_eq!(a, cave_builder_rows());
    let mut hashes: Vec<&String> = a.iter().map(|r| &r.2).collect();
    hashes.sort();
    hashes.dedup();
    assert_eq!(hashes.len(), a.len());
}

/// The deep generator is a pure function: the same inputs give the same hash again, and the rows differ by seed, bottom and config.
#[test]
fn deep_rows_are_deterministic_and_distinct() {
    let a = deep_rows();
    assert_eq!(a, deep_rows());
    let mut hashes: Vec<&String> = a.iter().map(|r| &r.2).collect();
    hashes.sort();
    hashes.dedup();
    assert_eq!(hashes.len(), a.len());
}

#[test]
fn frozen_output_of_the_current_engine_is_unchanged() {
    let got = current_hashes();
    let path = std::path::Path::new(DATA_FILE);
    let mut rows: Vec<Row> = if std::env::var_os("WORLDGEN_BLESS").is_some() { std::fs::read_to_string(path).map(|t| parse(&t)).unwrap_or_default() } else { parse(DATA) };

    if std::env::var_os("WORLDGEN_BLESS").is_some() {
        for (preset, seed, hash) in &got {
            match rows.iter().find(|r| r.engine == ENGINE_VERSION && r.preset == *preset && r.seed == *seed) {
                Some(r) if r.hash == *hash => {}
                Some(r) => panic!(
                    "engine v{ENGINE_VERSION} already has a frozen hash for preset {preset} seed {seed} ({}): the output changed, so bump \
                     ENGINE_VERSION first (blessing never overwrites a row of the same engine version)",
                    r.hash
                ),
                None => rows.push(Row { engine: ENGINE_VERSION, preset: preset.to_string(), seed: *seed, hash: hash.clone() }),
            }
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, render(&rows)).unwrap();
        eprintln!("worldgen_frozen: blessed engine v{ENGINE_VERSION} into {DATA_FILE}");
        return;
    }

    // (every missing or changed row in one message, so a new preset's rows can be added from one run)
    let (mut missing, mut changed) = (Vec::new(), Vec::new());
    for (preset, seed, hash) in &got {
        match rows.iter().find(|r| r.engine == ENGINE_VERSION && r.preset == *preset && r.seed == *seed) {
            None => missing.push(format!("{ENGINE_VERSION} {preset} {seed} {hash}")),
            Some(r) if r.hash != *hash => changed.push(format!("{preset} seed {seed}: frozen {}, now {hash}", r.hash)),
            Some(_) => {}
        }
    }
    assert!(
        changed.is_empty(),
        "engine v{ENGINE_VERSION} output changed - bump the engine version (old worlds keep v{ENGINE_VERSION}) or revert:\n{}",
        changed.join("\n")
    );
    assert!(
        missing.is_empty(),
        "no frozen hash for engine v{ENGINE_VERSION} for these (preset, seed) rows: a new engine version (or preset) is recorded with \
         WORLDGEN_BLESS=1 (remote.py test --env WORLDGEN_BLESS=1 -k worldgen_frozen), or add these rows to worldgen_frozen.txt (three per line here):\n{}",
        missing.chunks(3).map(|c| c.join(" | ")).collect::<Vec<_>>().join("\n")
    );
}

/// The golden file's rows parse, and the presets it names are the registry's (a preset without rows fails the test above).
#[test]
fn frozen_file_parses_and_is_sorted() {
    let text = DATA;
    let rows = parse(text);
    assert!(!rows.is_empty());
    // (a checkout with CRLF line endings is the same file)
    assert_eq!(render(&rows), text.replace("\r\n", "\n"), "worldgen_frozen.txt is not in canonical form (rewrite it with WORLDGEN_BLESS=1)");
}

/// Report for a version bump (run with `DET_DIFF=1`): every row of this engine version against the same row of the previous one,
/// `SAME` or `DIFF`, and the totals. The terrain a bump moves is the `DIFF` rows.
#[test]
fn diff_against_the_previous_engine() {
    if std::env::var_os("DET_DIFF").is_none() {
        return; // a report, not a check: `remote.py test --env DET_DIFF=1 -k diff_against_the_previous_engine`
    }
    let rows = parse(DATA);
    let got = current_hashes();
    let (mut same, mut diff, mut none) = (0, 0, 0);
    for (preset, seed, hash) in &got {
        match rows.iter().find(|r| r.engine + 1 == ENGINE_VERSION && r.preset == *preset && r.seed == *seed) {
            Some(r) if r.hash == *hash => {
                same += 1;
                eprintln!("SAME {preset} {seed} {hash}");
            }
            Some(r) => {
                diff += 1;
                eprintln!("DIFF {preset} {seed} {} -> {hash}", r.hash);
            }
            None => {
                none += 1;
                eprintln!("NEW  {preset} {seed} {hash}");
            }
        }
    }
    eprintln!("engine v{} vs v{}: {same} same, {diff} different, {none} new of {}", ENGINE_VERSION - 1, ENGINE_VERSION, got.len());
}
