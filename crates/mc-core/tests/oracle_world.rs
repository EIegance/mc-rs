//! Whole-world oracle checks (oracle/golden/world*.golden: the original dedicated server's spawn area after
//! generation + population, see ServerProbe). Population is not ported yet; these tests check what already is.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::nbt::{self, Nbt};
use mc_golden::load;

fn check_biomes(file: &str, seed: i64, generator_type: WorldGeneratorType) -> usize {
    let mut source = BiomeSource::new(seed, generator_type);
    let mut chunks = 0;
    for r in load(file).iter().filter(|r| r.op == "worldchunk") {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let level = root.get_compound("Level").expect("Level");
        assert_eq!((level.get_int("xPos"), level.get_int("zPos")), (Some(cx), Some(cz)));
        let stored = match level.get("Biomes") {
            Some(Nbt::ByteArray(b)) => b.clone(),
            other => panic!("chunk {cx},{cz}: Biomes {other:?}"),
        };
        let ids: Vec<u8> = source.get_biomes(cx * 16, cz * 16, 16, 16).iter().map(|&b| b as u8).collect();
        assert_eq!(stored, ids, "{file}: chunk {cx},{cz} biomes");
        chunks += 1;
    }
    chunks
}

/// Biome arrays of every chunk the original server saved equal our biome source for the world's seed/type.
#[test]
fn world_biomes_match_oracle() {
    let a = check_biomes("worlddefault.golden", 42, WorldGeneratorType::Default);
    let b = check_biomes("worldlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes);
    // 625 spawn-area chunks; the large-biomes world also keeps 3 chunks the spawn-point search loaded.
    assert_eq!((a, b), (625, 628));
    eprintln!("world: {} saved chunks' biome arrays identical", a + b);
}

/// level.dat of a freshly started world (`WorldData.writeNbt` after the spawn area is prepared): byte-identical to
/// the original server's, apart from `LastPlayed` (a wall-clock time the probe removes).
#[test]
fn new_level_dat_matches_oracle() {
    for (file, seed, name) in [("worlddefault.golden", 42i64, "default"), ("worldlarge.golden", -6214737271302233462, "largeBiomes")] {
        let records = load(file);
        let gold = records.iter().find(|r| r.op == "leveldat").expect("leveldat record");
        let golden = nbt::read(gold.bytes(0)).unwrap().compound;
        let data = golden.get_compound("Data").unwrap();
        let spawn = (data.get_int("SpawnX").unwrap(), data.get_int("SpawnY").unwrap(), data.get_int("SpawnZ").unwrap());
        let level = mc_core::level::NewLevel {
            seed,
            generator_name: name.into(),
            generator_options: String::new(),
            game_type: 0,
            map_features: true,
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
        let ours = nbt::write(&nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }).unwrap();
        assert!(ours == gold.bytes(0), "{file}: level.dat differs");
        // and the spawn point our server start-up computes is the one in it
        if file == "worlddefault.golden" {
            let started = mc_core::server::start(seed, WorldGeneratorType::Default);
            assert_eq!(started.spawn, spawn, "spawn point");
        }
    }
}
