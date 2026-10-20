//! Differential test (T10d; oracle/golden/worldattrmod4.golden, ScenarioAttrmod4): equipment modifiers on `generic.followRange`
//! change the value the navigation (the search range of a path) and the target goals (`TrackTargetGoal.getFollowRange`) read: six
//! zombies 30 blocks from the player with a range 0.03 above or below their distance (a helmet's operation 0, a held stack's
//! operation 1, boots' operation 2, a mix; one replaced twice), five pigs with search ranges of 1.6, 40, 4, 1 and 16. The
//! save cycles: `save-all` (200), the probe's per-tick `writeNbt` hash with the live stacks' UUIDs zeroed (250 .. 339), and a chunk
//! unload (the operator leaves at 360, comes back at 470: the pigs are read from the files). Both connections and every entity's
//! state match the original's.

mod common;
mod stage;
use common::*;

use mc_core::entity::Entity;

fn mob_id(run: &Run, nid: i32) -> u64 {
    *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob").0
}

#[test]
fn attrmod4_matches_oracle() {
    stage::run_stage("worldattrmod4.golden", 560, "attrmod4", |run, t| {
        // `save-all`: the players and the chunks are saved after the tick (the host's `save`, without the files): the equipment's
        // modifiers come off the attributes and go on again
        if std::mem::take(&mut run.server.net().save_requested) {
            run.server.world.touch_saved_tags();
        }
        // the mobs' equipment (`a2eq i:tick i:networkId i:slot <NBT>`) the probe set before tick t + 1
        let recs: Vec<_> = run.records.iter().filter(|r| r.op == "a2eq" && r.v(0).i() == t + 1).cloned().collect();
        for r in recs {
            let c = mc_core::nbt::read(r.bytes(3)).expect("a compound").compound;
            let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
            let id = mob_id(run, r.v(1).i());
            match run.server.world.entity_map.get_mut(&id).expect("the mob") {
                Entity::PathMob(m) => m.living.equipment[r.v(2).i() as usize] = Some(st),
                _ => panic!("not a mob"),
            }
        }
    });
}
