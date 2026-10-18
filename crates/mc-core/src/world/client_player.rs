//! The sounds the client's own player makes by itself in a server game (D213): what `PlayerEntity`, `LivingEntity` and `Entity` do on
//! the client's copy of the player (`InputClientPlayerEntity.playSound` plays them locally; the server sends them to the other players
//! only, `World.playSound(PlayerEntity, ...)`). The client's world is a `World` that does not tick; its body is driven by the walk
//! client, so these are called by the game after that tick. Nothing here changes health, food or the inventory: those are the
//! server's (`LocalClientPlayerEntity.takeDamage` does nothing, `world.isMultiplayer` stops `finishUsingItem`).

use super::*;
use crate::entity::PlayerEntity;
use crate::math_helper::{ceil_f, floor_d};

impl World {
    /// `PlayerEntity.tick`'s item part on the client: while the selected stack is still the one in use, every fourth tick from 25 on
    /// is an `onConsumeItem(stack, 5)` (food: the crumbs and the eating sound, a drink: its sound); the timer counts down and never
    /// finishes the item here (`--itemUseTimer == 0 && !world.isMultiplayer`). False when the stack is no longer the one in use
    /// (`clearItemInUse`).
    pub fn player_client_use_tick(&mut self, p: &mut PlayerEntity, slot: usize, timer: &mut i32) -> bool {
        let same = p.selected_slot as usize == slot && p.inventory.items[slot].is_some();
        if !same {
            return false;
        }
        if *timer <= 25 && *timer % 4 == 0 {
            self.player_on_consume(p, slot, 5);
        }
        *timer -= 1;
        true
    }

    /// Status 9 for the player (`PlayerEntity.doEvent` -> `finishUsingItem`): the last bites, `onConsumeItem(stack, 16)`.
    pub fn player_client_finish_using(&mut self, p: &mut PlayerEntity, slot: usize) {
        if p.inventory.items[slot].is_some() {
            self.player_on_consume(p, slot, 16);
        }
    }

    /// Status 2 / 3 for the player (`LivingEntity.doEvent`): the hurt or death sound, "damage.hit" at volume 1 with the pitch
    /// `(nextFloat() - nextFloat()) * 0.2F + 1.0F` of the player's own Random.
    pub fn player_client_hurt_sound(&mut self, p: &mut PlayerEntity) {
        let r = &p.living.random;
        let pitch = (r.next_float() - r.next_float()) * 0.2f32 + 1.0f32;
        let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
        self.entity_notify(EntityEvent::Sound { name: "damage.hit", x, y, z, volume: 1.0f32, pitch, except: None });
    }

    /// `Entity.checkFallDamage(dy, onGround)` of the client's player after its move: the water check, the fall distance, and on
    /// landing `LivingEntity.takeFallDamage`'s sounds (the fall, then the landing block's step sound; the damage is the server's).
    pub fn player_client_check_fall(&mut self, p: &mut PlayerEntity, dy: f64, on_ground: bool) {
        if !p.living.in_water {
            self.living_check_water_pub(&mut p.base, &mut p.living);
        }
        if on_ground {
            if p.base.fall_distance > 0.0 {
                let d = p.base.fall_distance;
                self.player_client_fall_sounds(p, d);
                p.base.fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            p.base.fall_distance = (p.base.fall_distance as f64 - dy) as f32;
        }
    }

    /// `PlayerEntity.takeFallDamage` (nothing for a player that may fly) -> `LivingEntity.takeFallDamage`.
    fn player_client_fall_sounds(&mut self, p: &mut PlayerEntity, distance: f32) {
        if p.abilities.allow_flying {
            return;
        }
        if distance >= 2.0f32 {
            // incrementStat(CM_FALLEN, (int) Math.round(distance * 100.0)): local
            p.local_stat(crate::stats::CM_FALLEN, (distance as f64 * 100.0 + 0.5).floor() as i64 as i32);
        }
        let boost = p.living.effect_amplifier(super::effects::JUMP_BOOST).map_or(0.0f32, |a| (a + 1) as f32);
        let d = ceil_f(distance - 3.0f32 - boost);
        if d > 0 {
            let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
            let name = if d > 4 { "damage.fallbig" } else { "damage.fallsmall" };
            self.entity_notify(EntityEvent::Sound { name, x, y, z, volume: 1.0f32, pitch: 1.0f32, except: None });
            let id = self.get_block(floor_d(p.base.x), floor_d(p.base.y - 0.2f32 as f64 - p.base.eye_height as f64), floor_d(p.base.z));
            if id > 0 {
                let s = &crate::block::by_id(id).expect("registered").sounds;
                self.entity_notify(EntityEvent::Sound { name: s.step_sound, x, y, z, volume: s.volume * 0.5f32, pitch: s.pitch * 0.75f32, except: None });
            }
        }
    }
}
