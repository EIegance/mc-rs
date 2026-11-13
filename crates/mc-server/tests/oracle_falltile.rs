//! Differential tests (parity audit parity-read-blocks): falling blocks of any block id, made from save data as `/summon FallingSand`
//! makes them (`falltile`: ScenarioFalltile): the landing places the block with its metadata when its own `canBePlaced` allows, merges
//! `TileEntityData` into the placed block entity, and else drops the item with `getDropItemMetadata(metadata)`. Each entity is read from
//! the probe's input and written again (the bytes are the original's), then every tick compared: both connections, every entity's state,
//! the first player's state and save data. And the locked chest (95), which removes itself on its random tick (`lockedchest`).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn falltile_matches_oracle() {
    let mut checked = 0;
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            for r in run.records.iter().filter(|r| r.op == "exent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                assert!(ours == r.bytes(4), "tick {t}: exent {idx}: the entity read and saved again differs");
                checked += 1;
                let mut added = false;
                run.server.world_edit_at(t, |w| added = w.add_existing_entity(e).is_some());
                assert!(added, "exent {idx}: added");
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldfalltile.golden", 90, "falltile", hooks);
    assert_eq!(checked, 14);
}

/// Two layers of locked chests in the ticking chunks: each is removed by its first random tick.
#[test]
fn lockedchest_matches_oracle() {
    d164::run_scenario("worldlockedchest.golden", 300, "lockedchest", d164::Hooks::none());
}
