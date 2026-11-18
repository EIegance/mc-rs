use std::sync::Arc;

use super::*;
use crate::biome_layer::WorldGeneratorType;
use crate::deep_gen::{sections_hash, DeepGenerator, FNV_BASIS};
use crate::structure::custom::TestBed;
use crate::structure::StartContext;
use crate::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::DeepConfig;

/// The seed of the screenshots' world (STRUCTURES-1.md).
const DOC_SEED: i64 = 20261112;

#[test]
fn every_builtin_ruin_parses_and_fits_its_limits() {
    assert_eq!(surface_set().len(), 4);
    assert_eq!(deep_set().len(), 4);
    for p in surface_set().iter().chain(deep_set()) {
        let (w, h, l) = p.dims(0);
        assert!(w <= 16 && l <= 16 && h <= 10, "{}: {w} x {h} x {l}", p.key);
        assert!(p.key.starts_with("builtin:"));
        assert_eq!(p.def.void_block, VOID as i32);
    }
    for p in deep_set() {
        let (w, _, l) = p.dims(0);
        assert!(w as usize <= MAX_DEEP_SIDE && l as usize <= MAX_DEEP_SIDE);
        assert_eq!(p.def.standalone.rarity, mc_content::structures::RarityMode::Chance);
        assert!(!p.def.loot_table.is_empty());
    }
    let tiles = |key: &str| surface_set().iter().chain(deep_set()).find(|p| p.key == key).unwrap().variant(0, false).tiles.len();
    assert_eq!(tiles("builtin:sunken_courtyard"), 1);
    assert_eq!(tiles("builtin:miners_camp"), 2);
    assert_eq!(tiles("builtin:deep_crypt"), 2, "a chest and a spawner");
    assert_eq!(tiles("builtin:overgrown_well"), 1);
    assert!((0.005..0.02).contains(&deep_chance()), "{}", deep_chance());
}

#[test]
fn the_text_format_reports_ragged_rows_and_unknown_cells() {
    assert!(parse_text("palette\n# = 98\nlayer\n##\n#\n").unwrap_err().contains("cells"));
    assert!(parse_text("palette\n# = 98\nlayer\n#x\n##\n").unwrap_err().contains("'x'"));
    assert!(parse_text("layer\n").unwrap_err().contains("empty"));
    assert!(parse_text("##\n").unwrap_err().contains("before the first layer"));
    let s = parse_text("// a chest and a spawner\npalette\nc = 54:2 chest\nS = 52 spawner Zombie\nlayer\nc_\n.S\nlayer\n..\n..\n").unwrap();
    assert_eq!((s.width, s.height, s.length), (2, 2, 2));
    assert_eq!(s.get(0, 0, 0), (54, 2));
    assert_eq!(s.get(1, 0, 0), (VOID, 0));
    assert_eq!(s.get(0, 0, 1), (0, 0));
    assert_eq!(s.tile_entities.len(), 2);
    assert_eq!(s.tile_entities[1].get_string("EntityId").map(|s| s.to_string()), Some("Zombie".to_string()));
}

#[test]
fn surface_ruins_join_the_set_only_when_on() {
    assert!(with_surface_ruins(None, false).is_none());
    let on = with_surface_ruins(None, true).unwrap();
    assert_eq!(on.items.len(), 4);
    assert!(on.has_standalone() && !on.has_village_pieces());
    // a pack's set first, the ruins after it; the same key once
    let twice = CustomStructures::with_more(Some(&on), surface_set());
    assert_eq!(twice.items.len(), 4);
}

fn deep_cfg(ruins: bool) -> DeepConfig {
    DeepConfig { ruins, ..DeepConfig::default() }
}

/// A chunk that starts a deep ruin of the given kind, near the origin.
fn deep_start_of(seed: i64, key: &str) -> (i32, i32) {
    for r in 0..200 {
        for cx in -r..=r {
            for cz in -r..=r {
                if let Some((p, _, _)) = deep_start(seed, cx, cz) {
                    if p.key == key {
                        return (cx, cz);
                    }
                }
            }
        }
    }
    panic!("no {key} within 200 chunks of the origin for seed {seed}");
}

#[test]
fn deep_ruins_are_a_pure_function_of_seed_and_chunk_and_off_is_the_old_band() {
    let seed = 777;
    let (cx, cz) = deep_start_of(seed, "builtin:deep_crypt");
    let (ps, rot, (ox, orow, oz)) = deep_start(seed, cx, cz).unwrap();
    let v = ps.variant(rot, false);
    // every cell the variant places lands in exactly one chunk's overlay
    let mut placed = 0usize;
    for ncx in cx - 1..=cx + 1 {
        for ncz in cz - 1..=cz + 1 {
            let a = deep_overlay(seed, ncx, ncz);
            let b = deep_overlay(seed, ncx, ncz);
            assert_eq!(a.cells, b.cells);
            placed += a.cells.iter().filter(|c| {
                let (wx, wz) = (ncx * 16 + c.0 as i32, ncz * 16 + c.2 as i32);
                wx >= ox && wx < ox + v.width as i32 && wz >= oz && wz < oz + v.length as i32 && (c.1 as i32) >= orow && (c.1 as i32) < orow + v.height as i32
            }).count();
        }
    }
    let expected = (0..v.height).flat_map(|y| (0..v.length).flat_map(move |z| (0..v.width).map(move |x| (x, y, z)))).filter(|&(x, y, z)| v.get(x, y, z).0 != 0).count();
    assert_eq!(placed, expected, "the crypt is placed whole across its chunks (no decay removes bricks: crumble 0)");
    // the generator: bricks and a chest where the start is, metadata on mossy bricks, nothing of it with the ruins off
    let on = DeepGenerator::new(seed, &deep_cfg(true), -128);
    let off = DeepGenerator::new(seed, &deep_cfg(false), -128);
    let mut bricks = 0;
    let mut mossy = 0;
    let mut chest = 0;
    for (sy, s) in on.sections(cx, cz, true) {
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    match s.get_block(x, y, z) {
                        98 => {
                            bricks += 1;
                            mossy += (s.get_metadata(x, y, z) == 1) as i32;
                        }
                        54 => chest += 1,
                        52 => assert_eq!(sy * 16 + y, orow - 128 + 1, "the spawner stands on the floor"),
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(bricks > 100 && mossy > 5, "bricks {bricks} mossy {mossy}");
    assert!(chest == 1 || chest == 0, "the chest is in the start chunk or a neighbour: {chest}");
    assert_eq!(sections_hash(&off.sections(cx, cz, true), FNV_BASIS), sections_hash(&DeepGenerator::new(seed, &DeepConfig::default(), -128).sections(cx, cz, true), FNV_BASIS));
    assert_ne!(sections_hash(&on.sections(cx, cz, true), FNV_BASIS), sections_hash(&off.sections(cx, cz, true), FNV_BASIS));
    let tiles: Vec<_> = (cx - 1..=cx + 1).flat_map(|a| (cz - 1..=cz + 1).map(move |b| (a, b))).flat_map(|(a, b)| on.ruin_tiles(a, b)).collect();
    assert_eq!(tiles.len(), 2, "{tiles:?}");
    assert!(tiles.iter().all(|t| t.y < 0 && t.loot == "minecraft:chests/simple_dungeon"));
    assert!(off.ruin_tiles(cx, cz).is_empty());
    // a chunk nobody's ruin touches is the plain band
    let far = (cx + 50, cz + 50);
    if !deep_touches(seed, far.0, far.1) {
        assert_eq!(sections_hash(&on.sections(far.0, far.1, true), FNV_BASIS), sections_hash(&off.sections(far.0, far.1, true), FNV_BASIS));
    }
}

#[test]
fn a_deep_world_materialises_the_ruins_chest_with_loot_and_stores_its_section() {
    let seed = 777;
    let (cx, cz) = deep_start_of(seed, "builtin:miners_camp");
    let mut cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    cfg.deep.ruins = true;
    let mut world = World::new(true);
    world.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    world.enable_deep_generation();
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(cfg))));
    world.seed_unpinned(seed);
    for dx in -1..=1 {
        for dz in -1..=1 {
            world.load_chunk(cx + dx, cz + dz);
        }
    }
    let gen = DeepGenerator::new(seed, &deep_cfg(true), -128);
    let tiles: Vec<_> = (cx - 1..=cx + 1).flat_map(|a| (cz - 1..=cz + 1).map(move |b| (a, b))).flat_map(|(a, b)| gen.ruin_tiles(a, b)).collect();
    assert_eq!(tiles.len(), 2);
    for t in &tiles {
        assert!(world.wake_band(t.x >> 4, t.z >> 4, crate::chunk_bands::Band::Deep), "the deep band of the camp loads");
        assert_eq!(world.get_block(t.x, t.y, t.z), 54, "a chest at {:?}", (t.x, t.y, t.z));
        match world.get_block_entity(t.x, t.y, t.z) {
            Some(crate::block_entity::BlockEntity::Chest(c)) => assert!(c.inventory.iter().any(|s| s.is_some()), "the chest has mineshaft loot"),
            other => panic!("{other:?}"),
        }
        let chunk = world.chunk(t.x >> 4, t.z >> 4).unwrap();
        assert!(chunk.ext.as_ref().unwrap().is_dirty(t.y >> 4), "the chest's section is stored");
    }
}

#[test]
fn a_surface_ruin_is_placed_decayed_and_its_chest_filled() {
    let seed = 5;
    let mut cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    cfg.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 1, cx: 0, cz: 0, radius: 1 << 24 });
    let set = CustomStructures::with_more(None, surface_set()).with_test_bed(TestBed { village_chunk: None, force_piece: None, standalone_at: Some(("builtin:sunken_courtyard".into(), (2, 2))) });
    let mut world = World::new(true);
    let mut src = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg));
    src.set_custom_structures(Some(Arc::new(set)));
    world.source = Some(Box::new(src));
    world.seed_unpinned(seed);
    for cx in 0..5 {
        for cz in 0..5 {
            world.load_chunk(cx, cz);
        }
    }
    let (mut plain, mut mossy, mut cracked, mut chests, mut vines) = (0, 0, 0, Vec::new(), 0);
    for x in 24..56 {
        for z in 24..56 {
            for y in 30..100 {
                match world.get_block(x, y, z) {
                    98 => match world.get_block_metadata(x, y, z) {
                        1 => mossy += 1,
                        2 => cracked += 1,
                        _ => plain += 1,
                    },
                    54 => chests.push((x, y, z)),
                    106 => vines += 1,
                    _ => {}
                }
            }
        }
    }
    assert!(plain > 100 && mossy > 10 && cracked > 5, "plain {plain} mossy {mossy} cracked {cracked}");
    assert!(vines > 0, "some vines grew");
    // (a vanilla dungeon may have its chests in the box too: the courtyard's is in the 13 x 13 around the chunk centre, near the surface)
    chests.retain(|&(x, y, z)| (34..47).contains(&x) && (34..47).contains(&z) && y > 50);
    assert_eq!(chests.len(), 1, "{chests:?}");
    let (x, y, z) = chests[0];
    match world.get_block_entity(x, y, z) {
        Some(crate::block_entity::BlockEntity::Chest(c)) => assert!(c.inventory.iter().any(|s| s.is_some()), "the chest has dungeon loot"),
        other => panic!("{other:?}"),
    }
    // the pit: the courtyard floor is under the ground and the floor's layer is air above it (the void dug it)
    assert_eq!(world.get_block(x, y - 1, z), 98, "the chest stands on the brick floor");
    assert!(world.get_surface_height(x, z) > y - 1, "the pit floor lies under the surface height");
}

/// Where the ruins are for the screenshots' seed (STRUCTURES-1.md): printed with `--nocapture` (or, with `RUINS_SITES=1`, as the message of
/// a panic at the end, so a captured run shows them too), and at least one of each within 60 chunks.
#[test]
fn the_doc_seed_has_every_ruin_near_the_origin() {
    let cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    let mut src = ChunkSource::with_config(DOC_SEED, WorldGeneratorType::Default, true, Arc::new(cfg));
    let wr = JavaRandom::new(0);
    let mut ctx = StartContext { seed: DOC_SEED, biome_source: &mut src.generator.biome_source, world_random: &wr };
    let mut report = String::new();
    for p in surface_set() {
        let mut found = Vec::new();
        for cx in -60..=60 {
            for cz in -60..=60 {
                if custom::is_start_chunk(p, cx, cz, &mut ctx) {
                    found.push((cx * 16 + 8, cz * 16 + 8));
                }
            }
        }
        found.sort_by_key(|(x, z)| x * x + z * z);
        report.push_str(&format!("[sites] {} at (x, z): {:?}\n", p.key, &found[..found.len().min(6)]));
        assert!(!found.is_empty(), "{}", p.key);
    }
    for p in deep_set() {
        let mut found = Vec::new();
        for cx in -60..=60 {
            for cz in -60..=60 {
                if let Some((q, _, (ox, orow, oz))) = deep_start(DOC_SEED, cx, cz) {
                    if q.key == p.key {
                        found.push((ox + 5, orow - 128 + 1, oz + 5));
                    }
                }
            }
        }
        found.sort_by_key(|(x, _, z)| x * x + z * z);
        report.push_str(&format!("[sites] {} at (x, y, z): {:?}\n", p.key, &found[..found.len().min(6)]));
        assert!(!found.is_empty(), "{}", p.key);
    }
    println!("{report}");
    assert!(std::env::var_os("RUINS_SITES").is_none(), "the sites (RUINS_SITES is set):\n{report}");
}

// ------------------------------------------------------------------------------------------------------------------------------ the config's switches

fn ruins_config(surface: bool) -> Arc<crate::gen_config::GenConfig> {
    let mut cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    cfg.structures.surface_ruins = surface;
    // (plains everywhere, so the grassy-land ruins can start)
    cfg.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 1, cx: 0, cz: 0, radius: 1 << 24 });
    Arc::new(cfg)
}

/// Only the start scan (no terrain) of the chunks around (`ox`, `oz`), 8 steps of 17 chunks each way.
fn scan_from(src: &mut ChunkSource, seed: i64, ox: i32, oz: i32) {
    let wr = JavaRandom::new(0);
    let ChunkSource { structures, generator, .. } = src;
    for f in structures.iter_mut().flatten() {
        for i in 0..8 {
            for j in 0..8 {
                let mut ctx = StartContext { seed, biome_source: &mut generator.biome_source, world_random: &wr };
                f.generate(seed, ox + i * 17, oz + j * 17, &mut ctx);
            }
        }
    }
}

fn ruin_starts(src: &ChunkSource) -> usize {
    src.structures.iter().flatten().filter(|f| f.kind == crate::structure::StartKind::Custom).map(|f| f.starts.len()).sum()
}

#[test]
fn a_config_without_surface_ruins_makes_none_and_one_with_them_does() {
    let seed = DOC_SEED;
    // the default config: no Custom feature at all (vanilla), whatever the packs' set is (none)
    let mut off = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, ruins_config(false));
    off.set_custom_structures(None);
    assert!(off.structures.iter().flatten().all(|f| f.kind != crate::structure::StartKind::Custom));
    scan_from(&mut off, seed, 0, 0);
    assert_eq!(ruin_starts(&off), 0);
    // a config that enables them
    let mut on = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, ruins_config(true));
    on.set_custom_structures(None);
    scan_from(&mut on, seed, 0, 0);
    let n = ruin_starts(&on);
    assert!(n > 0, "a 136 x 136 chunk area holds several ruins");
    // the active version changes live: off keeps the starts it has and makes none in new ground; on again makes them
    on.switch_config(ruins_config(false), None);
    assert_eq!(ruin_starts(&on), n);
    scan_from(&mut on, seed, 200, 200);
    assert_eq!(ruin_starts(&on), n, "no new ruin start under a config without ruins");
    on.switch_config(ruins_config(true), None);
    scan_from(&mut on, seed, 200, 200);
    assert!(ruin_starts(&on) > n, "new ground gets ruins again once a version enables them");
    // a source that starts plain and swaps to a ruins config gets the feature
    off.switch_config(ruins_config(true), None);
    scan_from(&mut off, seed, 0, 0);
    assert_eq!(ruin_starts(&off), n, "the same seed and place: the same ruins");
}

#[test]
fn deep_ruins_follow_the_deep_section_of_the_config() {
    // (the Deep's own switch is `deep.ruins`; a plain config has none: the old band)
    let seed = DOC_SEED;
    let plain = DeepGenerator::new(seed, &DeepConfig::default(), -128);
    let on = DeepGenerator::new(seed, &deep_cfg(true), -128);
    let (cx, cz) = deep_start_of(seed, "builtin:deep_crypt");
    assert!(plain.ruin_tiles(cx, cz).is_empty());
    assert!(!on.ruin_tiles(cx, cz).is_empty());
}

// ------------------------------------------------------------------------------------------------------------------------------ per-biome switch

/// A ruins config with every column forced to `biome`, and that biome's own `surface_ruins` switch.
fn ruins_config_in(biome: i32, switch: Option<bool>) -> Arc<crate::gen_config::GenConfig> {
    let mut cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    cfg.structures.surface_ruins = true;
    cfg.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome, cx: 0, cz: 0, radius: 1 << 24 });
    cfg.decorators.iter_mut().find(|d| d.biome == biome).expect("a vanilla row").surface_ruins = switch;
    Arc::new(cfg)
}

fn starts_in(biome: i32, switch: Option<bool>) -> usize {
    let seed = DOC_SEED;
    let mut src = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, ruins_config_in(biome, switch));
    src.set_custom_structures(None);
    scan_from(&mut src, seed, 0, 0);
    ruin_starts(&src)
}

/// Studio audit C: a biome's own switch replaces the ruins' biome lists for that biome; unset keeps them.
#[test]
fn a_biomes_surface_ruins_switch_allows_or_forbids_them() {
    // plains are on every surface ruin's list: unset = ruins, off = none
    let plains = starts_in(1, None);
    assert!(plains > 0);
    assert_eq!(starts_in(1, Some(true)), plains, "on where the lists already allow them: the same starts");
    assert_eq!(starts_in(1, Some(false)), 0, "off: no surface ruin starts in plains");
    // a desert is on no list: unset = none, on = ruins (the same grid as the plains: the lists only filter)
    assert_eq!(starts_in(2, None), 0);
    assert_eq!(starts_in(2, Some(true)), plains, "on: every surface ruin may start in the desert");
    // the rules of a config
    let cfg = ruins_config_in(2, Some(true));
    assert_eq!(surface_ruin_biomes(&cfg), vec![(2, true)]);
    assert!(surface_ruin_biomes(&crate::gen_config::GenConfig::default()).is_empty(), "unset everywhere: no rules (the old code path)");
    assert!(is_surface_key("builtin:watchtower") && !is_surface_key("builtin:deep_crypt"));
}
