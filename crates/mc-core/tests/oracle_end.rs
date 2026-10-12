//! The End against the original (worldend.golden, ServerProbe mode "endworld"): raw chunks from a fresh
//! `TheEndChunkGenerator`, then the End generated and populated by the server (chunks -8..8 loaded in order, the End's
//! World.random pinned) - every saved chunk compared byte for byte (entities masked).

use mc_core::end::EndGenerator;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_golden::load;

#[test]
fn end_raw_chunks_match_oracle() {
    let records = load("worldend.golden");
    let mut gen = EndGenerator::new(42);
    let mut n = 0;
    for r in records.iter().filter(|r| r.op == "endraw") {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let want = r.bytes(2);
        let got = gen.generate(cx, cz);
        if let Some(i) = (0..32768).find(|&i| got[i] != want[i]) {
            panic!("chunk ({cx}, {cz}): first difference at x {} z {} y {}: vanilla {}, port {}", i >> 11, (i >> 7) & 15, i & 127, want[i], got[i]);
        }
        n += 1;
    }
    assert_eq!(n, 10);
    eprintln!("end: {n} raw chunks identical");
}

#[test]
fn end_world_matches_oracle() {
    let records = load("worldend.golden");
    let mut world = mc_core::world::World::new(false);
    world.source = Some(Box::new(mc_core::world::ChunkSource::new_end(42)));
    let seed = records.iter().find(|r| r.op == "endrandom").expect("endrandom").v(0).l();
    world.random.set_seed(seed);
    for cx in -8..=8 {
        for cz in -8..=8 {
            world.load_chunk(cx, cz);
        }
    }
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    let golden: Vec<_> = records.iter().filter(|r| r.op == "endchunk").collect();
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
            let keys: Vec<String> = ["Sections", "HeightMap", "TileEntities", "TileTicks", "TerrainPopulated", "Biomes"]
                .iter()
                .filter(|k| format!("{:?}", ours.get(k)) != format!("{:?}", theirs.get(k)))
                .map(|k| k.to_string())
                .collect();
            bad.push((cx, cz, keys.join(",")));
        }
    }
    let obsidian = golden
        .iter()
        .map(|r| {
            let (cx, cz) = (r.v(0).i(), r.v(1).i());
            let mut n = 0;
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        if world.get_block(cx * 16 + x, y, cz * 16 + z) == 49 {
                            n += 1;
                        }
                    }
                }
            }
            n
        })
        .sum::<i32>();
    eprintln!("end: {} obsidian blocks, population entities {:?}", obsidian, world.end_entities.iter().map(|e| &e.0).collect::<Vec<_>>());
    assert!(bad.is_empty(), "{} of {} chunks differ, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(8)]);
    assert!(golden.len() > 200 && obsidian > 0);
    eprintln!("end: {} saved chunks identical (terrain, pillars, light, height maps)", golden.len());
}
