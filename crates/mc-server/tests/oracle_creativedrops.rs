//! Differential test (P22): what breaking a mob head and a piston head drops (oracle/golden/worldcreativedrops.golden,
//! ScenarioCreativedrops). In creative, `SkullBlock.beforeMinedByPlayer` marks the skull (metadata | 8) so that its
//! `onRemoved` drops nothing, and `PistonHeadBlock.beforeMinedByPlayer` removes the piston behind the head with no drop;
//! in survival the same breaks drop the skull, and the head's `onRemoved` drops the piston (or the sticky piston) behind
//! it. The packets of both connections and every entity's state, the item entities included, match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativedrops_matches_oracle() {
    // the first skull put is the creative skull at (px - 1, py, pz + 1) (the redstone blocks are put before the stage)
    let first = mc_golden::load("worldcreativedrops.golden")
        .iter()
        .find(|r| r.op == "put" && r.v(3).i() == 144)
        .cloned()
        .expect("a skull put");
    let (px, py, pz) = (first.v(0).i() + 1, first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldcreativedrops.golden", 480, "creativedrops", |run, t| {
        if t == 480 {
            let w = &mut run.server.world;
            // every skull and piston head is gone, and so is the piston behind each of them
            assert_eq!(w.get_block(px - 1, py, pz + 1), 0, "the creative skull is gone");
            assert_eq!(w.get_block(px + 1, py, pz + 1), 0, "the other creative skull is gone");
            assert_eq!(w.get_block(px - 2, py, pz + 2), 0, "the creative piston went with its head");
            assert_eq!(w.get_block(px + 2, py, pz + 2), 0, "the creative sticky piston went with its head");
            // the horizontal head (facing west) and its base to the east
            assert_eq!(w.get_block(px + 2, py, pz + 1), 0, "the west-facing head is gone");
            assert_eq!(w.get_block(px + 3, py, pz + 1), 0, "its base went with no drop");
            assert_eq!(w.get_block(px - 3, py, pz + 3), 0, "the survival skull is gone");
            assert_eq!(w.get_block(px + 3, py, pz + 3), 0, "the survival piston went with its head");
            assert_eq!(w.get_block(px, py, pz + 4), 0, "the survival sticky piston went with its head");
            // the survival breaks dropped the skull and both pistons (the creative ones dropped nothing)
            let drops = |id: i32| w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if i.stack.id == id)).count();
            assert_eq!(drops(397), 1, "one skull from the survival break");
            assert_eq!(drops(33), 1, "the piston behind the survival head");
            assert_eq!(drops(29), 1, "the sticky piston behind the survival head");
        }
    });
}
