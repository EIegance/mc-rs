//! Seed search for the wolf / horse oracles (ignored; run by hand): default worlds whose spawn area population holds
//! wolves and horses near the spawn point.

use mc_core::biome_layer::WorldGeneratorType;

#[test]
#[ignore]
fn find_pet_seeds() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let lo: i64 = std::env::var("SEED_LO").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let hi: i64 = std::env::var("SEED_HI").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    for seed in lo..hi {
        let r = std::panic::catch_unwind(|| {
            let w = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
            let sp = w.spawn;
            let mut near: Vec<(String, i32)> = Vec::new();
            for a in &w.world.spawned_animals {
                let d = (((a.1 - sp.0 as f64).powi(2) + (a.3 - sp.2 as f64).powi(2)).sqrt()) as i32;
                if matches!(a.0, "Wolf" | "EntityHorse" | "MushroomCow") && d < 48 {
                    near.push((a.0.to_string(), d));
                }
            }
            (sp, near)
        });
        if let Ok((sp, near)) = r {
            if !near.is_empty() {
                eprintln!("seed {seed}: spawn {sp:?} near {near:?}");
            }
        }
    }
    std::panic::set_hook(hook);
}

#[test]
#[ignore]
fn seed3_heights() {
    let mut w = mc_core::server::start_with(3, WorldGeneratorType::Default, true).world;
    for (name, dx, dz) in [("east", 1, 0), ("west", -1, 0), ("south", 0, 1), ("north", 0, -1)] {
        let v: Vec<i32> = (0..30).map(|k| w.get_surface_height(267 + dx * k, 200 + dz * k)).collect();
        eprintln!("{name}: {v:?}");
    }
}
