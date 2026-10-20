//! The records of the NP6 horse scenario (`ScenarioNpmob`): `npmnbt i:tick x:<NbtIo bytes>` - a horse the probe made from a
//! temporary horse's edited NBT (`Entities.create(nbt, world)`, `addEntity`). The temporary horse took a network id, an entity
//! Random seed and the constructor's `Math.random()` draws, so the replay makes a throw-away horse first. Replayed before the tick.

use crate::common::*;
use mc_core::entity::MobKind;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "npmnbt" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let parsed = mc_core::nbt::read(r.bytes(1)).expect("the recorded NBT");
        run.server.world_edit_at(t, |w| {
            // the temporary horse the probe took the base NBT of
            let _ = w.new_animal(MobKind::Horse, 0.0, 0.0, 0.0);
            w.entity_randoms += 1;
            w.next_network_id += 1;
            let e = w.read_entity(&parsed.compound).expect("the horse reads back");
            assert!(w.add_read_entity(e).is_some(), "the horse is added");
        });
    }
}
