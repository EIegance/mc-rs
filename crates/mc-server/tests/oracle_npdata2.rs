//! Differential test (T10a, the survivors of the NP5 mutation run; oracle/golden/worldnpdata2.golden, ScenarioNpdata2): two filled
//! maps of an odd width (65 x 64, 127 x 33: the margin `(128 - width) / 2`), a thrown potion read from save data whose item has a
//! `CustomPotionEffects` tag (read and written again, then it lands on a pig), custom potions drunk with water breathing, saturation
//! and fire resistance / invisibility / night vision (the colour of the effects in the metadata), and three dispensers with flint and
//! steel (Unbreaking III and I, new and worn) pulsed 20 times each (a point of damage that Unbreaking ignores leaves the stack as it is).
//! A second player (joined at 40) watches. Both connections, every entity's state, the first player's state and save data match
//! the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

/// Replays the probe's dispenser set-ups of tick `t` (as `oracle_npdata`), the map files it wrote and the thrown potion it made
/// from save data (`exent i:tick i:idx i:add x:input x:saved-again`: read, written again against the probe's bytes, then added).
fn replay(run: &mut Run, t: i32, checked: &mut i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "dfill" | "ditem" | "npmap" | "exent") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "dfill" => {
                for x in r.v(1).i()..=r.v(4).i() {
                    for y in r.v(2).i()..=r.v(5).i() {
                        for z in r.v(3).i()..=r.v(6).i() {
                            set_block_at(run, t, x, y, z, r.v(7).i(), r.v(8).i(), r.v(9).i());
                        }
                    }
                }
            }
            "ditem" => {
                let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
                let c = mc_core::nbt::read(r.bytes(5)).expect("a compound").compound;
                let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                run.server.world_edit_at(t, |w| w.dispenser_set_item(x, y, z, slot, st));
            }
            "npmap" => {
                let id = r.v(1).i();
                let root = mc_core::nbt::read(r.bytes(2)).expect("a compound").compound;
                let data = root.get_compound("data").expect("the data compound");
                let m = mc_core::world::MapData::from_nbt(data).expect("a map");
                run.server.world.maps.insert(id, m);
            }
            _ => {
                let idx = r.v(1).i();
                let input = mc_core::nbt::read(r.bytes(3)).expect("a compound").compound;
                // (the probe made an entity of its own to get this save data: it took an id and a Random seed)
                run.server.world.next_network_id += 1;
                run.server.world.entity_randoms += 1;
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
                *checked += 1;
                let mut added = false;
                run.server.world_edit_at(t, |w| added = w.add_existing_entity(e).is_some());
                assert!(added, "exent {idx}: added");
            }
        }
    }
    // the dispensers' own Randoms, pinned at the stage (`circpin i:x i:y i:z l:seed`, no tick)
    if t == 2 {
        for r in run.records.iter().filter(|r| r.op == "circpin") {
            run.server.world.pin_dispenser_random(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).l());
        }
    }
}

#[test]
fn npdata2_matches_oracle() {
    let mut checked = 0;
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // setTimeOfDay(15000) before the first tick
            if t == 1 {
                run.server.world.day_time = 15000;
            }
            replay(run, t, &mut checked);
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldnpdata2.golden", 340, "npdata2", hooks);
    assert_eq!(checked, 1);
}
