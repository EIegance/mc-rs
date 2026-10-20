//! The records of the NP8 world scenario (`ScenarioNp8world`): `n8exp i:tick l:seed d:x d:y d:z f:power` (the world's Random pinned to a
//! seed, then `explode(null, x, y, z, power, false, true)`), `n8ptp i:tick d:x d:y d:z f:yaw` (the player put somewhere:
//! `setPositionAndAngles`), `n8tnt i:tick d:x d:y d:z i:fuse` (a primed TNT), `n8rmbe i:tick i:x i:y i:z` (`World.removeBlockEntity`
//! between ticks) and `n8ent i:tick i:kind d:x d:y d:z i:extra` (T10b, `ScenarioNp8push`: an entity of a kind `oent` knows, at rest).
//! Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, PrimedTntEntity};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "n8exp" | "n8ptp" | "n8tnt" | "n8rmbe" | "n8ent") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "n8exp" => {
                let (seed, x, y, z, power) = (r.v(1).l(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                run.server.world_edit_at(t, |w| {
                    w.random.set_seed(seed);
                    w.explode_full(None, x, y, z, power, true, false);
                });
            }
            "n8ptp" => {
                let eid = run.eid;
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), 0.0);
                }
                run.server.world.sync_player_pos_from_map(eid);
            }
            "n8tnt" => {
                let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                tnt.fuse = r.v(4).i();
                assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
            }
            "n8ent" => {
                let (kind, x, y, z, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).i());
                run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, (0.0, 0.0, 0.0), extra));
            }
            _ => run.server.world.remove_block_entity_between_ticks(r.v(1).i(), r.v(2).i(), r.v(3).i()),
        }
    }
}
