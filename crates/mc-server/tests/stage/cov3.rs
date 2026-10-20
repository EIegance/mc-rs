//! The records of the COV3a / COV3b scenarios (`ScenarioCov3a`, `ScenarioCov3b`): `oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra`
//! (an entity of the dimension soaks' kinds, `Dimmake.make`: [`add_probe_entity`]). The rest are the stage's own records and the NP3
//! damage matrix's (`nparrow`, `npproj`, `npcrystal`). Replayed in record order, before the tick.

use crate::common::*;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "oent" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let (kind, x, y, z, v, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), (r.v(5).d(), r.v(6).d(), r.v(7).d()), r.v(8).i());
        run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, v, extra));
    }
}
