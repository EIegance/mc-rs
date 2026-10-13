//! Differential test (D164): paintings and item frames (`hanging`: ScenarioHanging). An enclosure of walls around the
//! player in which paintings are placed (the motive chosen over the ones that fit), item frames put on a wall, filled,
//! turned, emptied by hitting, paintings broken by hitting, and some left without their wall (the 101st tick finds
//! out). A second player (joined at 40) watches. Both connections, every entity's state, the first player's state and
//! save data, and the hanging entities' own save data match the original's
//! (oracle/golden/worldhanging.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;
use mc_core::entity::Entity;

#[test]
fn hanging_match_oracle() {
    let mut checked = 0usize;
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            // the hanging entities' save data (the probe records it before tick 400)
            let wants: Vec<_> = run.records.iter().filter(|r| r.op == "hnbt" && r.v(0).i() == t).cloned().collect();
            if wants.is_empty() {
                return;
            }
            let have: Vec<_> = run
                .server
                .world
                .entity_order
                .iter()
                .filter_map(|id| match &run.server.world.entity_map[id] {
                    e @ Entity::Hanging(_) => Some(e),
                    _ => None,
                })
                .collect();
            assert_eq!(have.len(), wants.len(), "tick {t}: the hanging entities");
            for (e, r) in have.iter().zip(&wants) {
                assert_eq!(e.base().network_id, r.v(1).i());
                let mut n = mc_core::entity_nbt::write_entity(e).expect("saved");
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
                    panic!("tick {t}: the save data of entity {} differs", r.v(1).i());
                }
            }
            checked += have.len();
        }),
        after: Box::new(|run: &mut Run, t: i32| {
            // reading the saved entities back (Entities.create) and saving them again gives the same data
            if t == 420 {
                for r in run.records.iter().filter(|r| r.op == "hnbt").cloned().collect::<Vec<_>>() {
                    let n = mc_core::nbt::read(r.bytes(2)).unwrap().compound;
                    let e = run.server.world.read_entity(&n).expect("a hanging entity is read");
                    let again = mc_core::entity_nbt::write_entity(&e).expect("saved");
                    let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &again).expect("encodes");
                    assert_eq!(ours, r.bytes(2), "reading entity {} back and saving it changes it", r.v(1).i());
                }
            }
        }),
    };
    d164::run_scenario("worldhanging.golden", 420, "hanging", hooks);
    assert!(checked > 0, "no saved hanging entities were checked");
}
