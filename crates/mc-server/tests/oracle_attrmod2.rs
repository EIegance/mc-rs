//! Differential test (T10a, the survivors of the NP5b mutation run; oracle/golden/worldattrmod2.golden, ScenarioAttrmod2): stacks whose
//! `AttributeModifiers` tag has 12 and 14 modifiers (the item's `HashMultimap` sets: a 16-table still holds twelve, the 14 are in a
//! 32-table; two of each in one bucket, so the put order shows in the attribute packet), the same UUID under two attributes and the
//! same attribute with another UUID (all kept), a repeated (attribute, UUID) pair (the first kept), a modifier with no `Operation` /
//! `Amount` (0, 0.0), and a pig hit with attack damage modifiers of operations 0 and 1. A zombie holding a sword and a helmet with
//! modifiers is saved (`writeCustomNbt` takes the equipment's modifiers off the attributes). A second player (joined at 40) watches.
//! Both connections, every entity's state, the first player's state and save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;

fn mob_id(run: &Run, nid: i32) -> u64 {
    *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the zombie").0
}

#[test]
fn attrmod2_matches_oracle() {
    let mut saved = 0;
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // setTimeOfDay(15000) before the first tick
            if t == 1 {
                run.server.world.day_time = 15000;
            }
            // the zombie's equipment (`a2eq i:tick i:networkId i:slot <NBT>`), set before its first tick as the probe did
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "a2eq" && r.v(0).i() == t).cloned().collect();
            for r in recs {
                let c = mc_core::nbt::read(r.bytes(3)).expect("a compound").compound;
                let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                let id = mob_id(run, r.v(1).i());
                match run.server.world.entity_map.get_mut(&id).expect("the zombie") {
                    Entity::PathMob(m) => m.living.equipment[r.v(2).i() as usize] = Some(st),
                    _ => panic!("the zombie is not a mob"),
                }
            }
            // the zombie's save data (`a2save i:tick i:networkId <NBT>`) against ours
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "a2save" && r.v(0).i() == t).cloned().collect();
            for r in recs {
                let id = mob_id(run, r.v(1).i());
                let e = run.server.world.entity_map[&id].clone();
                let mut n = mc_core::entity_nbt::write_entity(&e).expect("saved");
                n.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
                n.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
                let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &n).expect("encodes");
                if ours != r.bytes(2) {
                    let w = mc_core::nbt::read(r.bytes(2)).unwrap().compound;
                    for (k, v) in w.iter() {
                        match n.get_j(k) {
                            None => eprintln!("missing {k}"),
                            Some(o) if format!("{o:?}") != format!("{v:?}") => eprintln!("{k}: want {v:?} have {o:?}"),
                            _ => {}
                        }
                    }
                    for (k, _) in n.iter() {
                        if w.get_j(k).is_none() {
                            eprintln!("extra {k}");
                        }
                    }
                    panic!("tick {t}: the zombie's save data differs");
                }
                saved += 1;
                // (writing a mob's data takes the modifiers of its equipment off its attributes and puts them back: each marks the
                // attribute dirty, so the tracker sends the maximum health and the movement speed next tick; the port's write works on a copy)
                if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                    m.living.max_health_dirty = true;
                    m.living.speed_dirty = true;
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldattrmod2.golden", 150, "attrmod2", hooks);
    assert_eq!(saved, 1);
}
