//! Differential test (NP10; oracle/golden/worldnp10thorns.golden, ScenarioNp10thorns, and worldnp10thorns2.golden, ScenarioNp10thorns2): the
//! thorns damage to the shooter of an arrow that is a player who has left the world. The second player shoots an arrow at the first, who
//! wears thorns armour, and then leaves (his connection is lost) or dies and respawns; the arrow hits two ticks later and the thorns hurt
//! the removed player object (its hurt sound, its Random). The packets and every entity's state match the original's.

mod common;
mod stage;

fn run(golden: &str, name: &str) {
    let mut hurt = 0;
    let mut last = 20.0f32;
    stage::run_stage(golden, 100, name, |run, _t| {
        if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            if p.living.health < last {
                hurt += 1;
            }
            last = p.living.health;
        }
    });
    eprintln!("{name}: the player was hurt {hurt} times");
    assert!(hurt >= 1, "the arrow never hurt the player");
}

#[test]
fn np10_thorns_hurt_a_player_shooter_who_quit_matches_oracle() {
    run("worldnp10thorns.golden", "np10thorns");
}

#[test]
fn np10_thorns_hurt_a_player_shooter_who_respawned_matches_oracle() {
    run("worldnp10thorns2.golden", "np10thorns2");
}
