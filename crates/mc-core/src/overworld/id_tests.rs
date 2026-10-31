//! Block ids 128 and up in the configs (WG-B7 exactness fuzz, 250 cases): a cave rule of block 129, a deep ore of 136 and a stone-mix
//! entry of 155 generate (the raw chunk and the deep sections keep the ids as unsigned bytes).

use super::*;
use crate::chunk::Chunk;
use crate::deep_gen::DeepGenerator;
use mc_worldgen_config::{biome, BaseKind, CaveFace, CaveRule, DeepConfig, ExtraCarver, ExtraKind, OreDist, OreSpec, StoneMix};
use std::sync::Arc;

#[test]
fn a_cave_rule_of_block_129_generates() {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.layers.biome_table = vec![(biome::PLAINS, 1.0)];
    g.carvers.extra = vec![ExtraCarver { frequency: 1.0, rules: vec![CaveRule::new(129, CaveFace::Floor, 1.0, 1, 126)], ..ExtraCarver::new(ExtraKind::Cheese, false) }];
    let mut gen = OverworldGenerator::with_config(7, Arc::new(g));
    let mut total = 0;
    for cx in -2..2 {
        for cz in -2..2 {
            let raw = gen.generate(cx, cz);
            let c = Chunk::from_blocks(&raw.blocks, cx, cz, true);
            for x in 0..16 {
                for z in 0..16 {
                    total += (0..128).filter(|&y| c.get_block(x, y, z) == 129).count();
                }
            }
        }
    }
    assert!(total > 0, "the cave floors are block 129 ({total})");
}

#[test]
fn a_deep_ore_of_136_and_a_stone_mix_of_155_generate() {
    let d = DeepConfig {
        ores: vec![OreSpec { block: 136, size: 8, count: 20.0, min_y: -120, max_y: -10, dist: OreDist::Linear, curve: None, exposure: None }],
        stone_mix: vec![StoneMix::new(155, 0.5, 16.0, -120, -10)],
        ..DeepConfig::default()
    };
    let g = DeepGenerator::new(99, &d, -128);
    let (mut ore, mut mix) = (0, 0);
    for cx in -1..2 {
        for cz in -1..2 {
            for (_, s) in g.sections(cx, cz, true) {
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            match s.get_block(x, y, z) {
                                136 => ore += 1,
                                155 => mix += 1,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(ore > 0 && mix > 0, "ore {ore}, stone mix {mix}");
}
