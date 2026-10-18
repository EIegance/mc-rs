//! Differential test (S1 crash sweep): a map wall that survives a chunk unload (`mapframe`: ScenarioMapframe). An operator in
//! creative flight teleports 500 blocks away, builds a slab and a wall in the air, makes two maps (the first held, painted), hangs
//! two item frames with a map each (turned twice and three times), `save-all`; he teleports back to the spawn (the chunks of the
//! wall are unloaded and saved with the frames) and again to the wall (the chunks are read from the files: the frames are read back
//! with `ItemFrameEntity.readCustomNbt` and a map in them and send it again). The frames' save data (as saved, and read back and
//! saved again) before and after, both connections, every entity's state and the maps' save data match the original's
//! (oracle/golden/worldmapframe.golden).

mod common;
mod stage;

use mc_core::entity::{Entity, HangingKind};

fn zero_uuids(n: &mut mc_core::nbt::NbtCompound) {
    n.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
    n.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
}

/// The item frames' save data recorded before tick `phase` (`entnbt i:phase i:index x:saved x:read back and saved again`).
fn check_frames(run: &mut common::Run, phase: i32) {
    let wants: Vec<_> = run.records.iter().filter(|r| r.op == "entnbt" && r.v(0).i() == phase).cloned().collect();
    let world = &run.server.world;
    let have: Vec<Entity> = world
        .entity_order
        .iter()
        .filter_map(|id| match &world.entity_map[id] {
            e @ Entity::Hanging(h) if matches!(h.kind, HangingKind::ItemFrame { .. }) && !h.base.removed => Some(e.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(have.len(), wants.len(), "phase {phase}: the item frames");
    assert!(!have.is_empty(), "phase {phase}: there are frames");
    for (i, r) in wants.iter().enumerate() {
        let mut n = mc_core::entity_nbt::write_entity(&have[i]).expect("saved");
        zero_uuids(&mut n);
        let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &n).expect("encodes");
        assert!(ours == r.bytes(2), "phase {phase}: the saved frame {i} differs: want {:?} have {:?}", mc_core::nbt::read(r.bytes(2)).map(|x| x.compound), n);
        let back = run.server.world.read_entity(&mc_core::nbt::read(r.bytes(2)).unwrap().compound).expect("a frame is read");
        let mut again = mc_core::entity_nbt::write_entity(&back).expect("saved");
        zero_uuids(&mut again);
        let ours2 = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &again).expect("encodes");
        assert!(ours2 == r.bytes(3), "phase {phase}: frame {i} read back and saved again differs");
    }
}

#[test]
fn mapframe_matches_oracle() {
    stage::run_stage("worldmapframe.golden", 340, "mapframe", |run, t| {
        // (the probe records before its tick t + 1: the state after tick t)
        if t == 140 {
            check_frames(run, 141);
        }
        if t == 299 {
            check_frames(run, 300);
        }
        if t == 338 {
            let recorded: Vec<i32> = run.records.iter().filter(|r| r.op == "mapnbt").map(|r| r.v(0).i()).collect();
            let ours: Vec<i32> = run.server.world.maps.keys().copied().collect();
            assert_eq!(ours, recorded, "the maps that exist");
            for r in run.records.iter().filter(|r| r.op == "mapnbt").cloned().collect::<Vec<_>>() {
                let id = r.v(0).i();
                let have = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &run.server.world.maps[&id].to_nbt()).expect("encodes");
                assert!(have == r.bytes(1), "the save data of map_{id} differs");
            }
        }
    });
}
