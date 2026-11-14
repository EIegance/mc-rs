//! Whole-world acceptance tests of the superflat world type (F1-FLAT): a Rust dedicated-server start of a `level-type=FLAT` world
//! (spawn search with its 1000 steps, spawn area generated and populated by `FlatChunkGenerator`, the structures the
//! `generator-settings` name) against the original server's saved world (oracle/golden/worldflat*.golden, ServerProbe). Every saved
//! chunk is compared as NBT, byte for byte (entities masked in the golden), then level.dat, `World.random` after generation and the
//! villagers the villages spawned.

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
fn diagnose(gold: &NbtCompound, ours: &NbtCompound, _chunk: &Chunk) -> String {
    let mut out = Vec::new();
    let hm = |c: &NbtCompound| match c.get("HeightMap") {
        Some(Nbt::IntArray(v)) => v.clone(),
        _ => vec![],
    };
    if hm(gold) != hm(ours) {
        out.push("HeightMap".to_string());
    }
    for key in ["TerrainPopulated", "Biomes", "TileEntities", "TileTicks", "InhabitedTime", "LastUpdate"] {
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
                out.push(format!("section {y} {key}: {n} differ; first at local ({lx},{},{lz}) golden {} ours {}", ly + 16 * y as usize, a[i], b[i]));
            }
        }
    }
    out.join("; ")
}

/// FlatProbe's `worldchunkh` hash: FNV-1a over the chunk's NBT bytes.
fn fnv(b: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// The world of `options` (seed `seed`, structures on) against the golden `file`; returns the number of chunks compared.
fn check(file: &str, seed: i64, options: &str) -> usize {
    check_with(file, seed, options, true)
}

fn check_with(file: &str, seed: i64, options: &str, structures: bool) -> usize {
    let records = load(file);
    // (the chunks within 3 of the spawn chunk whole, the others - the spawn search's - as hashes)
    let golden: Vec<_> = records.iter().filter(|r| r.op == "worldchunk" || r.op == "worldchunkh").collect();
    let started = server::start_flat(seed, options, structures);
    let world = started.world;
    let order = world.source.as_ref().unwrap().load_order.len();
    eprintln!("{file}: spawn {:?}, {order} chunks generated", started.spawn);
    // the spawn point is level.dat's
    let level = records.iter().find(|r| r.op == "leveldat").expect("leveldat record");
    let gold_level = nbt::read(level.bytes(0)).unwrap().compound;
    let data = gold_level.get_compound("Data").unwrap();
    let spawn = (data.get_int("SpawnX").unwrap(), data.get_int("SpawnY").unwrap(), data.get_int("SpawnZ").unwrap());
    assert_eq!(started.spawn, spawn, "{file}: the spawn point");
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
        let chunk = world.chunk(cx, cz).unwrap();
        if r.op == "worldchunkh" {
            // (LastUpdate is the world time: 0 before any tick)
            let ours = chunk.write_nbt(0, true, &ticks);
            let mut ours_root = NbtCompound::new();
            ours_root.put("Level", Nbt::Compound(ours));
            let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
            if fnv(&bytes) != r.v(2).l() {
                bad.push(format!("chunk {cx},{cz} (hash only)"));
            }
            continue;
        }
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let level = root.get_compound("Level").expect("Level");
        let time = level.get_long("LastUpdate").unwrap();
        let ours = chunk.write_nbt(time, true, &ticks);
        let mut ours_root = NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours.clone()));
        let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
        if bytes != r.bytes(2) {
            bad.push(format!("chunk {cx},{cz}: {}", diagnose(level, &ours, chunk)));
        }
    }
    if !bad.is_empty() {
        let shown: Vec<_> = bad.iter().take(12).cloned().collect();
        panic!("{file}: {} of {} chunks differ:\n{}", bad.len(), golden.len(), shown.join("\n"));
    }
    // what the world holds (a golden without structures would prove little for the settings that name them)
    let (mut block_entities, mut populated) = (0, 0);
    let mut counts = std::collections::BTreeMap::<i32, usize>::new();
    for r in &golden {
        let c = world.chunk(r.v(0).i(), r.v(1).i()).unwrap();
        populated += c.terrain_populated as usize;
        block_entities += c.block_entities.iter().count();
        for s in c.sections.iter().flatten() {
            for &b in s.blocks.iter() {
                *counts.entry(b as i32).or_default() += 1;
            }
        }
    }
    let starts = world.source.as_ref().unwrap().structure_starts();
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for (k, _, _, valid) in &starts {
        if *valid {
            *kinds.entry(format!("{k:?}")).or_default() += 1;
        }
    }
    eprintln!("{file}: {populated} populated, {block_entities} block entities, {} pending ticks, valid structure starts {kinds:?}", ticks.len());
    // World.random after generation (reseeded by the village / temple start checks) and the villagers of the villages
    if let Some(state) = records.iter().find(|r| r.op == "worldrandom") {
        assert_eq!(world.random.internal_seed(), state.v(0).l(), "{file}: World.random after generation");
    }
    let want: Vec<(u64, u64, u64, i32)> =
        records.iter().filter(|r| r.op == "worldvillager").map(|r| (r.v(0).d_bits(), r.v(1).d_bits(), r.v(2).d_bits(), r.v(4).i())).collect();
    let ours: Vec<(u64, u64, u64, i32)> =
        world.spawned_villagers.iter().map(|&(x, y, z, p)| ((x as f64 + 0.5).to_bits(), (y as f64).to_bits(), (z as f64 + 0.5).to_bits(), p)).collect();
    if let Some(k) = (0..want.len().max(ours.len())).find(|&k| want.get(k) != ours.get(k)) {
        panic!("{file}: villager {k} differs: ours {:?}, golden {:?}", ours.get(k), want.get(k));
    }
    // the ender crystals and the dragon the End decorator of a biome-9 world adds (FlatProbe's worldendent), in the order they were added
    let want_end: Vec<(String, u64, u64, u64, u32)> = records
        .iter()
        .filter(|r| r.op == "worldendent")
        .map(|r| (match &r.tokens[0] { mc_golden::Token::Word(w) => w.clone(), t => panic!("{t:?}") }, r.v(1).d_bits(), r.v(2).d_bits(), r.v(3).d_bits(), r.v(4).f_bits()))
        .collect();
    let ours_end: Vec<(String, u64, u64, u64, u32)> =
        world.end_entities.iter().map(|(n, x, y, z, yaw)| (n.clone(), x.to_bits(), y.to_bits(), z.to_bits(), yaw.to_bits())).collect();
    assert_eq!(ours_end, want_end, "{file}: ender crystals and dragon");
    if !want_end.is_empty() {
        eprintln!("{file}: {} end entities identical", want_end.len());
    }
    // no animals: FlatChunkGenerator does not run NaturalSpawner.populateChunk
    assert!(records.iter().all(|r| r.op != "worldentity"), "{file}: the original's flat world made animals");
    assert!(world.spawned_animals.is_empty(), "{file}: animals in a flat world");
    // level.dat
    let level = mc_core::level::NewLevel {
        seed,
        generator_name: "flat".into(),
        generator_options: options.into(),
        game_type: 0,
        map_features: structures,
        spawn,
        level_name: "world".into(),
        hardcore: false,
        allow_commands: false,
        last_played: 0,
        size_on_disk: 0,
    };
    let mut root = level.to_nbt();
    let mut d = root.get_compound("Data").unwrap().copy();
    d.remove("LastPlayed");
    root.put("Data", Nbt::Compound(d));
    let ours_level = nbt::write(&nbt::NamedCompound { name: JString::new(), compound: root }).unwrap();
    assert!(ours_level == records.iter().find(|r| r.op == "leveldat").unwrap().bytes(0), "{file}: level.dat differs");
    eprintln!("flat: {file}: {} saved chunks identical ({} villagers), level.dat identical", golden.len(), ours.len());
    golden.len()
}

#[test]
fn flat_default_matches_oracle() {
    check("worldflat.golden", 42, "");
}

#[test]
fn flat_classic_string_matches_oracle() {
    check("worldflatcl.golden", 7, "2;7,2x3,2;1;village");
}

#[test]
fn flat_tunnelers_dream_matches_oracle() {
    check("worldflattun.golden", 42, "2;7,230x1,5x3,2;3;biome_1,dungeon,decoration,stronghold,mineshaft");
}

#[test]
fn flat_water_world_matches_oracle() {
    check("worldflatwater.golden", 42, "2;7,5x1,5x3,5x12,90x9;1;village,biome_1");
}

#[test]
fn flat_overworld_matches_oracle() {
    check("worldflatover.golden", 42, "2;7,59x1,3x3,2;1;village,biome_1,decoration,stronghold,mineshaft,dungeon,lake,lava_lake");
}

#[test]
fn flat_snowy_kingdom_matches_oracle() {
    check("worldflatsnow.golden", 42, "2;7,59x1,3x3,2,78;12;village,biome_1");
}

#[test]
fn flat_bottomless_pit_matches_oracle() {
    check("worldflatpit.golden", 42, "2;2x4,3x3,2;1;village,biome_1");
}

#[test]
fn flat_desert_matches_oracle() {
    check("worldflatdesert.golden", 42, "2;7,3x1,52x24,8x12;2;village,biome_1,decoration,stronghold,mineshaft,dungeon");
}

#[test]
fn flat_redstone_ready_matches_oracle() {
    check_with("worldflatred.golden", 42, "2;7,3x1,52x24;2;", false);
}

#[test]
fn flat_structure_options_match_oracle() {
    check(
        "worldflatx1.golden",
        5,
        "2;7,3x1,52x24,8x12;2;village(size=2 distance=10),biome_1(distance=9),mineshaft(chance=0.6),stronghold(distance=1.5 count=4 spread=2),dungeon,decoration,lava_lake",
    );
}

#[test]
fn flat_metadata_layers_match_oracle() {
    check("worldflatx2.golden", 11, "2;7,5x35:14,3x20,2x1,4x44:3,2x9,1x78:5;4;village(size=3),lake,decoration,biome_1");
}

#[test]
fn flat_clamped_layers_match_oracle() {
    check_with("worldflatx3.golden", 13, "1;3x2,60x0:5,300x1;21;lake,lava_lake,dungeon,decoration", false);
}

#[test]
fn flat_layers_only_string_matches_oracle() {
    check("worldflatx4.golden", 9, "7,2x3,2x12");
}

/// A superflat world of biome 9 (The End) with `decoration`: `Biome.decorate` is `EndIslandDecorator.decorate` (veins, an obsidian pillar with a
/// crystal on end stone, the dragon at chunk 0, 0), not the plant decorator.
#[test]
fn flat_end_biome_decoration_matches_oracle() {
    check_with("worldflatend.golden", 42, "2;7,2x3,121;9;decoration", false);
}

/// The same on a grass top (the pillar finds no end stone but still draws), with lakes and dungeons.
#[test]
fn flat_end_biome_grass_top_matches_oracle() {
    check_with("worldflatend2.golden", 17, "2;7,2x3,2;9;decoration,lake,dungeon", false);
}
