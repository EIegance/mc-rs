//! Differential test: the Nether of world seed 49 on a server with "Generate Structures: OFF" (`generate-structures=false`).
//! `NetherChunkGenerator` ignores `mapFeaturesEnabled` (`getChunk`, `populateChunk` and `placeStructures` call `fortress` unconditionally),
//! so the fortress is still generated and populated; the overworld's flag changes nothing there. The Nether is made the way the server
//! makes it (`World::new_nether_of` from an overworld without structures); chunks -10..10 loaded in order, the Nether's World.random
//! pinned, every saved chunk compared byte for byte (entities masked) (worldnetherpop49nostruct.golden, ServerProbe mode "netherworld").

use mc_golden::load;

#[test]
fn nether_world_49_without_structures_matches_oracle() {
    use mc_core::nbt::{self, Nbt, NbtCompound};
    let records = load("worldnetherpop49nostruct.golden");
    let mut overworld = mc_core::world::World::new(true);
    overworld.source = Some(Box::new(mc_core::world::ChunkSource::new(49, mc_core::biome_layer::WorldGeneratorType::Default, false)));
    let seed = records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
    let mut world = mc_core::world::World::new_nether_of(&overworld, 49, seed);
    for cx in -10..=10 {
        for cz in -10..=10 {
            world.load_chunk(cx, cz);
        }
    }
    assert!(world.source.as_ref().unwrap().structure_start_count() > 0, "the fortress was made with Generate Structures off");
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
    eprintln!("nether 49 without structures: {} saved chunks identical (the fortress is generated anyway)", golden.len());
}
