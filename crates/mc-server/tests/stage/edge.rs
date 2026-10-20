//! The records of the P14-P16 edge scenarios (`EdgeBase.java`) the stage driver replays: `eboat i:tick d:x d:y d:z` (an empty boat
//! added as `new BoatEntity(world, x, y, z)`).

use crate::common::*;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "eboat" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let boat = run.server.world.new_boat(r.v(1).d(), r.v(2).d(), r.v(3).d());
        assert!(run.server.add_entity_at(boat, t), "the boat is added at tick {t}");
    }
}
