//! Seed search for whole-world oracles (ignored; run by hand): default worlds whose spawn area holds temple or
//! village starts.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::structure::StartKind;

#[test]
#[ignore]
fn find_temple_seeds() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut found = 0;
    for seed in 1i64..400 {
        let r = std::panic::catch_unwind(|| mc_core::server::start_with(seed, WorldGeneratorType::Default, true));
        let Ok(w) = r else { continue };
        let (scx, scz) = (w.spawn.0 >> 4, w.spawn.2 >> 4);
        let starts = w.world.source.as_ref().unwrap().structure_starts();
        let temples: Vec<_> = starts
            .iter()
            .filter(|s| s.0 == StartKind::Temple && (s.1 - scx).abs() <= 10 && (s.2 - scz).abs() <= 10)
            .collect();
        if !temples.is_empty() {
            let biomes: Vec<i32> = temples
                .iter()
                .map(|t| w.world.chunk(t.1, t.2).map_or(-1, |c| c.biomes[8 * 16 + 8] as i32))
                .collect();
            std::panic::set_hook(Box::new(|_| {}));
            eprintln!("seed {seed}: spawn {:?}, temples {temples:?}, biomes {biomes:?}", w.spawn);
            found += 1;
            if found >= 12 {
                break;
            }
        }
    }
    std::panic::set_hook(hook);
}

#[test]
#[ignore]
fn find_village_seeds() {
    let mut found = 0;
    for seed in 1i64..300 {
        let w = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
        let (scx, scz) = (w.spawn.0 >> 4, w.spawn.2 >> 4);
        let starts = w.world.source.as_ref().unwrap().structure_starts();
        let v: Vec<_> = starts
            .iter()
            .filter(|s| s.0 == StartKind::Village && s.3 && (s.1 - scx).abs() <= 9 && (s.2 - scz).abs() <= 9)
            .collect();
        if !v.is_empty() {
            let biomes: Vec<i32> = v.iter().map(|t| w.world.chunk(t.1, t.2).map_or(-1, |c| c.biomes[8 * 16 + 8] as i32)).collect();
            eprintln!("seed {seed}: spawn {:?}, villages {v:?}, biomes {biomes:?}", w.spawn);
            found += 1;
            if found >= 10 {
                break;
            }
        }
    }
}
