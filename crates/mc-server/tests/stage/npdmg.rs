//! The records of the NP3 damage-matrix scenario (`ScenarioNpdmg`): `nparrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale
//! i:shooter` (an arrow made by hand and `dispense`d; shooter 0: nobody's, -1: the first player, else a network id),
//! `npcrystal i:tick d:x d:y d:z f:yaw` (an ender crystal, `setPositionAndAngles`) and `npproj i:tick i:kind i:shooter d:x d:y d:z
//! d:ax d:ay d:az` (a large fireball (0) or a wither skull (2) with no shooter). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{ArrowEntity, CrystalEntity, Entity, MobKind};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "nparrow" | "npcrystal" | "npproj" | "npkill" | "npmob") && r.v(0).i() == t).cloned().collect();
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
            // a mob made by its entity id, not initialized (ScenarioNpdmg2: `npmob i:tick i:kind d:x d:y d:z f:yaw`)
            "npmob" => {
                let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let w = &mut run.server.world;
                let mut m = match kind {
                    50 => w.new_animal(MobKind::Creeper, x, y, z),
                    51 => w.new_animal(MobKind::Skeleton, x, y, z),
                    52 => w.new_animal(MobKind::Spider, x, y, z),
                    54 => w.new_animal(MobKind::Zombie, x, y, z),
                    55 => w.new_animal(MobKind::Slime, x, y, z),
                    58 => w.new_animal(MobKind::Enderman, x, y, z),
                    62 => w.new_animal(MobKind::MagmaCube, x, y, z),
                    64 => w.new_animal(MobKind::Wither, x, y, z),
                    57 => w.new_animal(MobKind::ZombiePigman, x, y, z),
                    59 => w.new_animal(MobKind::CaveSpider, x, y, z),
                    60 => w.new_animal(MobKind::Silverfish, x, y, z),
                    61 => w.new_animal(MobKind::Blaze, x, y, z),
                    66 => w.new_animal(MobKind::Witch, x, y, z),
                    97 => w.new_snow_golem(x, y, z),
                    99 => w.new_iron_golem(x, y, z),
                    k => panic!("placed entity {k} is not known"),
                };
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                // (`setEquipment(0, bow)`: a skeleton takes the bow's ranged attack goal)
                if r.v(6).i() == 1 {
                    mc_core::world::World::mob_set_equipment(&mut m, 0, Some(mc_core::item::ItemStack::new(261, 1, 0)));
                }
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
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
