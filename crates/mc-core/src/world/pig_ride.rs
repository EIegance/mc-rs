//! Riding a pig (D160): `PlayerControlGoal` (the rider steers, the carrot on a stick boosts) and
//! `CarrotOnAStickItem.startUsing`, bug-for-bug.

use super::*;
use crate::entity::{Entity, EntityBase, Goal, LivingBase, MobBase, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::{abs_f, cos, floor_d, floor_f, sin, wrap_degrees_f};

const CARROT_ON_A_STICK: i32 = 398;
const MAX_VELOCITY: f32 = 0.3f32;

impl World {
    /// `PlayerControlGoal.canStart`: alive, ridden by a player who holds a carrot on a stick (`PigEntity.canBeControlledByRider`)
    /// or while the boost runs.
    pub(super) fn player_control_can_start(&mut self, e: &EntityBase, l: &LivingBase, moving: bool) -> bool {
        if !(l.is_alive(e)) {
            return false;
        }
        let Some(rider) = e.rider else { return false };
        match self.entity_map.get(&rider) {
            Some(Entity::Player(p)) => moving || p.inventory.items[p.selected_slot as usize].as_ref().is_some_and(|s| s.id == CARROT_ON_A_STICK),
            _ => false,
        }
    }

    /// `PlayerControlGoal.canStep onto`: stairs and slabs.
    fn control_can_step_onto(&self, id: i32) -> bool {
        crate::block::by_id(id).is_some_and(|b| b.render_type == 10 || matches!(b.class, "StoneSlabBlock" | "WoodenSlabBlock"))
    }

    /// `PlayerControlGoal.tick`.
    pub(super) fn player_control_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, goal: &mut Goal) {
        let Goal::PlayerControl { speed, moving, moving_ticks, max_moving_ticks } = goal else { unreachable!("the player control goal") };
        let rider = e.rider.expect("a ridden mob");
        let (rider_yaw, rider_height, creative) = match self.entity_map.get(&rider) {
            Some(Entity::Player(p)) => (p.base.yaw, p.base.height, p.abilities.creative_mode),
            // (NP4, unreachable: `PlayerControlGoal.canStart` / `shouldContinue` need `rider instanceof PlayerEntity`, so the goal never
            // runs for a mob on a pig - the probe `npride` has a cow and a zombie on one)
            _ => panic!("a pig ridden by something but a player is not ported"),
        };
        let mut var3 = wrap_degrees_f(rider_yaw - e.yaw) * 0.5f32;
        var3 = var3.clamp(-5.0f32, 5.0f32);
        e.yaw = wrap_degrees_f(e.yaw + var3);
        if *speed < MAX_VELOCITY {
            *speed += (MAX_VELOCITY - *speed) * 0.01f32;
        }
        if *speed > MAX_VELOCITY {
            *speed = MAX_VELOCITY;
        }
        let (var4, var5, var6) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        let mut var7 = *speed;
        if *moving {
            let t = *moving_ticks;
            *moving_ticks += 1;
            if t > *max_moving_ticks {
                *moving = false;
            }
            var7 += var7 * 1.15f32 * sin(*moving_ticks as f32 / *max_moving_ticks as f32 * std::f32::consts::PI);
        }
        let mut var8 = 0.91f32;
        if e.on_ground {
            var8 = 0.54600006f32;
            let id = self.get_block(var4, var5 - 1, var6);
            if id > 0 {
                var8 = crate::block::by_id(id).expect("registered").slipperiness * 0.91f32;
            }
        }
        let var23 = 0.16277136f32 / (var8 * var8 * var8);
        let var10 = sin(e.yaw * std::f32::consts::PI / 180.0f32);
        let var11 = cos(e.yaw * std::f32::consts::PI / 180.0f32);
        let var12 = l.speed * var23;
        let mut var13 = var7.max(1.0f32);
        var13 = var12 / var13;
        let var14 = var7 * var13;
        let mut var15 = -(var14 * var10);
        let mut var16 = var14 * var11;
        if abs_f(var15) > abs_f(var16) {
            if var15 < 0.0f32 {
                var15 -= e.width / 2.0f32;
            }
            if var15 > 0.0f32 {
                var15 += e.width / 2.0f32;
            }
            var16 = 0.0f32;
        } else {
            var15 = 0.0f32;
            if var16 < 0.0f32 {
                var16 -= e.width / 2.0f32;
            }
            if var16 > 0.0f32 {
                var16 += e.width / 2.0f32;
            }
        }
        let var17 = floor_d(e.x + var15 as f64);
        let var18 = floor_d(e.z + var16 as f64);
        let bounds = (floor_f(e.width + 1.0f32), floor_f(e.height + rider_height + 1.0f32), floor_f(e.width + 1.0f32));
        if var4 != var17 || var6 != var18 {
            let var20 = self.get_block(var4, var5, var6);
            let var21 = self.get_block(var4, var5 - 1, var6);
            let var22 = self.control_can_step_onto(var20) || (var20 == 0 || crate::block::by_id(var20).is_none()) && self.control_can_step_onto(var21);
            if !var22
                && self.pathfinder_blocking_type(e, var17, var5, var18, bounds, false, false, true) == 0
                && self.pathfinder_blocking_type(e, var4, var5 + 1, var6, bounds, false, false, true) == 1
                && self.pathfinder_blocking_type(e, var17, var5 + 1, var18, bounds, false, false, true) == 1
            {
                m.jump_active = true;
            }
        }
        if !creative && *speed >= MAX_VELOCITY * 0.5f32 && l.random.next_float() < 0.006f32 && !*moving {
            // the carrot wears (the player is changed on a copy, which replaces it)
            let held = match self.entity_map.get(&rider) {
                Some(Entity::Player(p)) => p.inventory.items[p.selected_slot as usize].as_ref().map(|s| s.id),
                _ => None,
            };
            if held == Some(CARROT_ON_A_STICK) {
                let Some(Entity::Player(mut p)) = self.entity_map.get(&rider).cloned() else { unreachable!("the rider") };
                let sel = p.selected_slot as usize;
                let mut st = p.inventory.items[sel].take().expect("the held carrot");
                if self.stack_take_damage_and_break(&mut p, &mut st, 1) {
                    // ItemStack.takeDamageAndBreak: the broken-item statistic
                    self.entity_notify(EntityEvent::Stat { player: rider, stat: 16973824 + CARROT_ON_A_STICK, amount: 1 });
                }
                if st.size == 0 {
                    let mut rod = ItemStack::new(346, 1, 0);
                    rod.nbt = st.nbt.clone();
                    p.inventory.items[sel] = Some(rod);
                } else {
                    p.inventory.items[sel] = Some(st);
                }
                self.entity_map.insert(rider, Entity::Player(p));
            }
        }
        self.living_travel(e, l, 0.0f32, var7, None);
    }

    /// `ServerPlayerInteractionManager.useItem` for a carrot on a stick (`CarrotOnAStickItem.startUsing`): ridden pig, boost
    /// not running, enough speed built up and 7 uses left: the boost starts and the stick wears by 7 (a worn-out stick
    /// becomes a fishing rod). True when the stack changed (the caller sends the menu).
    pub fn player_use_carrot_stick(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.selected_slot as usize;
        let mut stack = p.inventory.items[sel].take().expect("the held carrot on a stick");
        let (old_size, old_damage) = (stack.size, stack.metadata);
        let mut replaced = None;
        if let Some(v) = p.base.vehicle {
            let pig = matches!(self.entity_map.get(&v), Some(Entity::PathMob(m)) if m.kind == crate::entity::MobKind::Pig);
            if pig {
                let max_damage = stack.max_damage();
                let can = match self.entity_map.get(&v) {
                    Some(Entity::PathMob(m)) => m.goals.goals.iter().any(|(_, g)| matches!(g, Goal::PlayerControl { speed, moving, .. } if !*moving && *speed > MAX_VELOCITY * 0.3f32)),
                    _ => false,
                };
                if can && max_damage - stack.metadata >= 7 {
                    if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&v) {
                        let n = m.living.random.next_int_bounded(841) + 140;
                        for (_, g) in m.goals.goals.iter_mut() {
                            if let Goal::PlayerControl { moving, moving_ticks, max_moving_ticks, .. } = g {
                                *moving = true;
                                *moving_ticks = 0;
                                *max_moving_ticks = n;
                            }
                        }
                    }
                    if self.stack_take_damage_and_break(p, &mut stack, 7) {
                        self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + CARROT_ON_A_STICK, amount: 1 });
                    }
                    if stack.size == 0 {
                        let mut rod = ItemStack::new(346, 1, 0);
                        rod.nbt = stack.nbt.clone();
                        replaced = Some(rod);
                    }
                }
            }
        }
        let changed = replaced.is_some() || stack.size != old_size || stack.metadata != old_damage;
        let mut result = replaced.unwrap_or(stack);
        if p.abilities.creative_mode && changed {
            super::tools::creative_use_item_restore(&mut result, old_size, old_damage);
        }
        p.inventory.items[sel] = if result.size == 0 { None } else { Some(result) };
        changed
    }
}
