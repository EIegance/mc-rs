//! Differential test (NP5b, the item `AttributeModifiers` tag; oracle/golden/worldattrmod.golden, ScenarioAttrmod): stacks whose
//! tag replaces the item's default attribute modifiers (an empty list: none; other operations; a display name; an unknown
//! attribute; a zero UUID) are held, swapped, worn and dropped by the player, and a zombie holds one. A second player (joined at
//! 40) watches. Both connections (the attribute packets with their modifiers, the equipment), every entity's state, the first
//! player's state and save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;

#[test]
fn attrmod_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // setTimeOfDay(15000) before the first tick
            if t == 1 {
                run.server.world.day_time = 15000;
            }
            // the zombie's held stack (`amobnbt i:tick i:networkId <NBT>`), set before its first tick as the probe did
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "amobnbt" && r.v(0).i() == t).cloned().collect();
            for r in recs {
                let nid = r.v(1).i();
                let c = mc_core::nbt::read(r.bytes(2)).expect("a compound").compound;
                let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the zombie").0;
                match run.server.world.entity_map.get_mut(&id).expect("the zombie") {
                    Entity::PathMob(m) => m.living.equipment[0] = Some(st),
                    _ => panic!("the zombie is not a mob"),
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldattrmod.golden", 160, "attrmod", hooks);
}
