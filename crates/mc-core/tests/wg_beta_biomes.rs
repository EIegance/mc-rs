//! STUDIO-REGION-BIOME: inside a Beta region the region's own biomes win over the vanilla layers (no ocean, swamp or any other vanilla biome where the
//! column is at least half Beta), the border blends, the biome source (which the Studio's map reads) says what the generated chunks say, and a world
//! without a Beta region is untouched.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{region_at, survey_regions, OverworldGenerator};
use mc_worldgen_config::{BandBiome, GenConfig, RegionDef, RegionInterior, RiverMode};
use std::sync::Arc;

const SEED: i64 = 20261102;
const RADIUS: f32 = 600.0;
const EDGE: u32 = 128;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// One Beta region of radius 600 in the lattice cell (0, 0) of a vanilla config (a round footprint, a 128-block blend band).
fn config() -> GenConfig {
    let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
    let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
    d.spacing = 4096;
    d.chance = 1.0;
    d.radius = [RADIUS, RADIUS];
    d.wobble.amount = 0.0;
    d.edge = EDGE;
    d.rivers = RiverMode::Avoid;
    c.layers.regions.push(d);
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn centre(cfg: &GenConfig) -> (i64, i64) {
    let sv = survey_regions(&cfg.layers, SEED, 0.0, 0.0, 4096.0);
    assert_eq!(sv[0].count, 1);
    sv[0].nearest_to_origin.unwrap()
}

/// The normalised radius (0 centre .. 1 edge) of a block column.
fn rho(cfg: &GenConfig, x: f64, z: f64) -> f32 {
    region_at(&cfg.layers, SEED, x, z).map_or(2.0, |r| r.1)
}

fn is_beta(id: i32) -> bool {
    (40..=50).contains(&id)
}

#[test]
fn inside_the_region_only_beta_biomes_show() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut gen = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        // (the same config without the region: what the world would be without it)
        let mut without = cfg.clone();
        without.layers.regions.clear();
        let mut plain = OverworldGenerator::with_config(SEED, Arc::new(without));
        let (cx0, cz0) = ((rx / 16) as i32, (rz / 16) as i32);
        let (mut inside, mut vanilla_there, mut outside) = (0, 0, 0);
        for cx in (cx0 - 44..=cx0 + 44).step_by(3) {
            for cz in (cz0 - 44..=cz0 + 44).step_by(3) {
                let ids = gen.biome_source.get_biomes(cx * 16, cz * 16, 16, 16);
                let van = plain.biome_source.get_biomes(cx * 16, cz * 16, 16, 16);
                for (x, z) in [(1usize, 2usize), (9, 13)] {
                    let r = rho(&cfg, f64::from(cx) * 16.0 + x as f64 + 0.5, f64::from(cz) * 16.0 + z as f64 + 0.5);
                    let (id, v) = (ids[x | z << 4], van[x | z << 4]);
                    // (edge = (1 - rho) * 600 blocks; the weight is 0.5 at 64 blocks)
                    if r <= 0.88 {
                        assert!(is_beta(id), "rho {r}: biome {id} (the vanilla layers made {v})");
                        inside += 1;
                        vanilla_there += i32::from(!is_beta(v));
                    } else if r >= 2.0 && {
                        // (the river flag of the region works on whole noise cells and the zoom jitters them, so a strip right at the edge is not compared:
                        // the column and the four columns 12 blocks away are all outside every footprint)
                        let (bx, bz) = (f64::from(cx) * 16.0 + x as f64 + 0.5, f64::from(cz) * 16.0 + z as f64 + 0.5);
                        [(12.0, 0.0), (-12.0, 0.0), (0.0, 12.0), (0.0, -12.0)].iter().all(|(dx, dz)| rho(&cfg, bx + dx, bz + dz) >= 2.0)
                    } {
                        assert_eq!(id, v, "outside the footprint nothing changes (rho {r}, chunk {cx},{cz} column {x},{z}, region centre {rx},{rz})");
                        outside += 1;
                    }
                }
            }
        }
        assert!(inside > 400 && outside > 200, "{inside} inside, {outside} outside");
        assert_eq!(vanilla_there, inside, "the vanilla stack never makes a beta_* biome");
        eprintln!("{inside} columns inside the region, all Beta; {outside} outside, all vanilla");
    });
}

#[test]
fn the_border_blends_from_vanilla_to_beta_and_the_chunks_carry_the_source_ids() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut gen = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let x0 = (rx as f64 - f64::from(RADIUS)) as i32;
        let row = gen.biome_source.get_biomes(x0 - 40, rz as i32, 300, 1);
        let first = row.iter().position(|&id| is_beta(id)).expect("Beta biomes on the row") as i32 - 40;
        // (the edge distance of the first Beta column: the weight reaches one half 64 blocks inside)
        assert!((55..=75).contains(&first), "the first Beta column is {first} blocks inside the footprint");
        assert!(row[..(40 + first) as usize].iter().all(|&id| !is_beta(id)));
        assert!(row[(40 + first) as usize..].iter().all(|&id| is_beta(id)), "once Beta, always Beta further in");
        let cz = (rz / 16) as i32;
        for cx in (x0 - 40) / 16..=(rx / 16) as i32 {
            let raw = gen.generate(cx, cz);
            let ids = gen.biome_source.get_biomes(cx * 16, cz * 16, 16, 16);
            let got: Vec<i32> = raw.biomes.iter().map(|&b| i32::from(b)).collect();
            assert_eq!(got, ids, "chunk {cx},{cz}");
        }
    });
}

#[test]
fn without_a_beta_region_the_biome_source_is_the_plain_one() {
    big(|| {
        let mut cfg = config();
        cfg.layers.regions.clear();
        cfg.band_biomes.clear();
        let mut a = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        let mut b = OverworldGenerator::new(SEED, WorldGeneratorType::Default);
        for (cx, cz) in [(0, 0), (-30, 17), (200, -90)] {
            assert_eq!(a.biome_source.get_biomes(cx * 16, cz * 16, 16, 16), b.biome_source.get_biomes(cx * 16, cz * 16, 16, 16));
            assert_eq!(a.biome_source.get_noise_biomes(cx * 4, cz * 4, 8, 8), b.biome_source.get_noise_biomes(cx * 4, cz * 4, 8, 8));
        }
    });
}

/// The noise-biome cells (what the terrain weights read) inside the region are Beta's too: no ocean cell is left where the weight is at least half.
#[test]
fn the_noise_cells_inside_the_region_are_beta_cells() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut gen = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let (cx0, cz0) = ((rx / 4) as i32 - 120, (rz / 4) as i32 - 120);
        let cells = gen.biome_source.get_noise_biomes(cx0, cz0, 240, 240);
        let (mut inside, mut bad) = (0, 0);
        for j in (0..240).step_by(7) {
            for i in (0..240).step_by(7) {
                let r = rho(&cfg, f64::from(cx0 + i) * 4.0 + 2.0, f64::from(cz0 + j) * 4.0 + 2.0);
                if r <= 0.88 {
                    inside += 1;
                    bad += i32::from(!is_beta(cells[(i + j * 240) as usize]));
                }
            }
        }
        assert!(inside > 400, "{inside}");
        assert_eq!(bad, 0, "{bad} of {inside} cells inside the region are not Beta's");
    });
}
