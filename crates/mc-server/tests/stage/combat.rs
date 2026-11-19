//! The records of the D197 combat scenarios (`oracle/java/server-src/oracle/D197.java`): `m197 i:tick i:kind d:x d:y d:z
//! f:yaw i:n (i:slot i:id i:damage i:ne (i:ench i:level){ne} i:named [u:name]){n}` (a mob with equipment, not initialized),
//! `ctnt i:tick d:x d:y d:z i:fuse` (a primed TNT lit by nobody) and `citem i:tick d:x d:y d:z i:id i:count i:damage` (an
//! item entity). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, ItemEntity, MobKind, PrimedTntEntity};

/// Replays this tick's D197 records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "m197" | "ctnt" | "citem") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "m197" => {
                let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let mut m = match r.v(1).i() {
                    54 => run.server.world.new_animal(MobKind::Zombie, x, y, z),
                    51 => run.server.world.new_animal(MobKind::Skeleton, x, y, z),
                    90 => run.server.world.new_animal(MobKind::Pig, x, y, z),
                    92 => run.server.world.new_animal(MobKind::Cow, x, y, z),
                    120 => run.server.world.new_villager(0, x, y, z),
                    k => panic!("placed entity {k} is not known"),
                };
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                let mut o = 7;
                for _ in 0..r.v(6).i() {
                    let (slot, id, damage, ne) = (r.v(o).i() as usize, r.v(o + 1).i(), r.v(o + 2).i(), r.v(o + 3).i() as usize);
                    let mut st = mc_core::item::ItemStack::new(id, 1, damage);
                    for k in 0..ne {
                        mc_core::enchant::add_enchantment(&mut st, r.v(o + 4 + 2 * k).i(), r.v(o + 5 + 2 * k).i());
                    }
                    o += 4 + 2 * ne;
                    let named = r.v(o).i() != 0;
                    o += 1;
                    if named {
                        mc_core::anvil::set_name(&mut st, &String::from_utf16(r.units(o)).expect("a name"));
                        o += 1;
                    }
                    mc_core::world::World::mob_set_equipment(&mut m, slot, Some(st));
                }
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
            "ctnt" => {
                let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                tnt.fuse = r.v(4).i();
                if r.tokens.len() > 5 && r.v(5).i() == 1 {
                    tnt.igniter = Some(run.eid);
                }
                assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
            }
            _ => {
                let it = ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                assert!(run.server.add_entity_at(Entity::Item(it), t));
            }
        }
    }
}
