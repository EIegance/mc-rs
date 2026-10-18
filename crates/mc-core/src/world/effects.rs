//! Status effects (`StatusEffect`, `StatusEffectInstance`, `LivingEntity`'s `tickStatusEffects`, `addStatusEffect`,
//! `clearStatusEffects`, the `onStatusEffect*` callbacks and `ServerPlayerEntity`'s packets 41 / 42).
//!
//! The effects map is a Java `HashMap<Integer, StatusEffectInstance>` ([`crate::entity::LivingBase::effects`]): the
//! iteration order is Java's. Effects whose behaviour is not reached by anything the port has (wither, instant health
//! and damage, saturation, jump boost, the attribute modifiers of strength, weakness and health boost, the speed
//! modifiers of a player) refuse with a panic when they would act.

use super::mining::PlayerDamage;
use super::{EntityEvent, World};
use crate::entity::{EffectInstance, EntityBase, LivingBase, PlayerEntity};
use mc_jvm::hash_map::JavaHashMap;

pub const SPEED: i32 = 1;
pub const SLOWNESS: i32 = 2;
pub const HASTE: i32 = 3;
pub const MINING_FATIGUE: i32 = 4;
pub const STRENGTH: i32 = 5;
pub const JUMP_BOOST: i32 = 8;
pub const NAUSEA: i32 = 9;
pub const REGENERATION: i32 = 10;
pub const RESISTANCE: i32 = 11;
pub const FIRE_RESISTANCE: i32 = 12;
pub const WATER_BREATHING: i32 = 13;
pub const INVISIBILITY: i32 = 14;
pub const BLINDNESS: i32 = 15;
pub const HUNGER: i32 = 17;
pub const POISON: i32 = 19;
pub const ABSORPTION: i32 = 22;

/// `StatusEffect.getPotionColor()`; a missing `BY_ID` entry is a `NullPointerException` in Java.
fn potion_color(id: i32) -> i32 {
    match id {
        1 => 8171462,
        2 => 5926017,
        3 => 14270531,
        4 => 4866583,
        5 => 9643043,
        6 => 16262179,
        7 => 4393481,
        8 => 7889559,
        9 => 5578058,
        10 => 13458603,
        11 => 10044730,
        12 => 14981690,
        13 => 3035801,
        14 => 8356754,
        15 => 2039587,
        16 => 2039713,
        17 => 5797459,
        18 => 4738376,
        19 => 5149489,
        20 => 3484199,
        21 => 16284963,
        22 => 2445989,
        23 => 16262179,
        _ => panic!("the status effect {id} does not exist"),
    }
}

/// `StatusEffect.shouldApply(duration, amplifier)`.
fn should_apply(id: i32, duration: i32, amplifier: i32) -> bool {
    // StatusEffect.effects[id].isReady(..): an id with no effect (only a save file can hold one) is a NullPointerException
    // (past the array, an ArrayIndexOutOfBoundsException) in the original's tick
    assert!((1..=23).contains(&id), "vanilla crashes: NullPointerException, StatusEffect.effects[{id}] does not exist (a saved effect with an unknown id)");
    // Java masks the shift count to its low 5 bits
    let shift = |base: i32| base.wrapping_shr(amplifier as u32);
    match id {
        REGENERATION => {
            let v = shift(50);
            if v > 0 { duration % v == 0 } else { true }
        }
        POISON => {
            let v = shift(25);
            if v > 0 { duration % v == 0 } else { true }
        }
        20 => {
            let v = shift(40);
            if v > 0 { duration % v == 0 } else { true }
        }
        // InstantStatusEffect
        6 | 7 | 23 => duration >= 1,
        _ => id == HUNGER,
    }
}

/// `StatusEffect.apply(entity, amplifier)` of instant health (6) and instant damage (7): healing or magic damage
/// (inverted for the undead), `Some((heal, amount))`.
fn instant_action(id: i32, undead: bool, amp: i32) -> Option<(bool, f32)> {
    if (id != 6 || undead) && (id != 7 || !undead) {
        if id == 7 && !undead || id == 6 && undead {
            Some((false, 6i32.wrapping_shl(amp as u32) as f32))
        } else {
            None
        }
    } else {
        Some((true, 4i32.wrapping_shl(amp as u32).max(0) as f32))
    }
}

/// `PotionHelper.getColor(effects)` (float sums in the map's order).
fn effects_color(effects: &JavaHashMap<EffectInstance, i32>) -> i32 {
    if effects.is_empty() {
        return 3694022;
    }
    let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for e in effects.values() {
        let c = potion_color(e.id);
        for _ in 0..=e.amplifier {
            r += ((c >> 16) & 0xFF) as f32 / 255.0f32;
            g += ((c >> 8) & 0xFF) as f32 / 255.0f32;
            b += (c & 0xFF) as f32 / 255.0f32;
            n += 1.0f32;
        }
    }
    r = r / n * 255.0f32;
    g = g / n * 255.0f32;
    b = b / n * 255.0f32;
    (r as i32) << 16 | (g as i32) << 8 | (b as i32)
}

/// The `UUID`s of Strength's and Weakness' attack damage modifiers.
const ATTACK_STRENGTH_ID: (i64, i64) = (0x648D70646A604F59u64 as i64, 0x8ABEC2C23A6DD7A9u64 as i64);
const ATTACK_WEAKNESS_ID: (i64, i64) = (0x22653B89116E49DCu64 as i64, 0x9B6B9971489B5BE5u64 as i64);

/// The `UUID` of Health Boost's max health modifier.
const HEALTH_BOOST_ID: (i64, i64) = (0x5D6F0BA2118646ACu64 as i64, 0xB896C61C5CEE99CCu64 as i64);

/// The `UUID` of a movement-speed effect's attribute modifier.
fn speed_modifier_id(id: i32) -> (i64, i64) {
    let (most, least) = if id == SPEED { (0x91AEAA56376B4498u64, 0x935B2F7F68070635u64) } else { (0x7107DE5E7CE84030u64, 0x940E514C1F160890u64) };
    (most as i64, least as i64)
}

impl EffectInstance {
    /// `new StatusEffectInstance(id, duration, amplifier)`.
    pub fn new(id: i32, duration: i32, amplifier: i32) -> Self {
        Self { id, duration, amplifier, ambient: false, permanent: false }
    }

    /// `StatusEffectInstance.combine(other)`.
    fn combine(&mut self, o: &EffectInstance) {
        if o.amplifier > self.amplifier {
            self.amplifier = o.amplifier;
            self.duration = o.duration;
        } else if o.amplifier == self.amplifier && self.duration < o.duration {
            self.duration = o.duration;
        } else if !o.ambient && self.ambient {
            self.ambient = o.ambient;
        }
    }
}

impl LivingBase {
    pub fn has_effect(&self, id: i32) -> bool {
        self.effects.contains_key(&id)
    }

    pub fn effect_amplifier(&self, id: i32) -> Option<i32> {
        self.effects.get(&id).map(|e| e.amplifier)
    }

    /// `ClientNetworkHandler.handleEntityStatusEffect`: `addStatusEffect(new StatusEffectInstance(effect, duration, amplifier))` on an
    /// entity of a multiplayer world: an instance present is combined (`onStatusEffectUpgraded(.., true)`), a new one is stored
    /// (`onStatusEffectApplied`); both only flag `effectsChanged` there - the attribute modifiers are the server's, they arrive in
    /// the attribute packet (44).
    pub fn client_add_effect(&mut self, undead: bool, inst: EffectInstance) {
        if !Self::can_have_effect(undead, inst.id) {
            return;
        }
        let id = inst.id;
        if let Some(cur) = self.effects.get_mut(&id) {
            cur.combine(&inst);
        } else {
            self.effects.insert(id, inst);
        }
        self.effects_changed = true;
    }

    /// `ClientNetworkHandler.handleEntityRemoveStatusEffect`: `removeEffect(id)`, which is the bare `statusEffects.remove`: no
    /// `onStatusEffectRemoved`, so nothing is flagged and no modifier is touched.
    pub fn client_remove_effect(&mut self, id: i32) {
        self.effects.remove(&id);
    }

    /// `LivingEntity.getArmSwingDuration()`.
    pub fn arm_swing_duration(&self) -> i32 {
        if let Some(amp) = self.effect_amplifier(HASTE) {
            6 - (1 + amp)
        } else if let Some(amp) = self.effect_amplifier(MINING_FATIGUE) {
            6 + (1 + amp) * 2
        } else {
            6
        }
    }

    /// `LivingEntity.setAbsorption` of a player (clamped at 0); a mob's does nothing.
    fn set_absorption(&mut self, player: bool, v: f32) {
        if player {
            let v = if v < 0.0f32 { 0.0f32 } else { v };
            if self.absorption != v {
                self.absorption_version += 1;
            }
            self.absorption = v;
        }
    }

    /// `StatusEffect.addModifiers(entity, attributes, amplifier)` (and the subclasses'); a player's attack damage
    /// modifiers live in `PlayerEntity::attack_mods` (`attack`), a mob's in its own.
    fn effect_add_modifiers(&mut self, id: i32, amp: i32, player: bool, attack: Option<&mut Vec<crate::entity::AttrMod>>) {
        match id {
            ABSORPTION => {
                let a = self.absorption + (4 * (amp + 1)) as f32;
                self.set_absorption(player, a);
            }
            SPEED | SLOWNESS => {
                let (key, base) = if id == SPEED { ("potion.moveSpeed", 0.2f32 as f64) } else { ("potion.moveSlowdown", -0.15f32 as f64) };
                let uuid = speed_modifier_id(id);
                self.speed_mods.retain(|m| m.id != uuid);
                self.speed_mods.push(crate::entity::AttrMod {
                    name: mc_jvm::JString::from(format!("{key} {amp}").as_str()),
                    amount: base * (amp + 1) as f64,
                    operation: 2,
                    id: uuid,
                });
                self.speed_dirty = true;
            }
            // Strength (+130% per level, operation 2) and Weakness (-0.5 per level, operation 0) on the ATTACK_DAMAGE attribute
            5 | 18 => {
                let attack = match attack {
                    Some(v) => v,
                    None => &mut self.attack_mods,
                };
                let (key, uuid, amount, operation) = if id == 5 {
                    ("potion.damageBoost", ATTACK_STRENGTH_ID, 1.3 * (amp + 1) as f64, 2)
                } else {
                    ("potion.weakness", ATTACK_WEAKNESS_ID, (-0.5f32 * (amp + 1) as f32) as f64, 0)
                };
                attack.retain(|m| m.id != uuid);
                attack.push(crate::entity::AttrMod { name: mc_jvm::JString::from(format!("{key} {amp}").as_str()), amount, operation, id: uuid });
            }
            // Health Boost: +4 maximum health per level (operation 0) on the MAX_HEALTH attribute
            21 => {
                let base = *self.health_base.get_or_insert(self.max_health as f64);
                self.health_mods.retain(|m| m.id != HEALTH_BOOST_ID);
                self.health_mods.push(crate::entity::AttrMod {
                    name: mc_jvm::JString::from(format!("potion.healthBoost {amp}").as_str()),
                    amount: 4.0 * (amp + 1) as f64,
                    operation: 0,
                    id: HEALTH_BOOST_ID,
                });
                self.max_health = crate::entity::attribute_value(base, &self.health_mods) as f32;
                self.max_health_dirty = true;
            }
            _ => {}
        }
    }

    /// `StatusEffect.removeModifiers(entity, attributes, amplifier)` (and the subclasses').
    pub(crate) fn effect_remove_modifiers(&mut self, id: i32, amp: i32, player: bool) {
        self.effect_remove_modifiers_to(id, amp, player, None);
    }

    /// [`LivingBase::effect_remove_modifiers`] with a player's attack damage modifiers.
    pub(crate) fn effect_remove_modifiers_to(&mut self, id: i32, amp: i32, player: bool, attack: Option<&mut Vec<crate::entity::AttrMod>>) {
        match id {
            ABSORPTION => {
                let a = self.absorption - (4 * (amp + 1)) as f32;
                self.set_absorption(player, a);
            }
            SPEED | SLOWNESS => {
                let uuid = speed_modifier_id(id);
                self.speed_mods.retain(|m| m.id != uuid);
                self.speed_dirty = true;
            }
            5 | 18 => {
                let uuid = if id == 5 { ATTACK_STRENGTH_ID } else { ATTACK_WEAKNESS_ID };
                match attack {
                    Some(v) => v.retain(|m| m.id != uuid),
                    None => self.attack_mods.retain(|m| m.id != uuid),
                }
            }
            // HealthBoostStatusEffect.removeModifiers: the modifier goes, a health above the new maximum is cut
            21 => {
                let base = *self.health_base.get_or_insert(self.max_health as f64);
                self.health_mods.retain(|m| m.id != HEALTH_BOOST_ID);
                self.max_health = crate::entity::attribute_value(base, &self.health_mods) as f32;
                self.max_health_dirty = true;
                if self.health > self.max_health {
                    self.set_health(self.max_health);
                }
            }
            _ => {}
        }
    }

    /// `canHaveStatusEffect`: the undead are immune to regeneration and poison.
    pub(crate) fn can_have_effect(undead: bool, id: i32) -> bool {
        !(undead && (id == REGENERATION || id == POISON))
    }

    /// `addStatusEffect`: what happened (for the player's packet): `Some((instance, applied))`, `applied` false for an
    /// upgrade of the one present.
    fn add_effect(&mut self, undead: bool, inst: EffectInstance, player: bool, mut attack: Option<&mut Vec<crate::entity::AttrMod>>) -> Option<(EffectInstance, bool)> {
        if !Self::can_have_effect(undead, inst.id) {
            return None;
        }
        let id = inst.id;
        if self.effects.contains_key(&id) {
            self.effects.get_mut(&id).expect("present").combine(&inst);
            let cur = self.effects.get(&id).expect("present").clone();
            // onStatusEffectUpgraded(instance, true)
            self.effects_changed = true;
            self.effect_remove_modifiers_to(cur.id, cur.amplifier, player, attack.as_deref_mut());
            self.effect_add_modifiers(cur.id, cur.amplifier, player, attack);
            Some((cur, false))
        } else {
            self.effects.insert(id, inst.clone());
            // onStatusEffectApplied
            self.effects_changed = true;
            self.effect_add_modifiers(id, inst.amplifier, player, attack);
            Some((inst, true))
        }
    }

    /// `tickStatusEffects`' `effectsChanged` block and the particle draws (the server's `addParticle` does nothing, the
    /// arguments are still drawn).
    fn effects_sync_and_particles(&mut self, e: &mut EntityBase, client: Option<&mut Vec<super::client_ticks::ClientParticle>>) {
        // (`if (!world.isMultiplayer)`: a client keeps the colour and the flag of its synced data 7 / 8, `effectsChanged` just clears)
        if self.effects_changed && client.is_some() {
            self.effects_changed = false;
        } else if self.effects_changed {
            if self.effects.is_empty() {
                self.potion_ambient = false;
                self.potion_color = 0;
                e.invisible = false;
            } else {
                let color = effects_color(&self.effects);
                self.potion_ambient = self.effects.values().all(|x| x.ambient);
                self.potion_color = color;
                e.invisible = self.effects.contains_key(&INVISIBILITY);
            }
            self.effects_changed = false;
        }
        self.potion_swirl(e, client);
    }

    /// The end of `tickStatusEffects`: the particle draws of the synced colour (data 7) and ambient flag (data 8). The server's
    /// `addParticle` does nothing, the arguments are still drawn; a client (`out`) gets the particle.
    pub fn potion_swirl(&mut self, e: &EntityBase, client: Option<&mut Vec<super::client_ticks::ClientParticle>>) {
        let color = self.potion_color;
        let ambient = self.potion_ambient;
        if color > 0 {
            let mut v = if !e.invisible { self.random.next_boolean() } else { self.random.next_int_bounded(15) == 0 };
            if ambient {
                v &= self.random.next_int_bounded(5) == 0;
            }
            if v && color > 0 {
                let dx = self.random.next_double();
                let dy = self.random.next_double();
                let dz = self.random.next_double();
                // `world.addParticle(ambient ? "mobSpellAmbient" : "mobSpell", x + (r - 0.5) * width, y + r * height - eyeHeight,
                // z + (r - 0.5) * width, r, g, b)`: only a client has a world that shows it
                if let Some(out) = client {
                    out.push(super::client_ticks::ClientParticle {
                        name: if ambient { "mobSpellAmbient" } else { "mobSpell" }.into(),
                        pos: (e.x + (dx - 0.5) * e.width as f64, e.y + dy * e.height as f64 - e.eye_height as f64, e.z + (dz - 0.5) * e.width as f64),
                        vel: ((color >> 16 & 0xFF) as f64 / 255.0, (color >> 8 & 0xFF) as f64 / 255.0, (color & 0xFF) as f64 / 255.0),
                    });
                }
            }
        }
    }

    /// `PlayerEntity` / `LivingEntity.getDamageAfterEffectsAndEnchantments`'s resistance.
    pub fn damage_after_resistance(&self, out_of_world: bool, damage: f32) -> f32 {
        if let Some(amp) = self.effect_amplifier(RESISTANCE) {
            if !out_of_world {
                let protection = (amp + 1) * 5;
                let f = damage * (25 - protection) as f32;
                return f / 25.0f32;
            }
        }
        damage
    }
}

/// `ServerPlayerEntity`'s `EntityStatusEffectPacket` body.
fn effect_event(player: u64, e: &EffectInstance) -> EntityEvent {
    EntityEvent::SelfEffect { player, effect: e.id as i8, amplifier: e.amplifier as i8, duration: if e.duration > 32767 { 32767 } else { e.duration as i16 } }
}

impl World {
    /// `addStatusEffect` on a player: the modifiers, then the packet.
    pub fn player_add_effect(&mut self, p: &mut PlayerEntity, inst: EffectInstance) {
        if let Some((cur, _)) = p.living.add_effect(false, inst, true, Some(&mut p.attack_mods)) {
            let id = p.base.id;
            self.entity_notify(effect_event(id, &cur));
        }
    }

    /// `addStatusEffect` on a mob (not an undead one: the spider's).
    pub fn mob_add_effect(&mut self, l: &mut LivingBase, inst: EffectInstance) {
        let _ = self;
        // WitherEntity.addStatusEffect does nothing
        if l.wither.is_some() {
            return;
        }
        // SpiderEntity.canHaveStatusEffect: poison is refused (a cave spider is a spider)
        if matches!(l.loot, crate::entity::Loot::Spider) && inst.id == POISON {
            return;
        }
        let undead = l.is_undead();
        l.add_effect(undead, inst, false, None);
    }

    /// `clearStatusEffects` on a player: each effect removed, with its packet 42.
    pub fn player_clear_effects(&mut self, p: &mut PlayerEntity) {
        for k in p.living.effects.key_list() {
            let inst = p.living.effects.remove(&k).expect("present");
            self.player_effect_removed(p, &inst);
        }
    }

    /// `removeStatusEffect(id)` on a player (`/effect <player> <id> 0`): the instance is removed, with its packet 42.
    pub fn player_remove_effect(&mut self, p: &mut PlayerEntity, id: i32) {
        if let Some(inst) = p.living.effects.remove(&id) {
            self.player_effect_removed(p, &inst);
        }
    }

    /// `onStatusEffectRemoved` (the instance is out of the map already) with `ServerPlayerEntity`'s packet.
    fn player_effect_removed(&mut self, p: &mut PlayerEntity, inst: &EffectInstance) {
        p.living.effects_changed = true;
        p.living.effect_remove_modifiers_to(inst.id, inst.amplifier, true, Some(&mut p.attack_mods));
        let player = p.base.id;
        self.entity_notify(EntityEvent::SelfEffectRemoved { player, effect: inst.id as i8 });
    }

    /// `StatusEffect.apply(entity, amplifier)` for a player.
    fn player_effect_apply(&mut self, p: &mut PlayerEntity, id: i32, amp: i32) {
        match id {
            REGENERATION => {
                if p.living.health < p.living.max_health {
                    Self::living_heal(&mut p.living, 1.0f32);
                }
            }
            POISON => {
                if p.living.health > 1.0f32 {
                    self.player_take_damage(p, PlayerDamage::Magic, 1.0f32);
                }
            }
            HUNGER => {
                // PlayerEntity.addFatigue -> HungerManager.addExhaustion
                if !p.abilities.invulnerable {
                    p.exhaustion = (p.exhaustion + 0.025f32 * (amp + 1) as f32).min(40.0f32);
                }
            }
            // StatusEffect.apply: takeDamage(DamageSource.WITHER, 1)
            20 => {
                self.player_take_damage(p, PlayerDamage::Wither, 1.0f32);
            }
            6 | 7 => match instant_action(id, false, amp) {
                Some((true, a)) => Self::living_heal(&mut p.living, a),
                Some((false, a)) => {
                    self.player_take_damage(p, PlayerDamage::Magic, a);
                }
                None => {}
            },
            // Saturation: HungerManager.add(amplifier + 1, 1.0F)
            23 => {
                let food = amp + 1;
                p.food_level = (food + p.food_level).min(20);
                p.saturation = (p.saturation + food as f32 * 1.0f32 * 2.0f32).min(p.food_level as f32);
            }
            _ => {}
        }
    }

    /// `LivingEntity.heal(amount)`.
    pub(super) fn living_heal(l: &mut LivingBase, amount: f32) {
        let h = l.health;
        if h > 0.0f32 {
            l.set_health((h + amount).clamp(0.0, l.max_health));
        }
    }

    /// `LivingEntity.tickStatusEffects` of a player.
    pub(super) fn player_tick_effects(&mut self, p: &mut PlayerEntity) {
        if self.is_multiplayer {
            self.client_player_tick_effects(p);
            return;
        }
        for k in p.living.effects.key_list() {
            // StatusEffectInstance.tick
            let Some(inst) = p.living.effects.get(&k).cloned() else { continue };
            if inst.duration > 0 {
                if should_apply(inst.id, inst.duration, inst.amplifier) {
                    self.player_effect_apply(p, inst.id, inst.amplifier);
                }
                if let Some(m) = p.living.effects.get_mut(&k) {
                    m.duration -= 1;
                }
            }
            let Some(now) = p.living.effects.get(&k).cloned() else { continue };
            if now.duration <= 0 {
                p.living.effects.remove(&k);
                self.player_effect_removed(p, &now);
            } else if now.duration % 600 == 0 {
                // onStatusEffectUpgraded(instance, false)
                p.living.effects_changed = true;
                let id = p.base.id;
                self.entity_notify(effect_event(id, &now));
            }
        }
        let (e, l) = (&mut p.base, &mut p.living);
        l.effects_sync_and_particles(e, None);
    }

    /// `LivingEntity.tickStatusEffects` of the local player of a multiplayer world (`world.isMultiplayer`): the durations count down
    /// and nothing is removed (the server's packet 42 does that); `StatusEffect.apply` does nothing to the client's player
    /// (`heal` and `takeDamage` of `LocalClientPlayerEntity` are empty, `addExhaustion` is the server's); a multiple of 600 ticks
    /// flags `effectsChanged`. The swirl is spawned from the colour and the flag of the synced data.
    pub fn client_player_tick_effects(&mut self, p: &mut PlayerEntity) {
        for k in p.living.effects.key_list() {
            let Some(inst) = p.living.effects.get_mut(&k) else { continue };
            // StatusEffectInstance.tick (the apply is nothing here)
            if inst.duration > 0 {
                inst.duration -= 1;
            }
            if inst.duration > 0 && inst.duration % 600 == 0 {
                p.living.effects_changed = true;
            }
        }
        let (e, l) = (&mut p.base, &mut p.living);
        let mut out = Vec::new();
        l.effects_sync_and_particles(e, Some(&mut out));
        self.client_particles.extend(out);
    }

    /// `LivingEntity.tickStatusEffects` of a mob.
    pub(super) fn mob_tick_effects(&mut self, e: &mut EntityBase, l: &mut LivingBase, mut roosting: Option<&mut bool>) {
        for k in l.effects.key_list() {
            let Some(inst) = l.effects.get(&k).cloned() else { continue };
            if inst.duration > 0 {
                if should_apply(inst.id, inst.duration, inst.amplifier) {
                    match inst.id {
                        REGENERATION => {
                            if l.health < l.max_health {
                                Self::living_heal(l, 1.0f32);
                            }
                        }
                        POISON => {
                            if l.health > 1.0f32 {
                                l.damage_magic = true;
                                Self::living_take_damage(self, e, l, 1.0f32, true, false, roosting.as_deref_mut());
                                l.damage_magic = false;
                            }
                        }
                        // (a mob's hunger does nothing: only a player is fatigued)
                        HUNGER => {}
                        20 => {
                            Self::living_take_damage(self, e, l, 1.0f32, true, false, roosting.as_deref_mut());
                        }
                        6 | 7 => match instant_action(inst.id, l.is_undead(), inst.amplifier) {
                            Some((true, a)) => Self::living_heal(l, a),
                            Some((false, a)) => {
                                l.damage_magic = true;
                                Self::living_take_damage(self, e, l, a, true, false, roosting.as_deref_mut());
                                l.damage_magic = false;
                            }
                            None => {}
                        },
                        // (Saturation feeds a player only)
                        23 => {}
                        _ => {}
                    }
                }
                if let Some(m) = l.effects.get_mut(&k) {
                    m.duration -= 1;
                }
            }
            let Some(now) = l.effects.get(&k).cloned() else { continue };
            if now.duration <= 0 {
                l.effects.remove(&k);
                l.effects_changed = true;
                l.effect_remove_modifiers(now.id, now.amplifier, false);
            } else if now.duration % 600 == 0 {
                l.effects_changed = true;
            }
        }
        l.effects_sync_and_particles(e, None);
    }
}
