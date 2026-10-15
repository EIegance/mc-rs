//! Differential test: throwables entering water - snowballs, an egg, an experience bottle, a splash potion and an ender pearl thrown over
//! a pond (oracle/golden/worldthrowwater.golden, ScenarioThrowwater). `Entity.checkWaterCollisions` sends `liquid.splash` (volume from
//! the velocity, pitch from the entity's Random) to every listener; every packet of the connection and every entity's state after each
//! tick match the original's.

mod common;
mod stage;

#[test]
fn throwwater_matches_oracle() {
    let mut thrown = std::collections::HashSet::new();
    stage::run_stage("worldthrowwater.golden", 360, "throwwater", |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let mc_core::entity::Entity::Thrown(t) = e {
                thrown.insert(t.base.network_id);
            }
        }
    });
    // seven throws, each a thrown entity of its own
    assert_eq!(thrown.len(), 7, "{thrown:?}");
}
