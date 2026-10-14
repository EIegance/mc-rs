//! Differential test (D194): a creative player mines (oracle/golden/worldcreativemine.golden, ScenarioCreativemine).
//! `ServerPlayerInteractionManager.tryMineBlock` in creative mode: the break event, `beforeMinedByPlayer` (a bed's foot, a
//! door's lower half and the piston behind a head go first, a skull is marked), the removal, `onBroken`, a block update
//! for the player; nothing drops and no item wears; a sword in hand mines nothing. The packets of both connections and
//! every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativemine_matches_oracle() {
    let first = mc_golden::load("worldcreativemine.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i() + 3, first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldcreativemine.golden", 110, "creativemine", |run, t| {
        if t == 110 {
            let w = &mut run.server.world;
            // the floor under the fire stays; the piston, its head and the redstone block are gone
            assert_eq!(w.get_block(px - 3, py - 1, pz + 4), 1, "the stone under the fire stays");
            assert_eq!(w.get_block(px - 3, py, pz + 4), 0, "the fire is put out");
            assert_eq!(w.get_block(px + 1, py, pz + 4), 0, "bedrock is mined in creative mode");
            assert_eq!(w.get_block(px + 2, py, pz + 4), 0, "the foot goes with the head of the bed");
            assert_eq!(w.get_block(px - 2, py, pz + 3), 0, "the piston went with its head");
            // (the items in the world are the scenery's, from the terrain the stage was cut into; the comparison with the
            // original covers every item entity)
            assert!(w.entity_map.values().any(|e| matches!(e, Entity::Item(_))));
        }
    });
}
