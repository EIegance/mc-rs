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
