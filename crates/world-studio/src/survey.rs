//! `mc-world-studio --survey <preset id> <seed> [--size BLOCKS]` (WG-PRESETS-C): prints, for a preset and a world seed, where its places are, so a
//! picture script (or a player) can go and look: each region definition's region nearest the origin and how many lie in the square, and for every
//! custom biome the cell of the biome stack nearest the origin (the first cell found, scanning outwards). Headless, no window. The numbers are the
//! generator's own (`survey_regions`, the biome layer stack), exactly what a world with that seed makes.

use mc_core::biome_layer::{Layer, WorldGeneratorType};
use mc_core::worldgen_ext::initial_config;

pub fn run_cli(args: &[String]) {
    let i = args.iter().position(|a| a == "--survey").expect("--survey");
    let (Some(preset), Some(seed)) = (args.get(i + 1), args.get(i + 2).and_then(|s| crate::map::parse_seed(s))) else {
        eprintln!("usage: mc-world-studio --survey <preset id> <seed> [--size BLOCKS]");
        std::process::exit(2);
    };
    let size: f64 = args.iter().position(|a| a == "--size").and_then(|k| args.get(k + 1)).and_then(|s| s.parse().ok()).unwrap_or(16384.0);
    let cfg = match initial_config(preset, WorldGeneratorType::Default) {
        Ok(c) => c.gen,
        Err(e) => {
            eprintln!("preset {preset}: {e}");
            std::process::exit(2);
        }
    };
    println!("preset {preset} seed {seed} square {size} max_height {}", cfg.terrain.max_height);
    for (k, s) in mc_core::overworld::survey_regions(&cfg.layers, seed, -size / 2.0, -size / 2.0, size).iter().enumerate() {
        match s.nearest_to_origin {
            Some((x, z)) => println!("region {k} {}: nearest {x} {z} count {}", s.name, s.count),
            None => println!("region {k} {}: none count 0", s.name),
        }
    }
    // the custom biomes: the cell nearest the origin on the 4-block noise-biome grid, in a square of `size` blocks (at most 4 km a side here)
    let cells = ((size / 4.0) as i32).clamp(64, 1000);
    let half = cells / 2;
    let (mut mixer, _) = Layer::init_config(seed, &cfg.layers);
    let ids = mixer.get_area(-half, -half, cells, cells);
    for b in &cfg.band_biomes {
        let mut best: Option<(i64, i32, i32)> = None;
        let mut count = 0usize;
        for z in 0..cells {
            for x in 0..cells {
                if ids[(x + z * cells) as usize] == b.id {
                    count += 1;
                    let (dx, dz) = (x - half, z - half);
                    let d = i64::from(dx) * i64::from(dx) + i64::from(dz) * i64::from(dz);
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, dx * 4, dz * 4));
                    }
                }
            }
        }
        match best {
            Some((_, x, z)) => println!("biome {} ({}): nearest {x} {z} cells {count}", b.name, b.id),
            None => println!("biome {} ({}): none", b.name, b.id),
        }
    }
}
