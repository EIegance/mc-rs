//! Potions (D162): `PotionItem` (a drinkable potion is drunk for 32 ticks, a splash potion thrown), `PotionEntity`
//! (the impact: the living entities within 4 x 2 x 4 of it get the effects scaled by their distance, `affectHealth` for
//! the instant ones, the world event 2002) and `StatusEffect.affectHealth`.
//!
//! Not ported (panics): a creative player's splash potion.

use super::mobs::Attacker;
use super::mining::PlayerDamage;
use super::*;
use crate::entity::{EffectInstance, Entity, PlayerEntity, ThrownEntity, ThrownKind};
use crate::item::ItemStack;
use crate::potion::{self, PotionEffect};

/// `Math.round(double)` as an int (`floor(a + 0.5)`).
pub(super) fn round_int(a: f64) -> i32 {
    if a == 0.49999999999999994 { 0 } else { (a + 0.5).floor() as i64 as i32 }
}

impl World {
    /// `PotionItem.getPotionEffects(stack)`: the stack's `CustomPotionEffects` (`StatusEffectInstance.fromNbt` each: `Id` and
    /// `Amplifier` bytes, `Duration` int; the `Ambient` flag is read and never used by a caller), else the effects of its
    /// damage value.
    pub fn potion_effects_of(stack: &ItemStack) -> Option<Vec<PotionEffect>> {
        use crate::chunk::{get_boolean, get_byte, get_int, get_list};
        if let Some(n) = &stack.nbt {
            if n.contains("CustomPotionEffects") {
                let list = get_list(n, "CustomPotionEffects").expect("ClassCastException: a CustomPotionEffects that is no list is not ported");
                let mut out = Vec::new();
                for e in &list.elements {
                    let crate::nbt::Nbt::Compound(c) = e else { panic!("ClassCastException: a custom potion effect that is no compound is not ported") };
                    let id = get_byte(c, "Id").expect("ClassCastException: a custom potion effect id that is no byte") as i32;
                    let amplifier = get_byte(c, "Amplifier").expect("ClassCastException: a custom potion effect amplifier that is no byte") as i32;
                    let duration = get_int(c, "Duration").expect("ClassCastException: a custom potion effect duration that is no int");
                    let _ambient = get_boolean(c, "Ambient").expect("ClassCastException: a custom potion effect flag that is no byte");
                    out.push(PotionEffect { id, duration, amplifier, splash: false });
                }
                return Some(out);
            }
        }
        potion::status_effects(stack.metadata)
    }

    /// `PotionItem.startUsing` of a splash potion: the stack loses one (not in creative), the throw sound (the static
    /// `Item.random`, to everyone), the `PotionEntity` is added. True when the stack changed (always: the creative case
    /// panics); the caller sends the menu again.
    pub fn player_throw_potion(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.selected_slot as usize;
        let creative = p.abilities.creative_mode;
        let st = p.inventory.items[sel].as_mut().expect("the held potion");
        let meta = st.metadata;
        let nbt = st.nbt.clone();
        // (not in creative; getUseDuration() is 32 for every potion, so useItem always stores the stack)
        if !creative {
            st.size -= 1;
        }
        // (the entity holds this very stack: its size as the throw leaves it)
        let count = st.size;
        if st.size == 0 {
            p.inventory.items[sel] = None;
        }
        let r = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned");
        let pitch = 0.4f32 / (r.next_float() * 0.4f32 + 0.8f32);
        let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
        self.entity_notify(EntityEvent::Sound { name: "random.bow", x, y, z, volume: 0.5f32, pitch, except: None });
        let mut t = self.new_thrown_by(ThrownKind::Potion, p);
        t.potion = meta;
        t.potion_count = count;
        t.potion_nbt = nbt;
        self.add_entity(Entity::Thrown(t));
        true
    }

    /// `PotionItem.finishUsing` of a drunk potion (after `onConsumeItem`'s drinking sound): one fewer, each effect added
    /// to the player as a fresh instance (no ambient flag), a glass bottle in place of an emptied stack or into the
    /// inventory.
    pub(super) fn player_finish_potion(&mut self, p: &mut PlayerEntity, sel: usize) {
        self.player_drink_sound(p);
        let creative = p.abilities.creative_mode;
        let stack = p.inventory.items[sel].as_mut().expect("the stack in use");
        if !creative {
            stack.size -= 1;
        }
        let effects = Self::potion_effects_of(stack);
        let left = stack.size;
        if let Some(list) = effects {
            for e in list {
                self.player_add_effect(p, EffectInstance::new(e.id, e.duration, e.amplifier));
            }
        }
        if !creative {
            if left <= 0 {
                p.inventory.items[sel] = Some(ItemStack::new(374, 1, 0));
            } else {
                let mut b = ItemStack::new(374, 1, 0);
                p.inventory.add_item(&mut b, creative);
            }
        }
        Self::player_clear_item_in_use(p);
    }

    /// `PotionEntity.onCollision(result)` on the server: the effects reach every living entity within 4 x 2 x 4 of the
    /// potion and less than 4 blocks away, scaled by `1 - distance / 4` (1 for the entity it hit); then the world event
    /// 2002 with the potion's damage value at the rounded position.
    pub(super) fn potion_impact(&mut self, t: &mut ThrownEntity, thrower: Option<u64>, hit: Option<u64>) {
        let mut stack = ItemStack::new(373, 1, t.potion);
        stack.nbt = t.potion_nbt.clone();
        if let Some(effects) = Self::potion_effects_of(&stack).filter(|e| !e.is_empty()) {
            let area = t.base.shape.grown(4.0, 2.0, 4.0);
            let targets: Vec<u64> = self
                .entities_in_box(None, &area)
                .into_iter()
                .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_))))
                .collect();
            for id in targets {
                let (ex, ey, ez) = {
                    let b = self.entity_map[&id].base();
                    (b.x, b.y, b.z)
                };
                let (dx, dy, dz) = (t.base.x - ex, t.base.y - ey, t.base.z - ez);
                let d = dx * dx + dy * dy + dz * dz;
                if d < 16.0 {
                    let mut prox = 1.0 - d.sqrt() / 4.0;
                    if Some(id) == hit {
                        prox = 1.0;
                    }
                    self.potion_affect(id, thrower, &effects, prox);
                }
            }
        }
        self.do_event(None, 2002, round_int(t.base.x), round_int(t.base.y), round_int(t.base.z), t.potion);
    }

    /// The loop body of `PotionEntity.onCollision` for one living entity.
    fn potion_affect(&mut self, id: u64, thrower: Option<u64>, effects: &[PotionEffect], prox: f64) {
        // (the thrower is a Java reference: one that left the world - a witch killed while its potion flew, a player who quit - is
        // still the object `getThrower()` returns, with its last position)
        let attacker = thrower.map(|tid| match self.entity_or_ghost(tid) {
            Some(Entity::Player(sp)) => Attacker { id: tid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: super::monsters::ench_level(sp.inventory.items[sp.selected_slot as usize].as_ref(), 21) },
            Some(Entity::PathMob(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
            Some(Entity::Bat(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
            _ => match self.removed_positions.get(&tid) {
                Some(p) => Attacker { id: tid, x: p.0, y: p.1, z: p.2, player: self.player_names.contains_key(&tid), living: true, looting: 0 },
                None => panic!("a potion whose thrower was never in the world is not ported"),
            },
        });
        let is_player = matches!(self.entity_map.get(&id), Some(Entity::Player(_)));
        let Some(mut target) = (if is_player { self.entity_map.get(&id).cloned() } else { self.entity_map.remove(&id) }) else { return };
        for e in effects {
            if potion::is_instant(e.id) {
                self.potion_affect_health(&mut target, attacker, e, prox);
            } else {
                let dur = (prox * e.duration as f64 + 0.5) as i32;
                if dur > 20 {
                    let inst = EffectInstance::new(e.id, dur, e.amplifier);
                    match &mut target {
                        Entity::Player(p) => self.player_add_effect(p, inst),
                        Entity::PathMob(m) => self.mob_add_effect(&mut m.living, inst),
                        Entity::Bat(b) => self.mob_add_effect(&mut b.living, inst),
                        _ => unreachable!("a potion target is a player, a mob or a bat"),
                    }
                }
            }
        }
        self.entity_map.insert(id, target);
    }

    /// `StatusEffect.affectHealth(thrower, target, amplifier, proximity)` of instant health and damage (inverted for the
    /// undead); a hit is `takeDamage(DamageSource.magic(target, thrower), n)` (`MAGIC` without a thrower).
    fn potion_affect_health(&mut self, target: &mut Entity, attacker: Option<Attacker>, e: &PotionEffect, prox: f64) {
        let undead = match target {
            Entity::Player(_) => false,
            Entity::PathMob(m) => m.living.is_undead(),
            Entity::Bat(b) => b.living.is_undead(),
            _ => unreachable!("a potion target is a player, a mob or a bat"),
        };
        let id = e.id;
        if (id != 6 || undead) && (id != 7 || !undead) {
            if id == 7 && !undead || id == 6 && undead {
                let n = (prox * 6i32.wrapping_shl(e.amplifier as u32) as f64 + 0.5) as i32;
                match target {
                    Entity::Player(p) => {
                        let src = match attacker {
                            Some(a) => PlayerDamage::IndirectMagic { thrower: a.id, x: a.x, z: a.z, player: a.player },
                            None => PlayerDamage::Magic,
                        };
                        self.player_take_damage(p, src, n as f32);
                    }
                    Entity::PathMob(m) => {
                        m.living.damage_magic = true;
                        match attacker {
                            Some(a) => {
                                self.pathmob_take_damage_src(m, Some(a), n as f32, true);
                            }
                            None => {
                                Self::living_take_damage(self, &mut m.base, &mut m.living, n as f32, true, false, None);
                            }
                        }
                        m.living.damage_magic = false;
                    }
                    // a bat: LivingEntity.takeDamage (a roosting bat wakes up first), magic damage that bypasses armour
                    Entity::Bat(b) => {
                        b.living.damage_magic = true;
                        Self::living_take_damage_from(self, &mut b.base, &mut b.living, n as f32, true, false, Some(&mut b.roosting), attacker);
                        b.living.damage_magic = false;
                    }
                    _ => unreachable!(),
                }
            }
        } else {
            let n = (prox * 4i32.wrapping_shl(e.amplifier as u32) as f64 + 0.5) as i32;
            match target {
                Entity::Player(p) => Self::living_heal(&mut p.living, n as f32),
                Entity::PathMob(m) => Self::living_heal(&mut m.living, n as f32),
                Entity::Bat(b) => Self::living_heal(&mut b.living, n as f32),
                _ => unreachable!(),
            }
        }
    }
}
