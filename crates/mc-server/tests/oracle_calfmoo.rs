//! Differential test (parity read 2026-11-12, animals row 4): `FollowParentGoal.canStart` uses `getEntitiesOfType(childAnimal
//! .getClass(), ..)` (`isAssignableFrom`): a baby cow also follows the nearest adult mooshroom, a baby mooshroom only a mooshroom
//! (ScenarioCalfmoo, oracle/golden/worldcalfmoo.golden). Every packet of both connections and every entity's state match the
//! original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn calfmoo_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // `calfbaby i:tick i:networkId`: setBreedingAge(-24000) on the mob just placed
            for r in run.records.at_tick(t).filter(|r| r.op == "calfbaby" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let nid = r.v(1).i();
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the calf").0;
                run.server.world.entity_set_breeding_age(id, -24000);
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldcalfmoo.golden", 400, "calfmoo", hooks);
}
