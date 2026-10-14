//! Differential test (D193): a creative player places blocks and items (oracle/golden/worldcreativeplace.golden,
//! ScenarioCreativeplace). `ServerPlayerInteractionManager.useBlock` puts the stack's damage and size back after
//! `ItemStack.useOn`: nothing is used up, no tool wears. The packets of both connections and every entity's state match
//! the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativeplace_matches_oracle() {
    let first = mc_golden::load("worldcreativeplace.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i() + 3, first.v(1).i() + 1, first.v(2).i() - 1);
    stage::run_stage("worldcreativeplace.golden", 160, "creativeplace", |run, t| {
        if t == 159 {
            let w = &mut run.server.world;
            let blocks = [
                ((px + 3, py, pz + 4), 1, "stone on the floor"),
                ((px + 3, py + 1, pz + 4), 1, "stone on the stone"),
                ((px, py, pz + 4), 1, "stone on the wall"),
                ((px + 1, py + 1, pz + 4), 50, "the wall torch"),
                ((px - 1, py, pz + 4), 50, "the floor torch"),
                ((px - 3, py, pz + 4), 64, "a door"),
                ((px - 2, py, pz + 4), 64, "a second door"),
                ((px + 2, py, pz + 4), 63, "the standing sign"),
                ((px + 2, py + 1, pz + 4), 68, "the wall sign"),
                ((px + 1, py, pz + 3), 26, "the bed's foot"),
                ((px + 1, py, pz + 4), 26, "the bed's head"),
                ((px - 1, py, pz + 1), 59, "wheat"),
                ((px + 3, py, pz + 1), 51, "fire"),
                ((px, py, pz + 2), 55, "redstone dust"),
                ((px + 3, py, pz + 2), 43, "a double slab"),
                ((px - 3, py, pz + 2), 92, "a cake"),
                ((px - 2, py, pz + 2), 93, "a repeater"),
                ((px - 3, py, pz + 3), 61, "a furnace"),
                ((px - 2, py, pz + 3), 54, "a chest"),
                ((px, py, pz + 3), 23, "a dispenser"),
                ((px + 2, py, pz + 3), 158, "a dropper"),
                ((px + 3, py, pz + 3), 154, "a hopper"),
                ((px + 1, py, pz + 2), 117, "a brewing stand"),
                ((px + 2, py, pz + 1), 118, "a cauldron"),
                ((px + 1, py, pz + 1), 140, "a flower pot"),
            ];
            for ((x, y, z), id, what) in blocks {
                assert_eq!(w.get_block(x, y, z), id, "{what}");
            }
            assert_ne!(w.get_block_metadata(px + 2, py, pz + 2), 0, "the jukebox holds the disc");
            // nothing is used up
            let eid = run.eid;
            let Some(Entity::Player(p)) = w.entity_map.get(&eid) else { panic!("the player") };
            let counts: Vec<i32> = (0..8).map(|i| p.inventory.items[i].as_ref().map_or(0, |s| s.size)).collect();
            assert_eq!(counts, [2, 2, 2, 2, 2, 2, 2, 2], "the third batch is not used up");
            let hanging = w.entity_map.values().filter(|e| matches!(e, Entity::Hanging(_))).count();
            assert_eq!(hanging, 3, "two paintings and an item frame");
        }
    });
}
