//! Differential test (D197): a player dies of the thorns of a mob (oracle/golden/worldthornskill.golden, ScenarioThornskill).
//! The player strikes a zombie in an iron chestplate with thorns XXXI: the roll `nextFloat() < 0.15F * level` always succeeds
//! and the damage is `level - 10`, a `thorns` source whose attacker is the zombie (scaled with the difficulty, not a player's
//! blow), so the death message is `death.attack.thorns` with the zombie's name. The packets of both connections and every
//! entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn thornskill_matches_oracle() {
    let mut died = false;
    stage::run_stage("worldthornskill.golden", 120, "thornskill", |run, _t| {
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            died |= p.living.health <= 0.0;
        }
    });
    assert!(died, "the player died");
}
