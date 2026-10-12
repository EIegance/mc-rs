//! Nether raw generation against the original (worldnether.golden, NetherProbe): `NetherChunkGenerator.getChunk` -
//! terrain, surfaces and nether caves - for 169 chunks around (0, 0) and 5 far ones, block for block.

use mc_core::nether::NetherGenerator;
use mc_golden::load;

#[test]
fn nether_raw_chunks_match_oracle() {
    let records = load("worldnether.golden");
    let mut gen = NetherGenerator::new(42);
    let mut n = 0;
    for r in records.iter().filter(|r| r.op == "netherraw") {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let want = r.bytes(2);
        let got = gen.generate(cx, cz);
        if let Some(i) = (0..32768).find(|&i| got[i] != want[i]) {
            panic!("chunk ({cx}, {cz}): first difference at x {} z {} y {}: vanilla {}, port {}", i >> 11, (i >> 7) & 15, i & 127, want[i], got[i]);
        }
        n += 1;
    }
    eprintln!("nether: {n} raw chunks identical");
    assert_eq!(n, 174);
}

fn children(c: &mc_core::nbt::NbtCompound) -> Vec<String> {
    match c.get("Children") {
        Some(mc_core::nbt::Nbt::List(l)) => l.elements.iter().map(|e| format!("{e:?}")).collect(),
        _ => vec![],
    }
}

fn compare(what: &str, ours: &mc_core::nbt::NbtCompound, golden: &[u8]) {
    let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), ours).unwrap();
    if bytes != golden {
        let theirs = mc_core::nbt::read(golden).unwrap().compound;
        let (a, b) = (children(ours), children(&theirs));
        let k = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        panic!(
            "{what}: {} vs {} pieces, first difference at piece {k}\n ours:   {}\n golden: {}",
            a.len(),
            b.len(),
            a.get(k).map_or("-", |v| v.as_str()),
            b.get(k).map_or("-", |v| v.as_str())
        );
    }
}

/// Fortress starts from a seeded Random at chunks anywhere: the layout as NBT bytes and the Random's state after.
#[test]
fn fortress_layouts_from_seeds_match_oracle() {
    let mut n = 0;
    for r in load("worldnether.golden").iter().filter(|r| r.op == "structlayout") {
        let (seed, cx, cz) = (r.v(1).l(), r.v(2).i(), r.v(3).i());
        let random = mc_jvm::JavaRandom::new(seed);
        let s = mc_core::structure::fortress::create_start(&random, cx, cz);
        compare(&format!("line {}: fortress seed {seed} at {cx},{cz}", r.line), &s.to_nbt(cx, cz), r.bytes(4));
        assert_eq!(random.next_long(), r.v(5).l(), "line {}: Random after the fortress start", r.line);
        n += 1;
    }
    assert_eq!(n, 300);
    eprintln!("nether: {n} seeded fortress starts identical (pieces, data, Random after)");
}

/// A fresh fortress feature over chunks -40..40 as getChunk calls it: every start, in the HashMap's order.
#[test]
fn fortress_starts_match_oracle() {
    use mc_core::structure::{StartContext, StartKind, StructureFeature};
    let records = load("worldnether.golden");
    let mut feature = StructureFeature::new(StartKind::Fortress);
    // the fortress reads neither biomes nor the world's Random
    let mut biome_source = mc_core::biome_source::BiomeSource::new(42, mc_core::biome_layer::WorldGeneratorType::Default);
    let world_random = mc_jvm::JavaRandom::new(0);
    let mut ctx = StartContext { seed: 42, biome_source: &mut biome_source, world_random: &world_random };
    for cx in -40..=40 {
        for cz in -40..=40 {
            feature.generate(42, cx, cz, &mut ctx);
        }
    }
    let count = records.iter().find(|r| r.op == "structmap").unwrap().v(1).i() as usize;
    let golden: Vec<_> = records.iter().filter(|r| r.op == "structstart").collect();
    let order = feature.in_map_order();
    assert_eq!(order.len(), count, "number of fortress starts");
    for (r, &i) in golden.iter().zip(order.iter()) {
        let s = &feature.starts[i];
        assert_eq!((s.chunk_x, s.chunk_z), (r.v(1).i(), r.v(2).i()), "fortress map order");
        compare(&format!("fortress start at chunk {},{}", s.chunk_x, s.chunk_z), &s.to_nbt(s.chunk_x, s.chunk_z), r.bytes(3));
    }
    assert!(count > 0);
    eprintln!("nether: {count} fortress starts identical (pieces, bounds, data, map order)");
}

/// The Nether generated and populated by the server (worldnetherpop.golden, ServerProbe mode "netherworld"): chunks
/// -10..10 loaded in order (x outer) through the chunk cache, the Nether's World.random pinned; every saved chunk -
/// terrain, caves, fortress pieces, lava pockets, fire, glowstone, mushrooms, quartz, light, scheduled ticks - compared
/// byte for byte (entities masked).
#[test]
fn nether_world_matches_oracle() {
    use mc_core::nbt::{self, Nbt, NbtCompound};
    let records = load("worldnetherpop.golden");
    let mut world = mc_core::world::World::new(false);
    world.yeets_water = true;
    world.source = Some(Box::new(mc_core::world::ChunkSource::new_nether(42)));
    let seed = records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
    world.random.set_seed(seed);
    for cx in -10..=10 {
        for cz in -10..=10 {
            world.load_chunk(cx, cz);
        }
    }
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    let golden: Vec<_> = records.iter().filter(|r| r.op == "netherchunk").collect();
    let mut bad = Vec::new();
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let time = root.get_compound("Level").unwrap().get_long("LastUpdate").unwrap();
        let Some(c) = world.chunk(cx, cz) else {
            bad.push((cx, cz, "missing".to_string()));
            continue;
        };
        let ours = c.write_nbt(time, false, &ticks);
        let mut ours_root = NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours.clone()));
        if nbt::write_ref(&mc_jvm::JString::from(""), &ours_root).unwrap() != r.bytes(2) {
            let theirs = root.get_compound("Level").unwrap();
            let keys: Vec<String> = ["Sections", "HeightMap", "TileEntities", "TileTicks", "TerrainPopulated", "Biomes", "LightPopulated"]
                .iter()
                .filter(|k| format!("{:?}", ours.get(k)) != format!("{:?}", theirs.get(k)))
                .map(|k| k.to_string())
                .collect();
            bad.push((cx, cz, keys.join(",")));
        }
    }
    // what the area holds (so the comparison is known to cover the population features and the fortress)
    let mut counts = std::collections::BTreeMap::new();
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..128 {
                    let id = world.get_block(cx * 16 + x, y, cz * 16 + z);
                    if matches!(id, 112 | 113 | 114 | 89 | 153 | 51 | 10 | 39 | 40 | 52 | 54 | 88 | 115) {
                        *counts.entry(id).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    eprintln!("nether: blocks in the area (nether brick 112, fence 113, stairs 114, glowstone 89, quartz 153, fire 51, flowing lava 10, mushrooms 39/40, spawner 52, chest 54, soul sand 88, wart 115): {counts:?}");
    assert!(golden.len() > 400);
    assert!(bad.is_empty(), "{} of {} chunks differ, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(8)]);
    eprintln!("nether: {} saved chunks identical (generated, populated, fortress)", golden.len());
}
