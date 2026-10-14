//! Differential test (D194): a creative player uses buckets, a milk bucket, boats, glass bottles, empty maps, splash potions
//! and a carrot on a stick (oracle/golden/worldcreativeuse.golden, ScenarioCreativeuse). `ServerPlayerInteractionManager.useItem`
//! puts the stack's size and damage back in creative mode, so no stack is used up. The packets of both connections and
//! every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativeuse_matches_oracle() {
    stage::run_stage("worldcreativeuse.golden", 180, "creativeuse", |run, t| {
        if t == 180 {
            let eid = run.eid;
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the player") };
            let slots: Vec<(i32, i32)> = (0..9).map(|i| p.inventory.items[i].as_ref().map_or((0, 0), |s| (s.id, s.size))).collect();
            // the bucket slot holds the saddle by now; the stacks are all kept, the lone bottle became a potion and the lone
            // empty map a filled one
            assert_eq!(slots[1], (326, 1));
            assert_eq!(slots[2], (327, 1));
            assert_eq!(slots[3], (335, 1));
            assert_eq!(slots[4], (333, 2));
            assert_eq!(slots[5], (373, 1));
            assert_eq!(slots[6], (398, 1));
            assert_eq!(slots[7], (358, 1));
            assert_eq!(slots[8], (373, 2));
        }
    });
}
