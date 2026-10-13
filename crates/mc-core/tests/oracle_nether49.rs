//! Differential test (D158): the Nether of world seed 49 (a large fortress with blaze spawners, nether wart farms, castle
//! entrances, balconies and stairs - the pieces the seed-42 test of `oracle_nether.rs` may not reach), generated and populated
//! by the server (worldnetherpop49.golden, ServerProbe mode "netherworld"): chunks -10..10 loaded in order, the Nether's
//! World.random pinned; every saved chunk compared byte for byte (entities masked).

use mc_golden::load;

#[test]
fn nether_world_49_matches_oracle() {
    use mc_core::nbt::{self, Nbt, NbtCompound};
    let records = load("worldnetherpop49.golden");
    let mut world = mc_core::world::World::new(false);
    world.yeets_water = true;
    world.source = Some(Box::new(mc_core::world::ChunkSource::new_nether(49)));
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
    assert!(golden.len() > 400);
    assert!(bad.is_empty(), "{} of {} chunks differ, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(12)]);
    eprintln!("nether 49: {} saved chunks identical (generated, populated, fortress)", golden.len());
}
