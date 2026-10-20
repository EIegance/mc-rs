//! The record of the COV3d scenario (`ScenarioCov3d`): `cdmob i:tick i:kind <NbtIo bytes>` - a wolf (entity id 95) or a horse (100) the probe
//! made from the edited NBT of a temporary mob of that kind (`Entities.create(nbt, world)`, `addEntity`; the temporary mob took a network
//! id and an entity Random seed, as in `stage/npmob.rs`). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::MobKind;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "cdmob" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let kind = match r.v(1).i() {
            95 => MobKind::Wolf,
            100 => MobKind::Horse,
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
