//! Differential test (NP9; oracle/golden/worldnp9thorns.golden, ScenarioNp9thorns): the thorns damage to the shooter of an arrow that has left
//! the world. A skeleton shoots an arrow and is removed in the same tick (a despawn); the arrow hits a player in thorns armour, and then a
//! skeleton in thorns armour, two ticks later: the thorns hurt the removed object (its hurt sound, its Random). The packets and every
//! entity's state match the original's.

mod common;
mod stage;

#[test]
fn np9_thorns_hurt_a_shooter_that_left_the_world_matches_oracle() {
    let mut hurt = 0;
    let mut last = 20.0f32;
    stage::run_stage("worldnp9thorns.golden", 90, "np9thorns", |run, _t| {
        if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            if p.living.health < last {
                hurt += 1;
            }
            last = p.living.health;
        }
    });
    eprintln!("np9thorns: the player was hurt {hurt} times");
    assert!(hurt >= 1, "the arrow never hurt the player");
}
