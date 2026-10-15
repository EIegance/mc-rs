//! Whole-world acceptance test (D36): a Rust dedicated-server start (spawn search, spawn area generated and
//! populated, cascading generation included) against the original server's saved world without structures
//! (worldnostruct*.golden, ServerProbe). Every saved chunk is compared as NBT, byte for byte (entities are masked
//! in the golden data), with a per-part diagnosis of the first difference.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::server;
use mc_golden::load;
use mc_jvm::JString;

fn byte_array<'a>(c: &'a NbtCompound, k: &str) -> &'a [u8] {
    match c.get(k) {
        Some(Nbt::ByteArray(b)) => b,
        other => panic!("{k}: {other:?}"),
    }
}

/// Where a chunk differs (the golden Level compound against ours): the first differing part, with counts.
fn diagnose(gold: &NbtCompound, ours: &NbtCompound, chunk: &Chunk) -> String {
    let mut out = Vec::new();
    let hm = |c: &NbtCompound| match c.get("HeightMap") {
        Some(Nbt::IntArray(v)) => v.clone(),
        _ => vec![],
    };
    if hm(gold) != hm(ours) {
        out.push("HeightMap".to_string());
    }
    for key in ["TerrainPopulated", "Biomes", "TileEntities", "TileTicks"] {
        let g = gold.get(key).map(|v| format!("{v:?}"));
        let o = ours.get(key).map(|v| format!("{v:?}"));
        if g != o {
            out.push(format!("{key} (golden {} chars, ours {})", g.map_or(0, |s| s.len()), o.map_or(0, |s| s.len())));
        }
    }
    let sections = |c: &NbtCompound| match c.get("Sections") {
        Some(Nbt::List(l)) => l
            .elements
            .iter()
            .map(|e| match e {
                Nbt::Compound(s) => s.clone(),
                _ => panic!(),
            })
            .collect::<Vec<_>>(),
        _ => vec![],
    };
    let (gs, os) = (sections(gold), sections(ours));
    if gs.len() != os.len() {
        out.push(format!("section count {} vs {}", gs.len(), os.len()));
    }
    for (g, o) in gs.iter().zip(os.iter()) {
        let y = match g.get("Y") {
            Some(Nbt::Byte(b)) => *b,
            _ => -1,
        };
        for key in ["Blocks", "Data", "BlockLight", "SkyLight"] {
            let (a, b) = (byte_array(g, key), byte_array(o, key));
            let n = a.iter().zip(b.iter()).filter(|(p, q)| p != q).count();
            if n > 0 {
                let i = a.iter().zip(b.iter()).position(|(p, q)| p != q).unwrap();
                let (lx, ly, lz) = (i & 15, i >> 8, (i >> 4) & 15);
                out.push(format!(
                    "section {y} {key}: {n} differ; first at local ({lx},{},{lz}) golden {} ours {}",
                    ly + 16 * y as usize,
                    a[i],
                    b[i]
                ));
            }
        }
    }
    let _ = chunk;
    out.join("; ")
}

fn check_world(file: &str, seed: i64, generator_type: WorldGeneratorType) -> usize {
    check_world_with(file, seed, generator_type, false)
}

fn check_world_with(file: &str, seed: i64, generator_type: WorldGeneratorType, structures: bool) -> usize {
    let records = load(file);
    let golden: Vec<_> = records.iter().filter(|r| r.op == "worldchunk").collect();
    let started = server::start_with(seed, generator_type, structures);
    let world = started.world;
    let order = world.source.as_ref().unwrap().load_order.len();
    eprintln!("{file}: spawn {:?}, {order} chunks generated", started.spawn);
    // the saved chunk set: everything the server had loaded
    let mut gold_set: Vec<(i32, i32)> = golden.iter().map(|r| (r.v(0).i(), r.v(1).i())).collect();
    gold_set.sort();
    let mut ours_set: Vec<(i32, i32)> = world.source.as_ref().unwrap().load_order.clone();
    ours_set.sort();
    assert_eq!(ours_set, gold_set, "{file}: the set of loaded chunks");
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    let mut bad = Vec::new();
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let level = root.get_compound("Level").expect("Level");
        let time = level.get_long("LastUpdate").unwrap();
        let chunk = world.chunk(cx, cz).unwrap();
        let ours = chunk.write_nbt(time, true, &ticks);
        let mut ours_root = NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours.clone()));
        let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
        if bytes != r.bytes(2) {
            bad.push(format!("chunk {cx},{cz}: {}", diagnose(level, &ours, chunk)));
        }
    }
    // coverage: what the compared chunks contain
    let ids = [17, 18, 106, 31, 37, 39, 99, 100, 81, 83, 9, 11, 49, 79, 78, 52, 54, 48, 97, 129, 24, 64, 60, 61, 59, 65, 102];
    let mut counts = vec![0usize; ids.len()];
    let (mut populated, mut block_entities, mut biomes) = (0, 0, std::collections::BTreeSet::new());
    for r in &golden {
        let c = world.chunk(r.v(0).i(), r.v(1).i()).unwrap();
        populated += c.terrain_populated as usize;
        block_entities += c.block_entities.iter().count();
        biomes.extend(c.biomes.iter().copied());
        for s in c.sections.iter().flatten() {
            for &b in s.blocks.iter() {
                if let Some(i) = ids.iter().position(|&id| id == b as i32) {
                    counts[i] += 1;
                }
            }
        }
    }
    let cascades = world.source.as_ref().unwrap().cascades.clone();
    eprintln!(
        "{file}: {populated} populated, {block_entities} block entities, {} pending ticks, biomes {biomes:?}, {} cascaded chunk loads {:?}",
        ticks.len(),
        cascades.len(),
        &cascades[..cascades.len().min(8)]
    );
    eprintln!("{file}: block counts {:?}", ids.iter().zip(counts.iter()).collect::<Vec<_>>());
    if !bad.is_empty() {
        let shown: Vec<_> = bad.iter().take(12).cloned().collect();
        panic!("{file}: {} of {} chunks differ:\n{}", bad.len(), golden.len(), shown.join("\n"));
    }
    if structures {
        check_animals(file, &records, &world);
    }
    golden.len()
}

/// With structures, World.random is reseeded while chunks generate, so the animals population spawns and the
/// Random's state after generation are reproducible (D47): compare them (name, position, yaw, sheep colour) in
/// spawn order, then World.random's internal state.
fn check_animals(file: &str, records: &[mc_golden::Record], world: &mc_core::world::World) {
    let want: Vec<(String, f64, f64, f64, f32, i32)> = records
        .iter()
        .filter(|r| r.op == "worldentity")
        .map(|r| {
            let name = match &r.tokens[0] {
                mc_golden::Token::Word(w) => w.clone(),
                other => panic!("entity name {other:?}"),
            };
            (name, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).i())
        })
        .collect();
    let ours: Vec<(String, f64, f64, f64, f32, i32)> =
        world.spawned_animals.iter().map(|&(n, x, y, z, yaw, c)| (n.to_string(), x, y, z, yaw, c)).collect();
    if let Some(k) = (0..want.len().max(ours.len())).find(|&k| want.get(k) != ours.get(k)) {
        panic!(
            "{file}: animal {k} of {} (golden {}) differs:\n ours:   {:?}\n golden: {:?}",
            ours.len(),
            want.len(),
            ours.get(k),
            want.get(k)
        );
    }
    let state = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom record").v(0).l();
    assert_eq!(world.random.internal_seed(), state, "{file}: World.random after generation");
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    for a in &world.spawned_animals {
        *kinds.entry(a.0).or_default() += 1;
    }
    let colours = world.spawned_animals.iter().filter(|a| a.5 > 0).count();
    eprintln!("{file}: {} animals identical {kinds:?} ({colours} coloured sheep); World.random after generation identical", ours.len());
}

#[test]
fn population_matches_oracle_default() {
    let n = check_world("worldnostruct.golden", 42, WorldGeneratorType::Default);
    eprintln!("population: {n} saved chunks identical (default, seed 42, no structures)");
}

#[test]
fn population_matches_oracle_large_biomes() {
    let n = check_world("worldnostructlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes);
    eprintln!("population: {n} saved chunks identical (large biomes, no structures)");
}

#[test]
fn population_matches_oracle_seed9() {
    let n = check_world("worldseed9.golden", 9, WorldGeneratorType::Default);
    eprintln!("population: {n} saved chunks identical (seed 9: desert, extreme hills, forest, jungle, no structures)");
}

#[test]
fn population_matches_oracle_seed4() {
    let n = check_world("worldseed4.golden", 4, WorldGeneratorType::Default);
    eprintln!("population: {n} saved chunks identical (seed 4: mushroom island, desert, ocean, no structures)");
}

/// The default worlds with structures (seed 42 and the large-biomes seed): only mineshafts reach their spawn areas.
#[test]
fn population_with_structures_matches_oracle_default() {
    let n = check_world_with("worlddefault.golden", 42, WorldGeneratorType::Default, true);
    eprintln!("population: {n} saved chunks identical (default, seed 42, with structures)");
}

#[test]
fn population_with_structures_matches_oracle_large_biomes() {
    let n = check_world_with("worldlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes, true);
    eprintln!("population: {n} saved chunks identical (large biomes, with structures)");
}

/// Play-test 2 ("mostly sheep and the odd pig", "sheep colours: none or all the same") is the original's behaviour, not ours:
/// with structures on, `MapGenVillage` / `MapGenScatteredFeature` call `world.setRandomSeed(regionX, regionZ, salt)` while the chunks
/// around are generated, so `World.random` - which `performWorldGenSpawning` draws the species and the fleece colour from - restarts
/// from the same seed for every chunk of a 32 x 32 region. The ORIGINAL server's own population (the golden: the animals it spawned,
/// in order) shows it: in the default world 173 pigs, 56 chickens and 36 sheep but no cow (cows weigh 8 of 40), one coloured sheep
/// in 36; in the large-biomes world every one of 12 sheep white. `population_with_structures_matches_oracle_*` above prove ours
/// is the same animal for animal; this keeps the facts the notes were about in view, so nobody "fixes" the variety.
#[test]
fn the_originals_population_is_lopsided_and_so_is_ours() {
    let count = |file: &str| {
        let mut kinds = std::collections::BTreeMap::<String, usize>::new();
        let mut colours = std::collections::BTreeMap::<i32, usize>::new();
        for r in load(file).iter().filter(|r| r.op == "worldentity") {
            let name = match &r.tokens[0] {
                mc_golden::Token::Word(w) => w.clone(),
                other => panic!("entity name {other:?}"),
            };
            if name == "Sheep" {
                *colours.entry(r.v(5).i()).or_default() += 1;
            }
            *kinds.entry(name).or_default() += 1;
        }
        (kinds, colours)
    };
    let (kinds, colours) = count("worlddefault.golden");
    eprintln!("default (original server): {kinds:?}, sheep colours {colours:?}");
    assert_eq!(kinds.get("Cow"), None, "no cow in the default world's whole spawn area");
    assert!(kinds["Pig"] > kinds["Sheep"] * 4, "pigs outnumber sheep four to one although the sheep's weight is higher");
    assert!(colours.values().sum::<usize>() - colours[&0] <= 1, "one coloured sheep at most among {colours:?}");
    let (kinds, colours) = count("worldlarge.golden");
    eprintln!("large biomes (original server): {kinds:?}, sheep colours {colours:?}");
    assert_eq!(colours.keys().copied().collect::<Vec<_>>(), vec![0], "every sheep white");
    assert!(kinds["Chicken"] > 5 * kinds["Pig"]);
    // ours, animal for animal
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut ours = std::collections::BTreeMap::<&str, usize>::new();
    for a in &started.world.spawned_animals {
        *ours.entry(a.0).or_default() += 1;
    }
    let want = count("worlddefault.golden").0;
    assert_eq!(ours.iter().map(|(k, v)| (k.to_string(), *v)).collect::<std::collections::BTreeMap<_, _>>(), want);
}

/// Seed 4 with structures: a mushroom island (mooshrooms), desert, ocean, plains (horses).
#[test]
fn population_with_structures_matches_oracle_seed4() {
    let n = check_world_with("worldseed4s.golden", 4, WorldGeneratorType::Default, true);
    eprintln!("population: {n} saved chunks identical (seed 4, with structures)");
}

/// Worlds with temples in their spawn areas (structures on): a witch hut (seed 2), a jungle temple with its
/// redstone (seed 53), a desert pyramid (seed 38).
#[test]
fn population_with_temples_matches_oracle() {
    for (file, seed, what) in [
        ("worldseed2.golden", 2, "witch hut"),
        ("worldseed53.golden", 53, "jungle temple"),
        ("worldseed38.golden", 38, "desert pyramid"),
    ] {
        let n = check_world_with(file, seed, WorldGeneratorType::Default, true);
        eprintln!("population: {n} saved chunks identical (seed {seed}, with structures: {what})");
    }
}

/// Worlds with villages at spawn (structures on): plains villages (seeds 3, 60) and desert villages (36, 138).
#[test]
fn population_with_villages_matches_oracle() {
    for (file, seed, what) in [
        ("worldseed3.golden", 3, "plains village"),
        ("worldseed60.golden", 60, "plains village"),
        ("worldseed36.golden", 36, "desert village"),
        ("worldseed138.golden", 138, "desert village"),
    ] {
        let n = check_world_with(file, seed, WorldGeneratorType::Default, true);
        eprintln!("population: {n} saved chunks identical (seed {seed}, with structures: {what})");
    }
}
