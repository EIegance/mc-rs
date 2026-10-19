//! The records of the NP3 damage-matrix scenario (`ScenarioNpdmg`): `nparrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale
//! i:shooter` (an arrow made by hand and `dispense`d; shooter 0: nobody's, -1: the first player, else a network id),
//! `npcrystal i:tick d:x d:y d:z f:yaw` (an ender crystal, `setPositionAndAngles`) and `npproj i:tick i:kind i:shooter d:x d:y d:z
//! d:ax d:ay d:az` (a large fireball (0) or a wither skull (2) with no shooter). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{ArrowEntity, CrystalEntity, Entity};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "nparrow" | "npcrystal" | "npproj" | "npkill") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "nparrow" => {
                let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                let who = match r.v(9).i() {
                    0 => None,
                    -1 => Some(run.eid),
                    nid => Some(*run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the shooter")),
                };
                if let Some(id) = who {
                    a.shooter = Some(id);
                    a.shooter_network_id = run.server.world.entity_map[&id].base().network_id;
                }
                assert!(run.server.add_entity_at(Entity::Arrow(a), t));
            }
            "npcrystal" => {
                let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
                run.server.world_edit_at(t, |w| {
                    let mut c = CrystalEntity::new(w.entity_randoms);
                    c.place(x, y, z, yaw);
                    assert!(w.add_entity(Entity::Crystal(c)));
                });
            }
            "npkill" => {
                // Entity.remove() between ticks: flagged dead; the world's pass drops it
                let nid = r.v(1).i();
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the entity to remove").0;
                run.server.world.entity_map.get_mut(&id).expect("the entity").base_mut().removed = true;
            }
            _ => {
                assert_eq!(r.v(2).i(), 0, "a projectile with no shooter");
                let f = run.server.world.probe_projectile(r.v(1).i(), None, r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).d());
                assert!(run.server.add_entity_at(Entity::Fireball(f), t));
            }
        }
    }
}
