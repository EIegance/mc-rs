//! Population spawning of wolves, horses (and the rest of the species list) in worlds with structures: the animals
//! the reproduced `NaturalSpawner.populateChunk` places (name, position, yaw) and `World.random` afterwards equal the
//! original server's (worldseed37s: forests and taigas with wolves; worldseed57s: plains with horse herds).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;
use mc_golden::{load, Token};

fn check(file: &str, seed: i64) {
    let records = load(file);
    let started = server::start_with(seed, WorldGeneratorType::Default, true);
    let world = started.world;
    let want: Vec<(String, f64, f64, f64, f32, i32)> = records
        .iter()
        .filter(|r| r.op == "worldentity")
        .map(|r| {
            let name = match &r.tokens[0] {
                Token::Word(w) => w.clone(),
                other => panic!("entity name {other:?}"),
            };
            (name, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).i())
        })
        .collect();
    let ours: Vec<(String, f64, f64, f64, f32, i32)> = world.spawned_animals.iter().map(|&(n, x, y, z, yaw, c)| (n.to_string(), x, y, z, yaw, c)).collect();
    if let Some(k) = (0..want.len().max(ours.len())).find(|&k| want.get(k) != ours.get(k)) {
        panic!("{file}: animal {k} differs: ours {:?}, golden {:?}", ours.get(k), want.get(k));
    }
    let state = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom").v(0).l();
    assert_eq!(world.random.internal_seed(), state, "{file}: World.random after generation");
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    for a in &world.spawned_animals {
        *kinds.entry(a.0).or_default() += 1;
    }
    eprintln!("{file}: {} animals identical {kinds:?}; World.random identical", ours.len());
}

#[test]
fn population_wolves_matches_oracle() {
    check("worldseed37s.golden", 37);
}

#[test]
fn population_horses_matches_oracle() {
    check("worldseed57s.golden", 57);
}
