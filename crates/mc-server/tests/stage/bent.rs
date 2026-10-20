//! The record of the COV3b block-entity scenario (`ScenarioBentnbt`): `benbt i:tick i:x i:y i:z <tag> <written back>` (a block entity made
//! from a tag by `BlockEntity.fromNbt` and set with `setBlockEntity` right after the block, and the tag it writes). Replayed in record
//! order, before the tick, after the stage's `putlate` records.

use crate::common::*;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| r.op == "benbt" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
        let tag = mc_core::nbt::read(r.bytes(4)).expect("the tag").compound;
        let (be, bx, by, bz) = mc_core::chunk::block_entity_from_nbt(&tag).expect("a block entity of the tag");
        assert_eq!((bx, by, bz), (x, y, z));
        // (read into the block entity the block made)
        run.server.world_edit_at(t, |w| *w.get_block_entity(x, y, z).expect("the block's block entity") = be);
        let have = run.server.world.get_block_entity(x, y, z).expect("the block entity").write_nbt(x, y, z);
        let ours = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &have).expect("encodes");
        let want = r.bytes(5).to_vec();
        if ours != want {
            let w = mc_core::nbt::read(&want).unwrap().compound;
            eprintln!("tick {t}: the block entity at {x},{y},{z}: tag {tag:?}\n  want {w:?}\n  have {have:?}");
            panic!("the block entity read from its tag writes another tag");
        }
    }
}

/// Replays this tick's `leashnbt i:tick i:kind <NbtIo bytes>` records (`ScenarioLeashid`): a mob the probe made from the edited NBT of a
/// temporary mob of the entity id `kind` (the temporary one took a network id and an entity Random seed, as in `stage/npmob.rs`).
pub fn apply_leash(run: &mut Run, t: i32) {
    use mc_core::entity::MobKind;
    let recs: Vec<_> = run.records.iter().filter(|r| r.op == "leashnbt" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let kind = match r.v(1).i() {
            90 => MobKind::Pig,
            91 => MobKind::Sheep,
            92 => MobKind::Cow,
            k => panic!("a temporary mob of entity id {k}"),
        };
        let parsed = mc_core::nbt::read(r.bytes(2)).expect("the recorded NBT");
        run.server.world_edit_at(t, |w| {
            let _ = w.new_animal(kind, 0.0, 0.0, 0.0);
            w.entity_randoms += 1;
            w.next_network_id += 1;
            let e = w.read_entity(&parsed.compound).expect("the mob reads back");
            assert!(w.add_read_entity(e).is_some(), "the mob is added");
        });
    }
}
