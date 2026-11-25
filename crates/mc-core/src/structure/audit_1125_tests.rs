//! Worldgen audit 1125 (M2, M3): a structure start that is never built, and stronghold positions that move with the config.

use super::*;
use crate::biome_source::BiomeSource;
use mc_worldgen_config::{BandBiome, GenConfig, RegionDef, RegionInterior, RiverMode};

/// A vanilla config with one big Beta region (structures off) in the lattice cell (0, 0).
fn beta_config() -> GenConfig {
    let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
    let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
    d.spacing = 4096;
    d.chance = 1.0;
    d.radius = [700.0, 700.0];
    d.wobble.amount = 0.0;
    d.edge = 128;
    d.rivers = RiverMode::Avoid;
    c.layers.regions.push(d);
    assert!(mc_worldgen_config::validate(&c).is_empty());
    c
}

fn positions(seed: i64, cfg: &GenConfig) -> Vec<(i32, i32)> {
    let mut source = BiomeSource::with_gen_config(seed, cfg);
    let world_random = mc_jvm::JavaRandom::new(0);
    let mut ctx = StartContext { seed, biome_source: &mut source, world_random: &world_random };
    let mut spread = 3;
    stronghold_positions(&mut ctx, &mut spread, 3, cfg.structures.stronghold_distance, &CustomStarts::from_config(cfg).strongholds)
}

/// The first seed (and its Beta region's centre, in chunks) whose vanilla stronghold ring has a point deep inside the Beta region.
fn seed_with_a_stronghold_in_the_core(cfg: &GenConfig) -> (i64, (i32, i32)) {
    let mut centres = 0;
    for seed in 1..3000i64 {
        let sv = crate::overworld::survey_regions(&cfg.layers, seed, 0.0, 0.0, 4096.0);
        let Some((rx, rz)) = sv[0].nearest_to_origin else { continue };
        centres += 1;
        let (cx, cz) = ((rx / 16) as i32, (rz / 16) as i32);
        let plain = positions(seed, &GenConfig::default());
        if plain.iter().any(|&(x, z)| (i64::from(x) - i64::from(cx)).pow(2) + (i64::from(z) - i64::from(cz)).pow(2) < 28 * 28) {
            return (seed, (cx, cz));
        }
    }
    panic!("no seed has a stronghold in a Beta core ({centres} seeds had a region)");
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn stronghold_positions_stay_out_of_a_beta_core_without_structures() {
    big(|| {
        let cfg = beta_config();
        let (seed, _) = seed_with_a_stronghold_in_the_core(&cfg);
        let mut source = BiomeSource::with_gen_config(seed, &cfg);
        let got = positions(seed, &cfg);
        assert!(!got.is_empty(), "a position survives (only one point is in the zone)");
        for &(x, z) in &got {
            // (the chunk itself and the 8-chunk reach of a stronghold's pieces, checked without the function under test)
            for (dx, dz) in [(0, 0), (-8, -8), (0, -8), (8, -8), (-8, 0), (8, 0), (-8, 8), (0, 8), (8, 8)] {
                assert!(!source.beta_skips_structures(x + dx, z + dz), "({x},{z}) would never be built (reach {dx},{dz})");
            }
        }
        // a world without Beta regions keeps the vanilla positions
        assert_eq!(positions(seed, &GenConfig::default()).len(), 3);
    });
}

#[test]
fn no_start_of_any_kind_is_made_in_a_beta_core_without_structures() {
    big(|| {
        let cfg = beta_config();
        let (seed, (mx, mz)) = seed_with_a_stronghold_in_the_core(&cfg);
        let starts_around = |cfg: &GenConfig| {
            let mut source = BiomeSource::with_gen_config(seed, cfg);
            let wr = mc_jvm::JavaRandom::new(0);
            let mut f = StructureFeature::from_config(StartKind::Mineshaft, &cfg.structures);
            let mut ctx = StartContext { seed, biome_source: &mut source, world_random: &wr };
            let mut in_core = 0;
            for dx in -3..=3 {
                for dz in -3..=3 {
                    f.generate(seed, mx + dx * 17, mz + dz * 17, &mut ctx);
                }
            }
            for s in &f.starts {
                in_core += usize::from(ctx.biome_source.beta_skips_structures(s.chunk_x, s.chunk_z));
            }
            (f.starts.len(), in_core)
        };
        let (plain_total, _) = starts_around(&GenConfig::default());
        let (total, in_core) = starts_around(&cfg);
        assert!(plain_total > 5, "the control makes mineshaft starts in these chunks ({plain_total})");
        assert!(total > 0, "starts outside the core are still made");
        assert_eq!(in_core, 0, "no start in the core ({total} made)");
    });
}

#[test]
fn an_eye_of_ender_never_points_at_a_start_that_is_never_built() {
    big(|| {
        let cfg = beta_config();
        let (seed, (mx, mz)) = seed_with_a_stronghold_in_the_core(&cfg);
        let mut source = BiomeSource::with_gen_config(seed, &cfg);
        let wr = mc_jvm::JavaRandom::new(0);
        let mut f = StructureFeature::from_config(StartKind::Stronghold, &cfg.structures);
        let mut ctx = StartContext { seed, biome_source: &mut source, world_random: &wr };
        let (x, y, z) = (mx * 16 + 8, 64, mz * 16 + 8);
        let (px, _, pz) = f.find_nearest_position(&mut ctx, x, y, z).expect("a stronghold");
        assert!(!ctx.biome_source.beta_skips_structures(px >> 4, pz >> 4), "the eye leads to ({px},{pz}), in the core");
        // a ghost start saved by an older build (a start in the core) is skipped too
        let mut ghost = StructureFeature::from_config(StartKind::Stronghold, &cfg.structures);
        ghost.stronghold_positions = Some(vec![(mx, mz)]);
        let (gx, _, gz) = ghost.find_nearest_position(&mut ctx, x, y, z).map_or((i32::MAX, 0, i32::MAX), |p| p);
        assert!(gx == i32::MAX || !ctx.biome_source.beta_skips_structures(gx >> 4, gz >> 4));
    });
}

#[test]
fn pinned_stronghold_positions_survive_a_pack_that_moves_them() {
    big(|| {
        let a = GenConfig::default();
        let mut b = GenConfig::default();
        b.structures.stronghold_distance = 20.0;
        let seed = 777;
        let run = |cfg: &GenConfig, saved: Option<&NbtCompound>| {
            let mut source = BiomeSource::with_gen_config(seed, cfg);
            let wr = mc_jvm::JavaRandom::new(0);
            let mut f = StructureFeature::from_config(StartKind::Stronghold, &cfg.structures);
            f.set_pin_positions(true);
            if let Some(s) = saved {
                f.load_saved_data(s);
            }
            let mut ctx = StartContext { seed, biome_source: &mut source, world_random: &wr };
            f.generate(seed, 0, 0, &mut ctx);
            (f.stronghold_positions.clone().expect("found"), f.saved_data_nbt(), f.is_dirty())
        };
        let (first, saved, dirty) = run(&a, None);
        assert!(dirty, "the positions are saved the first time they are found");
        let (moved, _, _) = run(&b, None);
        assert_ne!(first, moved, "control: the other pack's numbers move the positions");
        let (after_restart, _, _) = run(&b, Some(&saved));
        assert_eq!(first, after_restart, "the saved positions are kept");
        // a world without a version store (no pin) saves nothing extra
        let mut vanilla = StructureFeature::from_config(StartKind::Stronghold, &a.structures);
        let mut source = BiomeSource::with_gen_config(seed, &a);
        let wr = mc_jvm::JavaRandom::new(0);
        vanilla.generate(seed, 0, 0, &mut StartContext { seed, biome_source: &mut source, world_random: &wr });
        assert!(vanilla.saved_data_nbt().get("Positions").is_none() && !vanilla.is_dirty());
    });
}
