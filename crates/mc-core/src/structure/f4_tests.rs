//! WG-F4: the structures a custom biome may start (`BandBiome::structures`). The biome is forced over the whole area (the Studio's slice hook), so every
//! start is judged in it; a custom biome without the flags starts none (as before F4).

use super::*;
use crate::biome_layer::WorldGeneratorType;
use crate::world::{ChunkSource, World};
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomeStructures, ForceBiome, GenConfig};
use std::sync::Arc;

const SEED: i64 = 20261029;
const CUSTOM: i32 = 40;

fn config(flags: BiomeStructures, kind: BiomeKind) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "glade".into();
    b.id = CUSTOM;
    b.title = "glade".into();
    b.kind = kind;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = CUSTOM;
    b.decorator.kind = kind;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.1);
    b.structures = flags;
    c.band_biomes.push(b);
    c.layers.test_bed = Some(ForceBiome { biome: CUSTOM, cx: 0, cz: 0, radius: 1 << 24 });
    // small regions so a few chunks hold several starts
    c.structures.village_distance = 10;
    c.structures.village_gap = 3;
    c.structures.temple_distance = 10;
    c.structures.temple_gap = 3;
    c.structures.mineshaft = false;
    c.structures.stronghold = false;
    c
}

/// Generates 17 x 17 chunks and returns (valid village starts, [desert pyramids, jungle temples, witch huts]).
fn starts(cfg: GenConfig) -> (usize, [usize; 3]) {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let mut w = World::new(true);
            w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, Arc::new(cfg))));
            w.seed_unpinned(SEED);
            for cx in -8..=8 {
                for cz in -8..=8 {
                    w.load_chunk(cx, cz);
                }
            }
            let mut villages = 0;
            let mut temples = [0; 3];
            for f in w.source.as_ref().unwrap().structures.iter().flatten() {
                for s in f.starts.iter().filter(|s| s.is_valid()) {
                    match (f.kind, s.pieces.first()) {
                        (StartKind::Village, _) => villages += 1,
                        (StartKind::Temple, Some(Piece::Temple(p))) => match p.kind {
                            temple::Kind::DesertPyramid => temples[0] += 1,
                            temple::Kind::JungleTemple => temples[1] += 1,
                            temple::Kind::WitchHut => temples[2] += 1,
                        },
                        _ => {}
                    }
                }
            }
            (villages, temples)
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_custom_biome_starts_no_village_or_temple_unless_it_is_switched_on() {
    let off = starts(config(BiomeStructures::default(), BiomeKind::Forest));
    assert_eq!(off, (0, [0, 0, 0]), "no flags: none (as before F4)");
    let village = starts(config(BiomeStructures { villages: true, ..Default::default() }, BiomeKind::Forest));
    assert!(village.0 > 0, "villages {village:?}");
    assert_eq!(village.1, [0, 0, 0], "a village flag starts no temple");
    let desert = starts(config(BiomeStructures { desert_temple: true, ..Default::default() }, BiomeKind::Desert));
    assert!(desert.1[0] > 0 && desert.1[1] == 0 && desert.1[2] == 0 && desert.0 == 0, "{desert:?}");
    let jungle = starts(config(BiomeStructures { jungle_temple: true, ..Default::default() }, BiomeKind::Jungle));
    assert!(jungle.1[1] > 0 && jungle.1[0] == 0 && jungle.1[2] == 0, "{jungle:?}");
    let witch = starts(config(BiomeStructures { witch_hut: true, ..Default::default() }, BiomeKind::Swamp));
    assert!(witch.1[2] > 0 && witch.1[0] == 0 && witch.1[1] == 0, "{witch:?}");
}

#[test]
fn a_biome_with_two_temple_kinds_starts_both_by_chunk() {
    let both = starts(config(BiomeStructures { desert_temple: true, witch_hut: true, ..Default::default() }, BiomeKind::Forest));
    assert!(both.1[0] > 0 && both.1[2] > 0 && both.1[1] == 0, "{both:?}");
}

#[test]
fn the_stronghold_search_may_move_a_position_into_a_flagged_biome() {
    fn positions(cfg: &GenConfig) -> Vec<(i32, i32)> {
        let mut source = crate::biome_source::BiomeSource::with_gen_config(SEED, cfg);
        let world_random = mc_jvm::JavaRandom::new(0);
        let mut ctx = StartContext { seed: SEED, biome_source: &mut source, world_random: &world_random };
        let mut spread = 3;
        stronghold_positions(&mut ctx, &mut spread, 3, 32.0, &CustomStarts::from_config(cfg).strongholds)
    }
    let plain = config(BiomeStructures::default(), BiomeKind::Forest);
    let flagged = config(BiomeStructures { strongholds: true, ..Default::default() }, BiomeKind::Forest);
    // the whole area is the custom biome: unflagged, no valid biome is found and the three ring positions stay; flagged, each moves within 112 blocks
    let (a, b) = (positions(&plain), positions(&flagged));
    assert_eq!(a.len(), 3);
    assert_ne!(a, b, "the flagged biome takes the search");
    // (the search draws from the same Random, so only the first position is comparable: the later ones follow a changed stream)
    assert!((a[0].0 - b[0].0).abs() <= 8 && (a[0].1 - b[0].1).abs() <= 8, "{:?} -> {:?}: within 112 blocks", a[0], b[0]);
}

#[test]
fn the_flag_lists_come_from_the_config() {
    let c = CustomStarts::from_config(&config(BiomeStructures { villages: true, jungle_temple: true, strongholds: true, ..Default::default() }, BiomeKind::Desert));
    assert_eq!((c.villages.clone(), c.jungle_temples.clone(), c.strongholds.clone()), (vec![(CUSTOM, true)], vec![CUSTOM], vec![CUSTOM]));
    assert!(c.desert_temples.is_empty() && c.witch_huts.is_empty());
    assert_eq!(CustomStarts::from_config(&GenConfig::default()), CustomStarts::default());
    // the stand-in biome of a custom biome with one temple kind is that kind's vanilla biome, for any chunk
    assert_eq!((c.temple_stand_in(CUSTOM, 5, 9), c.temple_stand_in(CUSTOM, -3, 77)), (21, 21));
    assert_eq!(c.temple_stand_in(1, 0, 0), 1, "a biome with no kind is left alone");
}
