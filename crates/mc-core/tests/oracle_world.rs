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
