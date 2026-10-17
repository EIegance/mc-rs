//! Differential test (B2 soak 3): a mob farm in a stone pit on hard, at night - waves of zombies, skeletons, creepers, spiders, cave
//! spiders and witches round a player in thorns armour, tamed wolves of both players, an iron golem with villagers, primed TNT and a TNT
//! block chain, creeper holes in the wall - for 900 ticks (oracle/golden/worldcrowdsoak.golden, ScenarioCrowdsoak): the packets of both
//! players, every entity's state and NBT hash, and the players' save data match the original's.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn crowdsoak_matches_oracle() {
    // (from tick 300 the original's Vec3dPool is warm: an explosion's player velocity keeps a -0.0; see World::vec3_pool_warm)
    // explosions (60), mob spawns (24), entity status (38: hurt / death), destroy (29), sounds (62), equipment (5), health (8)
    mob_run::run(
        "worldcrowdsoak.golden",
        Opts { ticks: 900, pool_warm_from: Some(300), min_packets: &[(60, 10), (24, 30), (38, 150), (29, 80), (62, 400), (8, 10)], ..Default::default() },
    );
}

/// A mob farm: three spawners in a dark room above the pit, a water current carrying the mobs over a hole in the floor, a 12 block
/// fall into the pit (ScenarioCrowdsoak3).
#[test]
fn crowdsoak3_matches_oracle() {
    mob_run::run(
        "worldcrowdsoak3.golden",
        Opts { ticks: 900, pool_warm_from: Some(300), min_packets: &[(60, 3), (24, 30), (38, 100), (29, 30), (62, 300)], ..Default::default() },
    );
}

/// The pit by day on normal difficulty with rain from 200, a lava pool and a water pool, a wooden shed, slimes, zombie pigmen,
/// endermen, silverfish and witches among the usual mobs, a snow golem and ocelots (ScenarioCrowdsoak2).
#[test]
fn crowdsoak2_matches_oracle() {
    mob_run::run(
        "worldcrowdsoak2.golden",
        Opts { ticks: 900, pool_warm_from: Some(300), min_packets: &[(60, 3), (24, 30), (38, 100), (29, 60), (62, 300)], ..Default::default() },
    );
}
