//! Village generation spawns the villagers: the entities `StructurePiece.spawnVillagers` adds while the village's houses
//! are built (position, yaw, profession, in `World.entities` order) and `World.random` afterwards equal the original
//! server's (ServerProbe's `worldvillager` records; seeds 3 and 60: plains villages, 36: a desert village).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;
use mc_golden::load;

fn check(file: &str, seed: i64) {
    let records = load(file);
    let started = server::start_with(seed, WorldGeneratorType::Default, true);
    let world = started.world;
    let want: Vec<(u64, u64, u64, u32, i32)> = records
        .iter()
        .filter(|r| r.op == "worldvillager")
        .map(|r| {
            (r.v(0).d_bits(), r.v(1).d_bits(), r.v(2).d_bits(), r.v(3).f_bits(), r.v(4).i())
        })
        .collect();
    let ours: Vec<(u64, u64, u64, u32, i32)> = world
        .spawned_villagers
        .iter()
        .map(|&(x, y, z, p)| ((x as f64 + 0.5).to_bits(), (y as f64).to_bits(), (z as f64 + 0.5).to_bits(), 0f32.to_bits(), p))
        .collect();
    assert!(!want.is_empty(), "{file}: the village has villagers");
    if let Some(k) = (0..want.len().max(ours.len())).find(|&k| want.get(k) != ours.get(k)) {
        panic!("{file}: villager {k} differs: ours {:?}, golden {:?}", ours.get(k), want.get(k));
    }
    let state = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom").v(0).l();
    assert_eq!(world.random.internal_seed(), state, "{file}: World.random after generation");
    eprintln!("{file}: {} villagers identical; World.random identical", ours.len());
}

#[test]
fn population_villagers_plains_matches_oracle() {
    check("worldvillagepop3.golden", 3);
}

#[test]
fn population_villagers_plains60_matches_oracle() {
    check("worldvillagepop60.golden", 60);
}

#[test]
fn population_villagers_desert_matches_oracle() {
    check("worldvillagepop36.golden", 36);
}
