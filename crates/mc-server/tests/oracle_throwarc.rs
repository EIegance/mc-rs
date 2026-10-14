//! Differential test (D210): the flight of every kind of throwable - snowballs, experience bottles, splash potions and an ender pearl
//! thrown from a player looking east at different pitches over a flat corridor (oracle/golden/worldthrowarc.golden,
//! ScenarioThrowarc). The thrown entities' positions, velocities and angles after every tick (`estate`) and the packets of both
//! connections match the original's: the start 0.16 to the side and 0.1 below the eyes, the speed (1.5, 0.5 for potions, 0.7 for
//! experience bottles), the 20 degrees higher aim of those two, gravity (0.03, 0.05, 0.07) and drag. The sandbox's throws are
//! checked against this path by `client::game::usage` (`a_sandbox_throw_follows_the_servers`).

mod common;
mod stage;

#[test]
fn throwarc_matches_oracle() {
    let mut thrown = std::collections::HashSet::new();
    stage::run_stage("worldthrowarc.golden", 360, "throwarc", |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let mc_core::entity::Entity::Thrown(t) = e {
                thrown.insert(t.base.network_id);
            }
        }
    });
    // eight throws, each a thrown entity of its own
    assert_eq!(thrown.len(), 8, "{thrown:?}");
}
