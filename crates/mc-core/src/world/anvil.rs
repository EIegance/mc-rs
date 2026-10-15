//! The anvil in the world (D164): `AnvilMenu`'s result slot wearing the block (`anvil_used`), the falling anvil
//! (`FallingBlockEntity.takeFallDamage`: the entities under it take `Math.min(floor((ceil(distance - 1)) * 2), 40)`, the
//! anvil may break), and what an `ANVIL` / `FALLING_BLOCK` damage source does to the entities it meets.
//!
//! Not ported (panics): an anvil on an entity wearing a helmet (`takeDamageAndBreak`).

use super::*;
use crate::entity::{Entity, FallingBlockEntity, MobKind, PlayerEntity};
use crate::math_helper::{ceil_f, floor_f};

const ANVIL: i32 = 145;

impl World {
    /// The end of the result slot's `onItemRemoved` (`AnvilMenu`): a survival player's use wears the anvil out one step in
    /// eight (12 %: `player.getRandom().nextFloat() < 0.12F`; a third step destroys it, world event 1020), else the
    /// anvil sound (1021).
    pub fn anvil_used(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) {
        if !p.abilities.creative_mode && self.get_block(x, y, z) == ANVIL && p.living.random.next_float() < 0.12f32 {
            let meta = self.get_block_metadata(x, y, z);
            let var4 = meta & 3;
            let var5 = (meta >> 2) + 1;
            if var5 > 2 {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                self.do_event(None, 1020, x, y, z, 0);
            } else {
                self.set_block_metadata(x, y, z, var4 | var5 << 2, 2);
                self.do_event(None, 1021, x, y, z, 0);
            }
        } else {
            self.do_event(None, 1021, x, y, z, 0);
        }
    }

    /// `FallingBlockEntity.takeFallDamage(distance)` (`Entity.checkFallDamage` on landing).
    pub(super) fn falling_block_fall(&mut self, f: &mut FallingBlockEntity, distance: f32) {
        if !f.hurting_entities {
            return;
        }
        let var2 = ceil_f(distance - 1.0f32);
        if var2 > 0 {
            let victims = self.entities_in_box(Some(f.base.id), &f.base.shape);
            let anvil = f.block == ANVIL;
            let amount = floor_f(var2 as f32 * f.fall_hurt_amount).min(f.max_fall_hurt) as f32;
            for id in victims {
                self.entity_take_block_damage(id, anvil, amount);
            }
            if anvil && (f.random.next_float() as f64) < 0.05f32 as f64 + var2 as f64 * 0.05 {
                let mut var7 = f.metadata >> 2;
                let var9 = f.metadata & 3;
                var7 += 1;
                if var7 > 2 {
                    f.broke_anvil = true;
                } else {
                    f.metadata = var9 | var7 << 2;
                }
            }
        }
    }

    /// `entity.takeDamage(DamageSource.ANVIL / FALLING_BLOCK, amount)` for the entity with world id `id`.
    fn entity_take_block_damage(&mut self, id: u64, anvil: bool, amount: f32) {
        let Some(e) = self.entity_map.get(&id) else { return };
        match e {
            Entity::Player(_) => {
                let mut p = match self.entity_map.get(&id) {
                    Some(Entity::Player(p)) => p.clone(),
                    _ => unreachable!(),
                };
                assert!(p.inventory.armor[3].is_none(), "an anvil or a falling block on a player wearing a helmet is not ported");
                let src = if anvil { super::mining::PlayerDamage::Anvil } else { super::mining::PlayerDamage::FallingBlock };
                self.player_take_damage(&mut p, src, amount);
                self.entity_map.insert(id, Entity::Player(p));
            }
            // EnderDragonEntity.takeDamage is false (its parts are hurt in their own entries)
            Entity::PathMob(m) if m.kind == MobKind::EnderDragon => {}
            Entity::PathMob(_) => {
                // LivingEntity.takeDamage(source, amount) with the kind's override chain (DamageSource.ANVIL / FALLING_BLOCK
                // have no attacker and no flags)
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                assert!(m.living.equipment[4].is_none(), "an anvil or a falling block on a mob wearing a helmet is not ported");
                let s0 = m.living.random.internal_seed();
                self.pathmob_take_damage_src(&mut m, None, amount, false);
                eprintln!("DBG {:?} {} {} {}", m.kind, m.base.network_id, s0, m.living.random.internal_seed());
                self.entity_map.insert(id, Entity::PathMob(m));
            }
            Entity::Bat(_) => {
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                assert!(b.living.equipment[4].is_none(), "an anvil or a falling block on a mob wearing a helmet is not ported");
                Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), None);
                self.entity_map.insert(id, Entity::Bat(b));
            }
            // MinecartEntity.takeDamage / BoatEntity.takeDamage: the swing and the damage (no attacker)
            Entity::Minecart(_) => {
                let Some(Entity::Minecart(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                self.minecart_take_damage(&mut m, amount, None);
                self.entity_map.insert(id, Entity::Minecart(m));
            }
            Entity::Boat(_) => {
                let Some(Entity::Boat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                self.boat_take_damage(&mut b, amount, None);
                self.entity_map.insert(id, Entity::Boat(b));
            }
            Entity::Crystal(_) => {
                self.crystal_take_damage(id);
            }
            Entity::Item(_) => {
                let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) else { unreachable!() };
                super::items::small_take_damage(&mut it.base, &mut it.health, amount);
            }
            Entity::XpOrb(_) => {
                let Some(Entity::XpOrb(o)) = self.entity_map.get_mut(&id) else { unreachable!() };
                super::items::small_take_damage(&mut o.base, &mut o.health, amount);
            }
            Entity::Hanging(_) => {
                let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&id) else { unreachable!() };
                self.hanging_take_damage(&mut h, None);
                self.entity_map.insert(id, Entity::Hanging(h));
            }
            // Entity.takeDamage: markDamaged
            _ => self.entity_map.get_mut(&id).expect("entity").base_mut().damaged = true,
        }
    }
}
