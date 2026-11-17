//! Per-biome cave and ravine amounts (Studio audit C, `BiomeDecorator::cave_amount` / `ravine_amount`): unset is vanilla byte for byte,
//! 0 is none, a column whose biome is unset keeps exactly the world's caves next to one that has its own amount, and more than 1 adds caves
//! without moving the vanilla ones.

use mc_core::overworld::{carve_chunk, carve_chunk_amounts, CarveAmounts, OverworldGenerator};
use mc_worldgen_config::*;
use std::sync::Arc;

const SEED: i64 = 20_261_117;
const STONE: u8 = 1;
const AIR: u8 = 0;
const PLAINS: i32 = 1;
const FOREST: i32 = 4;

/// The chunks the tests carve (enough of them that caves and ravines both show up).
fn chunks() -> impl Iterator<Item = (i32, i32)> {
    (-5..5).flat_map(|x| (-5..5).map(move |z| (x, z)))
}

fn with_amounts(edit: impl Fn(&mut BiomeDecorator)) -> GenConfig {
    let mut c = GenConfig::default();
    c.decorators.iter_mut().for_each(edit);
    c
}

fn decorator(c: &mut GenConfig, biome: i32) -> &mut BiomeDecorator {
    c.decorators.iter_mut().find(|d| d.biome == biome).expect("a vanilla row")
}

/// Plains in the west half of the chunk (x < 8), forest in the east (index `x | z << 4`).
fn half_and_half() -> [i32; 256] {
    let mut ids = [PLAINS; 256];
    for (i, id) in ids.iter_mut().enumerate() {
        if i & 15 >= 8 {
            *id = FOREST;
        }
    }
    ids
}

/// Carves an all-stone chunk with the vanilla carvers (no amounts) or with a config's amounts.
fn carve(cfg: Option<&GenConfig>, cx: i32, cz: i32, biomes: &[i32; 256]) -> Vec<u8> {
    let mut b = vec![STONE; 256 * 128];
    let k = CarverConfig::default();
    match cfg {
        None => carve_chunk(SEED, &k, cx, cz, &mut b, biomes, &Default::default(), &mut |_, _| {}),
        Some(c) => {
            let a = CarveAmounts::of(c);
            let _ = carve_chunk_amounts(SEED, &k, a.as_ref(), &[], cx, cz, &mut b, biomes, &Default::default(), &mut |_, _| {});
        }
    }
    b
}

/// The cells of column (x, z) (the array is `x << 11 | z << 7 | y`).
fn column(b: &[u8], x: usize, z: usize) -> &[u8] {
    let at = (x * 16 + z) * 128;
    &b[at..at + 128]
}

fn air(b: &[u8]) -> usize {
    b.iter().filter(|&&v| v != STONE).count()
}

#[test]
fn unset_amounts_and_amounts_of_one_are_vanilla_byte_for_byte() {
    // no key set: no table, the content hash is the pinned vanilla one
    let plain = GenConfig::default();
    assert!(CarveAmounts::of(&plain).is_none());
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    // every biome set to 1: a table, but every chunk takes the vanilla path; the generator's chunks are the same
    let ones = with_amounts(|d| {
        d.cave_amount = Some(1.0);
        d.ravine_amount = Some(1.0);
    });
    assert!(CarveAmounts::of(&ones).is_some());
    let mut a = OverworldGenerator::with_config(SEED, Arc::new(plain));
    let mut b = OverworldGenerator::with_config(SEED, Arc::new(ones.clone()));
    for (cx, cz) in [(0, 0), (3, -2), (-7, 5), (12, 12)] {
        assert_eq!(a.generate(cx, cz).blocks, b.generate(cx, cz).blocks, "chunk {cx} {cz}");
    }
    for (cx, cz) in chunks() {
        assert_eq!(carve(Some(&ones), cx, cz, &half_and_half()), carve(None, cx, cz, &half_and_half()), "chunk {cx} {cz}");
    }
}

#[test]
fn zero_is_none() {
    let none = with_amounts(|d| {
        d.cave_amount = Some(0.0);
        d.ravine_amount = Some(0.0);
    });
    let mut vanilla_air = 0;
    for (cx, cz) in chunks() {
        let b = carve(Some(&none), cx, cz, &half_and_half());
        assert_eq!(air(&b), 0, "chunk {cx} {cz}: nothing carved");
        vanilla_air += air(&carve(None, cx, cz, &half_and_half()));
    }
    assert!(vanilla_air > 1000, "the vanilla carvers carve in these chunks ({vanilla_air})");
    // caves 0 alone: the ravines stay exactly the world's (the vanilla ravine carver with caves switched off)
    let no_caves = with_amounts(|d| d.cave_amount = Some(0.0));
    let k = CarverConfig { caves: CaveConfig { enabled: false, ..CaveConfig::default() }, ..CarverConfig::default() };
    for (cx, cz) in chunks() {
        let mut want = vec![STONE; 256 * 128];
        carve_chunk(SEED, &k, cx, cz, &mut want, &[PLAINS; 256], &Default::default(), &mut |_, _| {});
        assert_eq!(carve(Some(&no_caves), cx, cz, &[PLAINS; 256]), want, "chunk {cx} {cz}");
    }
}

#[test]
fn an_unset_biome_keeps_the_world_caves_next_to_one_with_its_own_amount() {
    let ids = half_and_half();
    for amount in [0.0, 0.5, 2.0, 3.5] {
        let mut cfg = GenConfig::default();
        decorator(&mut cfg, FOREST).cave_amount = Some(amount);
        decorator(&mut cfg, FOREST).ravine_amount = Some(amount);
        let (mut forest_own, mut forest_vanilla) = (0, 0);
        for (cx, cz) in chunks() {
            let own = carve(Some(&cfg), cx, cz, &ids);
            let vanilla = carve(None, cx, cz, &ids);
            for x in 0..16 {
                for z in 0..16 {
                    if x < 8 {
                        // plains: unset = the world's caves, cell for cell
                        assert_eq!(column(&own, x, z), column(&vanilla, x, z), "amount {amount}, chunk {cx} {cz}, column {x} {z}");
                    } else {
                        forest_own += air(column(&own, x, z));
                        forest_vanilla += air(column(&vanilla, x, z));
                    }
                }
            }
        }
        match amount {
            a if a == 0.0 => assert_eq!(forest_own, 0, "0 = none"),
            a if a < 1.0 => assert!(forest_own < forest_vanilla, "{a}: fewer ({forest_own} vs {forest_vanilla})"),
            a => assert!(forest_own > forest_vanilla, "{a}: more ({forest_own} vs {forest_vanilla})"),
        }
    }
}

#[test]
fn more_than_one_keeps_every_vanilla_cell_and_adds_others() {
    // amount 2: pass 0 is the vanilla carver unmasked, the extra pass only adds air
    let two = with_amounts(|d| {
        d.cave_amount = Some(2.0);
        d.ravine_amount = Some(2.0);
    });
    let mut added = 0;
    for (cx, cz) in chunks() {
        let more = carve(Some(&two), cx, cz, &[PLAINS; 256]);
        let vanilla = carve(None, cx, cz, &[PLAINS; 256]);
        for (i, (&m, &v)) in more.iter().zip(&vanilla).enumerate() {
            if v != STONE {
                assert_eq!(m, v, "chunk {cx} {cz}, cell {i}: a vanilla cell is kept");
            }
            added += (v == STONE && m != STONE) as usize;
        }
        // (it carves only air and lava, as vanilla does)
        assert!(more.iter().all(|&m| m == STONE || m == AIR || m == 10 || m == 11));
    }
    assert!(added > 1000, "the extra pass carves ({added})");
}

#[test]
fn the_generator_reads_the_amounts_of_the_config() {
    // a whole world with caves and ravines off by biome amount equals one with the carvers switched off
    let none = with_amounts(|d| {
        d.cave_amount = Some(0.0);
        d.ravine_amount = Some(0.0);
    });
    let off = GenConfig {
        carvers: CarverConfig { caves: CaveConfig { enabled: false, ..CaveConfig::default() }, ravines: RavineConfig { enabled: false, ..RavineConfig::default() }, ..CarverConfig::default() },
        ..GenConfig::default()
    };
    let mut a = OverworldGenerator::with_config(SEED, Arc::new(none));
    let mut b = OverworldGenerator::with_config(SEED, Arc::new(off));
    for (cx, cz) in [(0, 0), (1, 1), (-4, 6)] {
        assert_eq!(a.generate(cx, cz).blocks, b.generate(cx, cz).blocks, "chunk {cx} {cz}");
    }
}
