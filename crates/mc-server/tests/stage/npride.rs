//! The records of the NP4 rider scenario (`ScenarioNpride`): `nprmob i:tick i:kind d:x d:y d:z f:yaw i:flags` (a mob made by its entity
//! id and added, not initialized; flags 1: a tame horse, 2: a saddled one) and `nprmount i:tick i:riderNid i:vehicleNid`
//! (`rider.startRiding(vehicle)`). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "nprmob" | "nprmount") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        if r.op == "nprmount" {
            let (rider, vehicle) = (r.v(1).i(), r.v(2).i());
            run.server.world_edit_at(t, |w| w.mount_by_network_ids(rider, vehicle));
            continue;
        }
        let (kind, x, y, z, yaw, flags) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i());
        let w = &mut run.server.world;
        let mk = match kind {
            51 => MobKind::Skeleton,
            54 => MobKind::Zombie,
            90 => MobKind::Pig,
            92 => MobKind::Cow,
            93 => MobKind::Chicken,
            100 => MobKind::Horse,
            k => panic!("placed entity {k} is not known"),
        };
        let mut m = w.new_animal(mk, x, y, z);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        if kind == 100 {
            let h = m.living.horse.as_mut().expect("a horse");
            // setTame(true) / setSaddled(true): flags 2 and 4 of the synced horse flags
            if flags & 1 != 0 {
                h.set_flag(2, true);
            }
            if flags & 2 != 0 {
                h.set_flag(4, true);
            }
        }
        assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
    }
}
