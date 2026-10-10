//! Differential test: overworld chunk generation (terrain shape, surface, caves, ravines) vs. the original game
//! (oracle/golden/terrain.golden). Each stage is compared by `Arrays.hashCode(byte[])`; some chunks in full.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{OverworldGenerator, CHUNK_BLOCKS};
use mc_golden::load;

const TYPES: [WorldGeneratorType; 3] =
    [WorldGeneratorType::Default, WorldGeneratorType::LargeBiomes, WorldGeneratorType::Default11];

/// `java.util.Arrays.hashCode(byte[])` (bytes are signed in Java).
fn java_hash(a: &[u8]) -> i32 {
    a.iter().fold(1i32, |h, &v| h.wrapping_mul(31).wrapping_add(v as i8 as i32))
}

const STAGES: [&str; 4] = ["terrain", "surface", "caves", "ravines"];

/// Replays one golden file; returns (chunks compared by stage hash, full block arrays compared).
fn replay(file: &str) -> (usize, usize) {
    let records = load(file);
    let mut generator: Option<((i64, i32), OverworldGenerator)> = None;
    let (mut chunks, mut full) = (0, 0);
    for r in &records {
        let key = (r.v(0).l(), r.v(1).i());
        if generator.as_ref().map(|g| g.0) != Some(key) {
            generator = Some((key, OverworldGenerator::new(key.0, TYPES[key.1 as usize])));
        }
        let g = &mut generator.as_mut().unwrap().1;
        let (cx, cz) = (r.v(2).i(), r.v(3).i());
        let ctx = format!("line {}: seed {} type {} chunk {cx},{cz}", r.line, key.0, key.1);
        let mut blocks = vec![0u8; CHUNK_BLOCKS];
        let mut hashes = [0i32; 4];
        let biomes = g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| hashes[stage] = java_hash(b));
        match r.op.as_str() {
            "chunk" => {
                for (k, h) in hashes.iter().enumerate() {
                    if *h != r.v(4 + k).i() {
                        panic!("{ctx}: differs after stage {} (first differing stage)", STAGES[k]);
                    }
                }
                let ids: Vec<u8> = biomes.iter().map(|&b| b as u8).collect();
                assert_eq!(&ids[..], r.bytes(8), "{ctx}: biome ids");
                chunks += 1;
            }
            "chunkfull" => {
                let want = r.bytes(4);
                if let Some(k) = (0..CHUNK_BLOCKS).find(|&k| blocks[k] != want[k]) {
                    panic!(
                        "{ctx}: block at x {} z {} y {}: got {} want {}",
                        k >> 11,
                        (k >> 7) & 15,
                        k & 127,
                        blocks[k],
                        want[k]
                    );
                }
                full += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    (chunks, full)
}

#[test]
fn terrain_matches_oracle() {
    let (chunks, full) = replay("terrain.golden");
    assert_eq!((chunks, full), (210, 63));
    eprintln!("terrain: {chunks} chunks (4 stages each) + {full} full block arrays identical");
}

/// One chunk centred on each overworld biome per seed/type (surface rules of every biome).
#[test]
fn terrain_per_biome_matches_oracle() {
    let (chunks, _) = replay("terrainbiomes.golden");
    assert_eq!(chunks, 183);
    eprintln!("terrainbiomes: {chunks} biome-targeted chunks (4 stages each) identical");
}
