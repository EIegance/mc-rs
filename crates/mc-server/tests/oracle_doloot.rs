//! Differential test (parity audit, combat): the experience a dead player drops needs the gamerule doMobLoot
//! (`LivingEntity.tickPostDeath`). Four deaths in a row with 10 levels, the rule true, false, true, false
//! (oracle/golden/worlddoloot.golden, ScenarioDoloot): the orbs appear in the first and third only.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn doloot_matches_oracle() {
    let mut orbs_seen = 0usize;
    let mut prev = 0usize;
    stage::run_stage("worlddoloot.golden", 350, "doloot", |run, _t| {
        let now = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::XpOrb(_))).count();
        if now > prev {
            orbs_seen += 1;
        }
        prev = now;
    });
    assert!(orbs_seen >= 2, "the orbs of the two deaths with doMobLoot on: {orbs_seen}");
}
