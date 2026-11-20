//! The records of the NP2b loot scenario (`ScenarioNploot`): `nlmob i:tick i:kind d:x d:y d:z f:yaw i:slot i:id` (a zombie or a skeleton
//! made by its entity id, not initialized, with a stack in a slot unless the slot is -1, that picks up loot) and `nldrop i:tick i:id
//! i:meta i:ench i:lvl d:x d:y d:z` (an item entity added between ticks). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};
use mc_core::item::ItemStack;

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "nlmob" | "nldrop") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "nlmob" => {
                let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let mk = match kind {
                    54 => MobKind::Zombie,
                    51 => MobKind::Skeleton,
                    k => panic!("placed entity {k} is not known"),
                };
                let mut m = run.server.world.new_animal(mk, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                if r.v(6).i() >= 0 {
                    mc_core::world::World::mob_set_equipment(&mut m, r.v(6).i() as usize, Some(ItemStack::new(r.v(7).i(), 1, 0)));
                }
                // setCanPickupLoot(true)
                m.living.pickup_loot = true;
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
            _ => {
                let mut st = ItemStack::new(r.v(1).i(), 1, r.v(2).i());
                if r.v(3).i() >= 0 {
                    mc_core::world::World::item_add_enchantment(&mut st, r.v(3).i(), r.v(4).i());
                }
                let it = mc_core::entity::ItemEntity::new(r.v(5).d(), r.v(6).d(), r.v(7).d(), st);
                assert!(run.server.add_entity_at(Entity::Item(it), t));
            }
        }
    }
}
