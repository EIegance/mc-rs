//! The records of the D201 boat-fall scenario (`ScenarioBoatfall`): `fallboat i:tick d:x d:y d:z i:kind` - a boat is added, a mob of
//! the entity id `kind` (54 zombie, 90 pig, 50 creeper) is made and added at the same spot (not initialized) and starts riding it.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "fallboat" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
        let boat = run.server.world.new_boat(x, y, z);
        assert!(run.server.add_entity_at(boat, t));
        let boat_id = *run.server.world.entity_order.last().expect("the new boat");
        let kind = match r.v(4).i() {
            54 => MobKind::Zombie,
            90 => MobKind::Pig,
            50 => MobKind::Creeper,
            k => panic!("mob kind {k} is not ported in the boatfall stage"),
        };
        let mut m = run.server.world.new_animal(kind, x, y, z);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        let mob_id = *run.server.world.entity_order.last().expect("the new mob");
        // Entity.startRiding(boat)
        run.server.world_edit_at(t, |w| {
            let e = w.entity_map.get_mut(&mob_id).expect("the mob").base_mut();
            e.riding_pitch_delta = 0.0;
            e.riding_yaw_delta = 0.0;
            e.vehicle = Some(boat_id);
            w.entity_map.get_mut(&boat_id).expect("the boat").base_mut().rider = Some(mob_id);
        });
    }
}
