//! Differential test (D167): the tame horse's inventory (`horseinv`: ScenarioHorseinv). A saddle right-clicked onto a tame
//! horse opens the horse menu (OpenScreen 11); saddle and armour shift-clicked and swapped in and out (the leather and armour
//! sounds, the saddled / armour metadata), items the slots refuse, the menu opened from the saddle (key packet 7); the armoured
//! horse hit; a chest on a donkey, its menu through a sneak-click with 15 more slots filled and moved around; both saved
//! (`entnbt`: the inventory in the NBT, read back); the donkey killed (its items and chest drop). Both connections, every
//! entity's state and the first player's state and save data match the original's (oracle/golden/worldhorseinv.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horseinv_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            // the horses' save data, recorded by the probe before this tick, and what reading it back makes
            let wants: Vec<_> = run.records.iter().filter(|r| r.op == "entnbt" && r.v(0).i() == t).cloned().collect();
            if wants.is_empty() {
                return;
            }
            let have: Vec<_> = run
                .server
                .world
                .entity_order
                .iter()
                .filter_map(|id| match &run.server.world.entity_map[id] {
                    e @ mc_core::entity::Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Horse => Some(e.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(have.len(), wants.len(), "tick {t}: the horses");
            let ids: Vec<_> = have.iter().map(|e| e.base().network_id).collect();
            for (i, r) in wants.iter().enumerate() {
                let e = &have[i];
                let mut n = mc_core::entity_nbt::write_entity(e).expect("saved");
                zero_uuids(&mut n);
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
                    panic!("tick {t}: the saved horse {} differs", ids[i]);
                }
                // reading it back and saving it again gives the second record
                let back = run.server.world.read_entity(&mc_core::nbt::read(r.bytes(2)).unwrap().compound).expect("a horse is read");
                let mut again = mc_core::entity_nbt::write_entity(&back).expect("saved");
                zero_uuids(&mut again);
                let ours2 = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &again).expect("encodes");
                assert_eq!(ours2, r.bytes(3), "tick {t}: horse {} read back and saved again", ids[i]);
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldhorseinv.golden", 200, "horseinv", hooks);
}

fn zero_uuids(n: &mut mc_core::nbt::NbtCompound) {
    n.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
    n.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
}
