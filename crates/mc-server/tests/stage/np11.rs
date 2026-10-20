//! The records of the NP11 scenario (`ScenarioNp11`): `n11throw i:tick i:kind d:x d:y d:z d:dx d:dy d:dz f:min f:scale` (a snowball, kind
//! 11, or an egg, kind 7, shot with `dispense`). The arrows are the stage's `arrowat` records. Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, ThrownEntity, ThrownKind};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| r.op == "n11throw" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let kind = match r.v(1).i() {
            11 => ThrownKind::Snowball,
            7 => ThrownKind::Egg,
            other => panic!("a thrown kind {other} of the NP11 probe"),
        };
        let mut e = ThrownEntity::new(kind, r.v(2).d(), r.v(3).d(), r.v(4).d(), run.server.world.entity_randoms);
        e.dispense(r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).f(), r.v(9).f());
        assert!(run.server.add_entity_at(Entity::Thrown(e), t));
    }
}
