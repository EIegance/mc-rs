//! Differential test (T10c; oracle/golden/worldattrmod3.golden, ScenarioAttrmod3): an attribute instance's modifier `HashSet`s keep their
//! table size when modifiers leave (13 modifiers, then two that share a bucket of a 16-table: the order in the packet depends on the
//! most the set ever held, per operation), and `LivingEntity.writeCustomNbt` (the autosave at 900) takes the equipment's modifiers off
//! the attributes and puts them on again: the maximum health / movement speed of such an entity go out in the next tick's packet,
//! the modifiers in slot order, and nothing for attributes the tracker does not send. Six pigs and the first player (armour). A
//! second player (joined at 40) watches. Both connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;

fn mob_id(run: &Run, nid: i32) -> u64 {
    *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the pig").0
}

#[test]
fn attrmod3_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // the pigs' equipment (`a2eq i:tick i:networkId i:slot <NBT>`), as the probe set it
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "a2eq" && r.v(0).i() == t).cloned().collect();
            for r in recs {
                let c = mc_core::nbt::read(r.bytes(3)).expect("a compound").compound;
                let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                let id = mob_id(run, r.v(1).i());
                match run.server.world.entity_map.get_mut(&id).expect("the pig") {
                    Entity::PathMob(m) => m.living.equipment[r.v(2).i() as usize] = Some(st),
                    _ => panic!("the pig is not a mob"),
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldattrmod3.golden", 910, "attrmod3", hooks);
}
