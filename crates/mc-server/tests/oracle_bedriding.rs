//! Differential test (D196): sleeping while riding (oracle/golden/worldbedriding.golden, ScenarioBedriding). At night a
//! player saddles a pig, mounts it and right-clicks a bed: `PlayerEntity.trySleep` dismounts him (the attach packet and the
//! teleport the client answers) before he lies down; he gets up with the leave-bed packet. The packets of both connections
//! and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn bedriding_matches_oracle() {
    let (mut riding, mut slept) = (false, false);
    stage::run_stage("worldbedriding.golden", 80, "bedriding", |run, _t| {
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            riding |= p.base.vehicle.is_some();
            slept |= p.living.sleeping;
        }
    });
    assert!(riding && slept, "the player rode ({riding}) and slept ({slept})");
}
