//! Differential test (S1 crash sweep): entities made from save data the game never writes (`exoticnbt`: ScenarioExoticnbt): falling
//! blocks with `TileEntityData` / `TileID` 0, minecarts with a custom display block (a block that does not exist among them), pigs with
//! a knockback resistance (base 5; modifiers of operation 1 and 2), with 14 and 30 attribute modifiers (the written order of a
//! `HashSet` past 12 and 24), and effects with ids that do not exist. Each entity is read from the probe's input and written again:
//! the bytes are the original's; the ones that were added to the world (sand that lands, the carts, the pigs the player hits) are
//! then compared tick by tick: both connections, every entity's state, the first player's state and save data.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn exoticnbt_matches_oracle() {
    let mut checked = 0;
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            for r in run.records.iter().filter(|r| r.op == "exent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let idx = r.v(1).i();
                let input = mc_core::nbt::read(r.bytes(3)).expect("a compound").compound;
                // (the probe made an entity of its own to get this save data: it took an id and a Random seed)
                run.server.world.next_network_id += 1;
                run.server.world.entity_randoms += 1;
                if input.get_string("id").is_some_and(|i| i.to_string() == "Pig") {
                    // (a living entity's constructor: Math.random() for the yaw, its smoothing and the walk animation)
                    for _ in 0..3 {
                        run.server.world.math_random.next_double();
                    }
                }
                let e = run.server.world.read_entity(&input).unwrap_or_else(|| panic!("exent {idx}: the entity is not read"));
                let mut n = mc_core::entity_nbt::write_entity(&e).expect("saved");
                n.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
                n.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
                let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &n).expect("encodes");
                if ours != r.bytes(4) {
                    let w = mc_core::nbt::read(r.bytes(4)).unwrap().compound;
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
                    panic!("tick {t}: exent {idx}: the entity read and saved again differs");
                }
                checked += 1;
                if r.v(2).i() != 0 {
                    // (reading made the entity as its constructor does; adding it takes nothing more)
                    let mut added = false;
                    run.server.world_edit_at(t, |w| added = w.add_existing_entity(e).is_some());
                    assert!(added, "exent {idx}: added");
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldexoticnbt.golden", 90, "exoticnbt", hooks);
    assert_eq!(checked, 13);
}
