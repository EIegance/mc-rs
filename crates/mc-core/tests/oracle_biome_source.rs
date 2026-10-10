//! Differential tests: the Biome table and BiomeSource vs. the original game (oracle/golden/biomesrc.golden).

use mc_core::biome::Biome;
use mc_core::biome_layer::biome::*;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::{BiomeSource, SPAWN_BIOMES};
use mc_golden::load;
use mc_jvm::JavaRandom;

const TYPES: [WorldGeneratorType; 3] =
    [WorldGeneratorType::Default, WorldGeneratorType::LargeBiomes, WorldGeneratorType::Default11];

/// The lists the probe queried, in its order.
fn lists() -> Vec<Vec<i32>> {
    vec![
        SPAWN_BIOMES.to_vec(),
        vec![PLAINS, DESERT],
        vec![
            DESERT,
            FOREST,
            EXTREME_HILLS,
            SWAMPLAND,
            TAIGA,
            ICE_PLAINS,
            ICE_MOUNTAINS,
            DESERT_HILLS,
            FOREST_HILLS,
            EXTREME_HILLS_EDGE,
            JUNGLE,
            JUNGLE_HILLS,
        ],
        vec![OCEAN],
    ]
}

#[test]
fn biome_table_matches_oracle() {
    let mut seen = 0;
    for r in load("biomesrc.golden").iter().filter(|r| r.op == "biome") {
        let b = Biome::by_id(r.v(0).i()).unwrap_or_else(|| panic!("line {}: missing biome", r.line));
        let name: Vec<u16> = b.name.encode_utf16().collect();
        assert_eq!(r.units(1), &name[..], "line {}: name", r.line);
        let floats = [b.base_height, b.height_variation, b.temperature, b.downfall];
        for (k, f) in floats.iter().enumerate() {
            assert_eq!(f.to_bits(), r.v(2 + k).f_bits(), "line {}: {} field {k}", r.line, b.name);
        }
        assert_eq!(b.surface_block as i32, r.v(6).i(), "line {}: surface", r.line);
        assert_eq!(b.subsurface_block as i32, r.v(7).i(), "line {}: subsurface", r.line);
        assert_eq!(b.is_snowy(), r.v(8).z(), "line {}", r.line);
        assert_eq!(b.is_rainy(), r.v(9).z(), "line {}", r.line);
        assert_eq!(b.scaled_temperature(), r.v(10).i(), "line {}", r.line);
        assert_eq!(b.scaled_downfall(), r.v(11).i(), "line {}", r.line);
        assert_eq!(b.is_humid(), r.v(12).z(), "line {}", r.line);
        seen += 1;
    }
    assert_eq!(seen, 23);
}

#[test]
fn biome_source_matches_oracle() {
    let lists = lists();
    let mut sources: Vec<((i64, i32), BiomeSource)> = Vec::new();
    let mut checked = 0;
    for r in load("biomesrc.golden").iter().filter(|r| r.op != "biome") {
        let key = (r.v(0).l(), r.v(1).i());
        if sources.last().map(|s| s.0) != Some(key) {
            sources.push((key, BiomeSource::new(key.0, TYPES[key.1 as usize])));
        }
        let src = &mut sources.last_mut().unwrap().1;
        let (x, z) = (r.v(2).i(), r.v(3).i());
        let ctx = format!("line {}: {} seed {} type {}", r.line, r.op, key.0, key.1);
        match r.op.as_str() {
            "temps" | "downfalls" => {
                let (sx, sz) = (r.v(4).i(), r.v(5).i());
                let got =
                    if r.op == "temps" { src.get_temperatures(x, z, sx, sz) } else { src.get_downfalls(x, z, sx, sz) };
                let got: Vec<u32> = got.iter().map(|f| f.to_bits()).collect();
                let want: Vec<u32> = r.section("out").iter().map(|v| v.f_bits()).collect();
                assert_eq!(got, want, "{ctx}");
            }
            "noisebiomes" | "biomes" => {
                let (sx, sz) = (r.v(4).i(), r.v(5).i());
                let got = if r.op == "noisebiomes" {
                    src.get_noise_biomes(x, z, sx, sz)
                } else {
                    src.get_biomes(x, z, sx, sz)
                };
                let want: Vec<i32> = r.section("out").iter().map(|v| v.i()).collect();
                assert_eq!(got, want, "{ctx}");
            }
            "biome1" => assert_eq!(src.get_biome(x, z).id, r.v(4).i(), "{ctx}"),
            "within" => {
                let list = &lists[r.v(5).i() as usize];
                assert_eq!(src.is_biome_within(x, z, r.v(4).i(), list), r.v(6).z(), "{ctx}");
            }
            "find" => {
                let list = &lists[r.v(5).i() as usize];
                let mut rnd = JavaRandom::new(r.v(6).l());
                let got = src.find_biome(x, z, r.v(4).i(), list, &mut rnd);
                let want = if r.v(7).z() { Some((r.v(8).i(), r.v(9).i())) } else { None };
                assert_eq!(got, want, "{ctx}");
                assert_eq!(rnd.next_long(), r.v(10).l(), "{ctx}: random consumption");
            }
            other => panic!("unknown op {other}"),
        }
        checked += 1;
    }
    eprintln!("biomesrc: {checked} records identical");
    assert!(checked > 1000);
}
