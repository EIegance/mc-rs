//! A player hitting an entity (`PlayerEntity.attack`, D109), bug-for-bug: the attack damage attribute (1 plus the held
//! tool's modifier), the critical hit while falling (x1.5), `takeDamage` with the player as the source (an animal first
//! resets its flee cooldown and love), the sprint knockback, the overkill achievement, the held item's wear and stats
//! (`ItemStack.attack`: swords 1, tools 2), the damage-dealt stat, the fatigue.
//!
//! Also `PlayerEntity.interact` (D110, D112): feeding animals, shearing a sheep, milking a cow, saddling a pig.
//!
//! A zombie hit by a player (D117): `ZombieEntity.takeDamage` / `MonsterEntity.takeDamage` (the walk target; the
//! reinforcements' draw on hard), and a monster hitting a player (`MonsterEntity.tryDamage`, [`World::monster_try_damage`]).
//!
//! A skeleton hit by a player (D120) takes the same `MonsterEntity.takeDamage` path; so does a creeper (D122), whose
//! `tryDamage` does nothing (`CreeperEntity.tryDamage` returns true).
//!
//! A player hitting a player (D183): `ServerPlayerEntity.takeDamage` with `DamageSource.player` ([`World::player_take_damage`]:
//! spawn protection, the pvp flag), the armour, the knockback, the kill score.
//!
//! Not ported (panics): a spider (it would target the player), zombie reinforcements,
//! enchantments (none exist yet), riding a pig.

use super::*;
use super::mobs::Attacker;
use crate::entity::{Entity, EntityBase, LivingBase, Loot, MobKind, PlayerEntity};
use crate::item::ItemStack;

impl World {
    /// `PlayerEntity.attack(target)` for the entity with id `target` (the server already refused items, orbs, arrows
    /// and the player itself).
    pub fn player_attack(&mut self, p: &mut PlayerEntity, target: u64) {
        // (the attacking player is out of the entity map while it acts: the scoreboard looks its name up here)
        self.acting_player_names.push((p.base.id, p.name.clone()));
        self.player_attack_inner(p, target);
        self.acting_player_names.pop();
    }

    /// `Entity.isOnFire()`: not fire-immune, and the timer or the synced flag. A blaze answers `isFireActive()` (its charging flag)
    /// and a magma cube `false`.
    fn entity_is_on_fire(t: &Entity) -> bool {
        match t {
            Entity::PathMob(m) if m.kind == MobKind::Blaze => m.blaze.fire_active,
            Entity::PathMob(m) if m.kind == MobKind::MagmaCube => false,
            _ => {
                let b = t.base();
                !b.immune_to_fire && (b.on_fire_timer > 0 || b.fire_flag)
            }
        }
    }

    fn player_attack_inner(&mut self, p: &mut PlayerEntity, target: u64) {
        if matches!(self.entity_map.get(&target), Some(Entity::Minecart(_) | Entity::Boat(_))) {
            return self.player_attack_vehicle(p, target);
        }
        if matches!(self.entity_map.get(&target), Some(Entity::Hanging(_))) {
            return self.player_attack_hanging(p, target);
        }
        // (a player stays in the map while it is hurt - its death drops items, which the tracker places by the players'
        // positions - and the hurt copy replaces it: D183)
        let hit_player = matches!(self.entity_map.get(&target), Some(Entity::Player(_)));
        let Some(mut t) = (if hit_player { self.entity_map.get(&target).cloned() } else { self.entity_map.remove(&target) }) else { return };
        // canBePunched: living entities (minecarts and boats are not ported); onPunched: false
        let living = matches!(t, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_));
        if !living {
            // a fireball can be punched back (ProjectileEntity.takeDamage); the rest cannot
            if let Entity::Fireball(f) = &mut t {
                self.player_attack_fireball(p, target, f);
            }
            let crystal = matches!(t, Entity::Crystal(_));
            self.entity_map.insert(target, t);
            if crystal {
                self.player_attack_crystal(p, target);
            }
            return;
        }
        // the ATTACK_DAMAGE attribute: base 1, the held item's modifiers (operation 0: added)
        let mut dmg = crate::entity::attribute_value(p.attack_base, &p.attack_mods) as f32;
        // the target is living: the held item's damage enchantments (by the target's mob type) and knockback
        let held = p.inventory.items[p.held_idx()].clone();
        let target_kind = match &t {
            Entity::PathMob(m) => Some(m.kind),
            _ => None,
        };
        let extra = super::monsters::ench_extra_damage(held.as_ref(), super::monsters::mob_type_of(target_kind));
        let mut knockback = super::monsters::ench_level(held.as_ref(), 19);
        let fire_aspect = super::monsters::ench_level(held.as_ref(), 20);
        if p.base.sprinting {
            knockback += 1;
        }
        if dmg > 0.0 || extra > 0.0 {
            let crit = p.base.fall_distance > 0.0 && !p.base.on_ground && !self.is_climbing(&p.base, &p.living) && !p.living.in_water && !p.living.has_effect(super::effects::BLINDNESS) && p.base.vehicle.is_none();
            if crit && dmg > 0.0 {
                dmg *= 1.5f32;
            }
            let total = dmg + extra;
            let attacker = Attacker { id: p.base.id, x: p.base.x, y: p.base.y, z: p.base.z, player: true, living: true, looting: super::monsters::ench_level(held.as_ref(), 21) };
            // Fire Aspect: a target that is not burning (`isOnFire`: not fire-immune, and the timer or the synced flag) is set alight
            // for a second first, so that a blow that does not land can put it out again
            let mut fire_started = false;
            if fire_aspect > 0 && !Self::entity_is_on_fire(&t) {
                fire_started = true;
                Self::entity_set_on_fire_for_ent(&mut t, 1);
            }
            let hit = match &mut t {
                Entity::PathMob(m) => {
                    if m.kind == MobKind::Enderman {
                        // EndermanEntity.takeDamage: angry, and a player's hit makes it stay so
                        m.living.set_ender_angry(true);
                        m.ender.attacked_by_player = true;
                    }
                    if matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Enderman | MobKind::Blaze | MobKind::Wither) {
                        Self::silverfish_hurt(m);
                        if m.kind == MobKind::ZombiePigman {
                            // ZombiePigmanEntity.takeDamage: a player's blow angers the pigmen around (and this one)
                            self.pigman_anger_around(m, attacker.id);
                        }
                        // (ZombieEntity.takeDamage ->) MonsterEntity.takeDamage -> LivingEntity.takeDamage
                        let hit = Self::living_take_damage_from(self, &mut m.base, &mut m.living, total, false, false, None, Some(attacker));
                        if hit {
                            // MonsterEntity: no rider or vehicle, not itself: the walk target is the attacker
                            // (VOX-CLERIC-SUMMON: a spectral minion never turns on whoever hits it: `vox_minions_tick` picks its targets)
                            if !m.living.minion {
                                m.mob.walk_target = Some(attacker.id);
                            }
                            // ZombieEntity: the attack target, else the walk target (just set, alive), else the attacker:
                            // always a target here. Reinforcements: hard difficulty only (no draw before)
                            if matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman) {
                                self.zombie_reinforcements(m, Some(attacker), Some(p.base.shape));
                            }
                        }
                        hit
                    } else {
                    if m.kind == MobKind::Horse && m.base.rider == Some(attacker.id) {
                        // HorseBaseEntity.takeDamage: its rider's blows do nothing (`rider.equals(attacker) ? false : super.takeDamage`:
                        // AnimalEntity's flee cooldown and love reset are in the super call, which is not made)
                        false
                    } else {
                    if !matches!(m.kind, MobKind::Squid | MobKind::Slime | MobKind::MagmaCube | MobKind::Ghast | MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem) {
                        // AnimalEntity.takeDamage: the flee cooldown, no walk target, out of love
                        m.fast_movement_cooldown = 60;
                        m.in_love = 0;
                    }
                    if m.kind == MobKind::Wolf {
                        // (the walk target is cleared by AnimalEntity.takeDamage too: wolves have none)
                        m.mob.walk_target = None;
                    }
                        Self::living_take_damage_from(self, &mut m.base, &mut m.living, total, false, false, None, Some(attacker))
                    }
                    }
                }
                Entity::Bat(b) => Self::living_take_damage_from(self, &mut b.base, &mut b.living, total, false, false, Some(&mut b.roosting), Some(attacker)),
                Entity::Player(pt) => {
                    // ServerPlayerEntity.takeDamage(DamageSource.player(this), total): spawn protection, canAttack (pvp), then
                    // PlayerEntity / LivingEntity.takeDamage (not scaled with the difficulty). EntityDamageSource.getDeathMessage
                    // has a variant for a renamed weapon in the attacker's hand
                    let item = held.as_ref().and_then(crate::anvil::custom_hover_name).map(|n| super::hazards::intern_name(&n));
                    let src = super::mining::PlayerDamage::Player { id: p.base.id, x: p.base.x, z: p.base.z, name: super::hazards::intern_name(&p.name), item };
                    self.player_take_damage(pt, src, total)
                }
                _ => unreachable!(),
            };
            let tid = t.base().network_id;
            if hit {
                // PlayerEntity.attack: setLastAttackedMob(target): only a LivingEntity is kept
                p.living.last_attacked_mob = matches!(t, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_)).then_some(target);
                p.living.last_attack_time = p.base.ticks;
                if knockback > 0 {
                    let a = p.base.yaw * std::f32::consts::PI / 180.0f32;
                    let b = t.base_mut();
                    b.velocity_x += (-crate::math_helper::sin(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_y += 0.1;
                    b.velocity_z += (crate::math_helper::cos(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_dirty = true;
                    p.base.velocity_x *= 0.6;
                    p.base.velocity_z *= 0.6;
                    Self::player_set_sprinting(p, false);
                }
                if crit {
                    // addCritParticles: animation 6 of the target, to the player's trackers and the player
                    self.entity_notify(EntityEvent::CritAnimation { player: p.base.id, target: tid, action: 6 });
                }
                if extra > 0.0 {
                    self.entity_notify(EntityEvent::CritAnimation { player: p.base.id, target: tid, action: 7 });
                }
                if total >= 18.0f32 {
                    // the overkill achievement
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + 25, amount: 1 });
                }
                // ThornsEnchantment.applyDamageWildcard(this, target, this.random): the target player's armour
                if let Entity::Player(pt) = &mut t {
                    let (damage, worn) = self.thorns_roll(&pt.inventory.armor, &p.living.random);
                    if let Some(d) = damage {
                        let src = super::mining::PlayerDamage::Thorns { id: pt.base.id, x: pt.base.x, z: pt.base.z, player: true };
                        self.player_take_damage(p, src, d as f32);
                        self.living_sound(&p.base, "damage.thorns", 0.5f32, 1.0f32);
                    }
                    self.thorns_wear(pt, worn, damage.is_some());
                }
                // (D197) a mob in thorns armour: the same, on its equipment (its slots, the held item first)
                if let Entity::PathMob(m) = &mut t {
                    let name = super::hazards::path_mob_name(m);
                    self.thorns_against_player(p, &mut m.base, &mut m.living, name);
                }
                if let Entity::Bat(b) = &mut t {
                    let name = super::hazards::bat_name(b);
                    self.thorns_against_player(p, &mut b.base, &mut b.living, name);
                }
            }
            // ItemStack.attack: swords wear by 1, tools by 2; the used-item stat
            let sel = p.held_idx();
            if let Some(id) = p.inventory.items[sel].as_ref().map(|s| s.id) {
                let wear = match id {
                    267 | 268 | 272 | 276 | 283 => 1,
                    256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => 2,
                    _ => 0,
                };
                if wear > 0 {
                    if self.take_damage_and_break(p, sel, wear) {
                        self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + id, amount: 1 });
                    }
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16908288 + id, amount: 1 });
                    if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                        p.inventory.items[sel] = None;
                    }
                }
                if id == 329 {
                    // SaddleItem.attack: interact(stack, null, target) saddles a pig that is neither saddled nor a baby
                    // (one saddle used up); the attack always counts as the item used
                    if let Entity::PathMob(m) = &mut t {
                        if m.kind == MobKind::Pig && !m.living.baby && !matches!(m.living.loot, Loot::Pig { saddled: true }) {
                            m.living.loot = Loot::Pig { saddled: true };
                            p.inventory.items[sel].as_mut().expect("held").size -= 1;
                        }
                    }
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16908288 + id, amount: 1 });
                    if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                        p.inventory.items[sel] = None;
                    }
                }
            }
            // the damage-dealt stat (tenths, Math.round), the fatigue
            let tenths = crate::math_helper::floor_f(total * 10.0f32 + 0.5f32);
            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 2020, amount: tenths });
            if fire_aspect > 0 && hit {
                Self::entity_set_on_fire_for_ent(&mut t, fire_aspect * 4);
            } else if fire_started {
                // Entity.extinguish()
                t.base_mut().on_fire_timer = 0;
            }
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + 0.3f32).min(40.0f32);
            }
        }
        self.entity_map.insert(target, t);
    }

    /// `PlayerEntity.interact(target)` (a right-click on an entity): `MobEntity.interact` (the lead, `leash.rs`), the kind's `interactMob` - a cow given a bucket (milk), a sheep given shears (wool), an animal fed its
    /// breeding item (wheat; carrots for pigs; seeds for chickens) at age 0 and out of love: one used up (not in
    /// creative), love for 600 ticks, entity event 18; a saddled pig is ridden (not ported) - and, when that returned
    /// false, the held item's `interact` (a saddle on a pig; a dye on a sheep and a name tag, `mob_items.rs`). A spawn egg on a passive mob makes a baby of
    /// its kind (`egg_baby.rs`); curing is not ported; otherwise nothing happens.
    pub fn player_interact_entity(&mut self, p: &mut PlayerEntity, target: u64) {
        match self.entity_map.get(&target) {
            Some(Entity::Minecart(_)) => {
                // (`bp_cart_stacking`: a minecart in hand puts a new cart on the rail under this one)
                if self.minecart_stack_place(p, target) {
                    return;
                }
                self.minecart_interact(p, target);
                return;
            }
            Some(Entity::Boat(_)) => {
                // (`bp_leads`: a lead, shears or the holder's click are the lead's before they board)
                if !self.boat_interact_leash(p, target) {
                    self.boat_interact(p, target);
                }
                return;
            }
            Some(Entity::Hanging(_)) => {
                self.hanging_interact(p, target);
                return;
            }
            _ => {}
        }
        let sel = p.held_idx();
        let held = p.inventory.items[sel].as_ref().map(|s| s.id);
        let creative = p.abilities.creative_mode;
        // MobEntity.interact (final): the leash, before the kind's interactMob
        if self.mob_interact_leash(p, target) {
            return;
        }
        let Some(Entity::PathMob(m)) = self.entity_map.get(&target) else {
            if matches!(self.entity_map.get(&target), Some(Entity::Bat(_))) {
                // a bat has no interactMob (AmbientMobEntity: false): the held item's interact (a name tag); other items,
                // a spawn egg included, do nothing
                if held.is_some() {
                    self.mob_item_interact(p, target, sel);
                }
            }
            return;
        };
        let kind = m.kind;
        let sheep_shearable = !matches!(m.living.loot, Loot::Sheep { sheared: true, .. }) && !m.living.baby;
        // VillagerEntity.interactMob: a living, adult villager with no customer opens its trades (not for a spawn egg)
        if kind == MobKind::Villager && held != Some(383) {
            // VOX (alpha 2, E5): a bandit takes the click itself
            if self.vox.is_some() && self.vox_hostile_on_interact(p, target, held) {
                return;
            }
            let Some(Entity::PathMob(v)) = self.entity_map.get_mut(&target) else { unreachable!("the target") };
            if !v.base.removed && v.living.health > 0.0 && v.vil.customer.is_none() && !v.living.baby {
                v.vil.customer = Some(p.base.id);
                self.entity_notify(EntityEvent::OpenTrader { player: p.base.id, villager: target });
                return;
            }
        }
        if kind == MobKind::MushroomCow && self.mooshroom_interact(p, target, held, sel) {
            return;
        }
        if kind == MobKind::Wolf && self.wolf_interact(p, target, held, sel) {
            return;
        }
        if kind == MobKind::Ocelot && self.ocelot_interact(p, target, held, sel) {
            return;
        }
        if kind == MobKind::Horse && self.horse_interact(p, target, held, sel) {
            return;
        }
        // CowEntity.interactMob: a bucket (not in creative) becomes a milk bucket; true
        if matches!(kind, MobKind::Cow | MobKind::MushroomCow) && held == Some(325) && !creative {
            let st = p.inventory.items[sel].as_mut().expect("held");
            let was = st.size;
            st.size -= 1;
            if was == 1 {
                p.inventory.items[sel] = Some(ItemStack::new(335, 1, 0));
            } else {
                let mut milk = ItemStack::new(335, 1, 0);
                if !p.inventory.add_item(&mut milk, creative) {
                    self.player_drop_item(p, ItemStack::new(335, 1, 0));
                }
            }
            return;
        }
        // SheepEntity.interactMob: shears on a sheep with wool that is not a lamb; then AnimalEntity.interactMob
        if kind == MobKind::Sheep && held == Some(359) && sheep_shearable {
            self.sheep_shear(p, target, sel);
        }
        let breeding = held.is_some_and(|id| match kind {
            MobKind::Pig => id == 391,
            MobKind::Chicken => matches!(id, 295 | 361 | 362 | 372),
            MobKind::Cow | MobKind::Sheep | MobKind::MushroomCow => id == 296,
            MobKind::Wolf => super::pets::wolf_food_points(id).is_some(),
            MobKind::Ocelot => id == 349,
            _ => false,
        });
        if kind == MobKind::Zombie && held == Some(322) && self.zombie_interact(p, target, sel) {
            return;
        }
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { unreachable!("the target") };
        if breeding && m.age == 0 && m.in_love <= 0 {
            if !creative {
                let st = p.inventory.items[sel].as_mut().expect("held");
                st.size -= 1;
                if st.size <= 0 {
                    p.inventory.items[sel] = None;
                }
            }
            // lovePlayer: 600 ticks, no walk target, entity event 18
            m.in_love = 600;
            let nid = m.base.network_id;
            self.entity_notify(EntityEvent::Status { entity: nid, status: 18 });
            return;
        }
        // PassiveEntity.interactMob with a spawn egg in hand: true for every passive mob (the egg's kind makes a baby; B1)
        if held == Some(383) && super::egg_baby::is_passive(kind) {
            self.passive_spawn_egg(p, target, sel);
            return;
        }
        // PigEntity.interactMob: a saddled pig that nobody else rides is ridden by the player
        let pig_saddled = matches!(m.living.loot, Loot::Pig { saddled: true });
        let pig_baby = m.living.baby;
        if kind == MobKind::Pig && pig_saddled && (m.base.rider.is_none() || m.base.rider == Some(p.base.id)) {
            // PigEntity.interactMob: a saddled pig that nobody else rides is ridden by the player
            self.player_start_riding(p, Some(target));
            return;
        }
        // (a spawn egg on a non-passive mob does nothing here: `SpawnEggItem` does not override `Item.interact`, which is false)
        // the held item's interact(player, living): SaddleItem on a pig (true for any pig). In creative it works on a
        // copy of the stack, so nothing is used up.
        if kind == MobKind::Pig && held == Some(329) {
            if !pig_saddled && !pig_baby {
                m.living.loot = Loot::Pig { saddled: true };
                if !creative {
                    p.inventory.items[sel].as_mut().expect("held").size -= 1;
                }
            }
            if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                p.inventory.items[sel] = None;
            }
            return;
        }
        // the dye on a sheep, the name tag on a mob (D184)
        if held.is_some() {
            self.mob_item_interact(p, target, sel);
        }
    }

    /// `SheepEntity.interactMob` shearing: `setSheared(true)`, `1 + nextInt(3)` wool of the sheep's colour dropped one
    /// metre above it (`dropItem(stack, 1.0F)`), each pushed up / sideways with the sheep's Random right after
    /// `addEntity` (after the oracle's pin), then the shears wear by 1 and the sheep sounds.
    fn sheep_shear(&mut self, p: &mut PlayerEntity, target: u64, sel: usize) {
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { unreachable!("the sheep") };
        let color = match m.living.loot {
            Loot::Sheep { color, .. } => color,
            _ => 0,
        };
        m.living.loot = Loot::Sheep { sheared: true, color };
        let count = 1 + m.living.random.next_int_bounded(3);
        let base = m.base.clone();
        for _ in 0..count {
            let item = self.entity_drop_stack_id(&base, ItemStack::new(35, 1, color & 15), 1.0);
            let Some(Entity::PathMob(m)) = self.entity_map.get(&target) else { unreachable!("the sheep") };
            let r = &m.living.random;
            let dy = (r.next_float() * 0.05f32) as f64;
            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;
            let dz = ((r.next_float() - r.next_float()) * 0.1f32) as f64;
            if let Some(item) = item {
                self.add_item_velocity(item, dx, dy, dz);
            }
        }
        if self.take_damage_and_break(p, sel, 1) {
            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + 359, amount: 1 });
        }
        self.living_sound(&base, "mob.sheep.shear", 1.0f32, 1.0f32);
    }
}

impl World {
    /// The deciding half of `ThornsEnchantment.applyDamageWildcard(attacker, victim, random)` for a player victim: the
    /// highest thorns level among the armour, the roll `random.nextFloat() < 0.15F * level` (none for level 0) and, on a
    /// success, the damage for the attacker (`1 + nextInt(4)`, or `level - 10` above level 10); the index of the first armour
    /// piece with thorns, which then wears ([`World::thorns_wear`]) after the attacker took the damage.
    pub(super) fn thorns_roll(&mut self, equipment: &[Option<ItemStack>], random: &mc_jvm::JavaRandom) -> (Option<i32>, Option<usize>) {
        let level = equipment.iter().map(|s| super::monsters::ench_level(s.as_ref(), 7)).max().unwrap_or(0);
        let worn = equipment.iter().position(|s| super::monsters::ench_level(s.as_ref(), 7) > 0);
        if level > 0 && random.next_float() < 0.15f32 * level as f32 {
            let damage = if level > 10 { level - 10 } else { 1 + random.next_int_bounded(4) };
            (Some(damage), worn)
        } else {
            (None, worn)
        }
    }

    /// `ThornsEnchantment.applyDamageWildcard(player, mob, player.random)` for a mob victim (D197): the roll on the player's
    /// Random, the damage to the player (a thorns source whose attacker is the mob: scaled with the difficulty), the sound,
    /// then the wear of the mob's piece (its own Random for unbreaking).
    pub(super) fn thorns_against_player(&mut self, p: &mut PlayerEntity, e: &mut EntityBase, l: &mut LivingBase, name: &'static str) {
        let (damage, worn) = self.thorns_roll(&l.equipment, &p.living.random);
        if let Some(d) = damage {
            let src = super::mining::PlayerDamage::Thorns { id: e.id, x: e.x, z: e.z, player: false };
            // (the wearer is out of the entity map while it is hurt: the damage record names it)
            self.acting_names.push((e.id, name));
            self.player_take_damage(p, src, d as f32);
            self.acting_names.pop();
            self.living_sound(&p.base, "damage.thorns", 0.5f32, 1.0f32);
        }
        self.thorns_wear_mob(e, l, worn, damage.is_some());
    }

    /// `ItemStack.takeDamageAndBreak(amount, mob)` on the piece in slot `worn` (the end of `applyDamageWildcard`: 3 when the
    /// attacker was hurt, else 1): unbreaking from the mob's own Random; a broken piece: `onBrokenItem` (the sound, five
    /// particles' draws), `size--`, damage 0; the emptied stack stays in the slot.
    pub(super) fn thorns_wear_mob(&mut self, e: &EntityBase, l: &mut LivingBase, worn: Option<usize>, hurt: bool) {
        let Some(slot) = worn else { return };
        self.mob_wear_piece(e, l, slot, if hurt { 3 } else { 1 });
    }

    /// `ItemStack.takeDamageAndBreak(amount, mob)` on the piece in equipment slot `slot` (see [`World::thorns_wear_mob`]).
    pub(super) fn mob_wear_piece(&mut self, e: &EntityBase, l: &mut LivingBase, slot: usize, amount: i32) {
        let Some(mut st) = l.equipment[slot].take() else { return };
        let props = crate::item::by_id(st.id).expect("a registered item");
        if props.max_damage > 0 && !props.has_custom_data {
            let mut amount = amount;
            let level = super::monsters::ench_level(Some(&st), 34);
            let mut reduced = 0;
            let mut n = 0;
            while level > 0 && n < amount {
                let skip = super::mining::armor_item(st.id).is_some() && l.random.next_float() < 0.6f32;
                if !skip && l.random.next_int_bounded(level + 1) > 0 {
                    reduced += 1;
                }
                n += 1;
            }
            amount -= reduced;
            if amount > 0 {
                st.metadata += amount;
                if st.metadata > props.max_damage {
                    // LivingEntity.onBrokenItem: the sound (World.random), five particles (the mob's Random three times and
                    // Math.random once each)
                    let pitch = 0.8f32 + self.random.next_float() * 0.4f32;
                    self.living_sound(e, "random.break", 0.8f32, pitch);
                    for _ in 0..5 {
                        l.random.next_float();
                        self.math_random.next_double();
                        l.random.next_float();
                        l.random.next_float();
                    }
                    st.size -= 1;
                    if st.size < 0 {
                        st.size = 0;
                    }
                    st.metadata = 0;
                }
            }
        }
        l.equipment[slot] = Some(st);
    }

    /// The end of `ThornsEnchantment.applyDamageWildcard`: the armour piece with thorns takes `takeDamageAndBreak(3)` when the
    /// attacker was hurt, else `takeDamageAndBreak(1)` (a broken piece counts in the items-broken statistic; its emptied stack
    /// stays in the slot).
    pub(super) fn thorns_wear(&mut self, victim: &mut PlayerEntity, worn: Option<usize>, hurt: bool) {
        let Some(i) = worn else { return };
        let Some(mut st) = victim.inventory.armor[i].take() else { return };
        let id = st.id;
        if self.stack_take_damage_and_break(victim, &mut st, if hurt { 3 } else { 1 }) {
            self.entity_notify(EntityEvent::Stat { player: victim.base.id, stat: 16973824 + id, amount: 1 });
        }
        victim.inventory.armor[i] = Some(st);
    }

    /// `ZombieEntity.tryDamage(target)` over `MonsterEntity.tryDamage`, for a zombie whose hands are empty (no
    /// enchantments: no extra damage, knockback or fire aspect, no draws) and a player target: `target.takeDamage(
    /// DamageSource.mob(this), ATTACK_DAMAGE)`, the thorns of the player's equipment (level 0: no draw), then a burning
    /// zombie that hit may set the player on fire.
    pub(super) fn monster_try_damage(&mut self, e: &mut EntityBase, l: &mut LivingBase, mp: &mut super::reinforce::MonsterParts, kind: MobKind, target: u64) -> bool {
        // SkeletonEntity.tryDamage adds the wither effect for a wither skeleton only (none exists)
        if kind == MobKind::Creeper {
            // CreeperEntity.tryDamage: true, no damage (the explosion is its attack)
            return true;
        }
        // (NP3, D: the callers are the melee goal of a zombie, a skeleton or a creeper (above) and the old AI's `targetInSight` of a
        // pigman, an enderman, a blaze, a spider, a cave spider and a silverfish; the other old-AI kinds (slime, ghast, squid, dragon)
        // never call `tryDamage` here)
        assert!(matches!(kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Enderman | MobKind::Blaze), "a {kind:?} attacking is not ported");
        // the ATTACK_DAMAGE attribute: the base plus the modifiers (the held weapon's, Weakness and Strength)
        let mut amount = l.attack_damage_value().expect("a monster has an attack damage") as f32;
        let held = l.equipment[0].as_ref();
        let hit = match self.entity_map.get(&target) {
            Some(Entity::Player(pl)) => {
                // the target is living (a player: no mob type): the held item's damage enchantments and knockback
                amount += super::monsters::ench_extra_damage(held, 0);
                let knockback = super::monsters::ench_level(held, 19);
                let fire_aspect = super::monsters::ench_level(held, 20);
                // the player is in the map (the world's entity tick): damage a copy of it and put it back
                let mut p = pl.clone();
                // (the attacker is `this`: its name for the damage record even when the entity map no longer holds the object - a soak
                // crashed with "an attacker of that kind is not ported: None" for a mob that left the map during its own tick)
                let attacker_name = if l.custom_name.is_empty() { World::variant_name(l).unwrap_or_else(|| super::hazards::mob_name(kind)) } else { super::hazards::intern_name(&l.custom_name.to_string()) };
                self.acting_names.push((e.id, attacker_name));
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Mob { id: e.id, x: e.x, z: e.z }, amount);
                self.acting_names.pop();
                if hit {
                    if knockback > 0 {
                        let a = e.yaw * std::f32::consts::PI / 180.0f32;
                        p.base.velocity_x += (-crate::math_helper::sin(a) * knockback as f32 * 0.5f32) as f64;
                        p.base.velocity_y += 0.1;
                        p.base.velocity_z += (crate::math_helper::cos(a) * knockback as f32 * 0.5f32) as f64;
                        p.base.velocity_dirty = true;
                        e.velocity_x *= 0.6;
                        e.velocity_z *= 0.6;
                    }
                    // the fire aspect of the weapon: `target.setOnFireFor(level * 4)` (a worn fire protection shortens it)
                    if fire_aspect > 0 {
                        let ticks = super::protection::modify_on_fire_timer(&p.inventory.armor, fire_aspect * 4 * 20);
                        if p.base.on_fire_timer < ticks {
                            p.base.on_fire_timer = ticks;
                        }
                    }
                    // ThornsEnchantment.applyDamageWildcard(this, target, this.random): the player's armour
                    let (damage, worn) = self.thorns_roll(&p.inventory.armor, &l.random);
                    if let Some(d) = damage {
                        // the monster takes the damage through its own takeDamage (the pigman's anger, the zombie's reinforcements,
                        // the walk target); the thorns of the player's armour name the player as the attacker
                        let atk = Attacker { id: p.base.id, x: p.base.x, y: p.base.y, z: p.base.z, player: true, living: true, looting: super::monsters::ench_level(p.inventory.items[p.held_idx()].as_ref(), 21) };
                        self.monster_take_damage_parts(e, l, mp, kind, Some(atk), d as f32, false, None);
                        self.living_sound(e, "damage.thorns", 0.5f32, 1.0f32);
                    }
                    self.thorns_wear(&mut p, worn, damage.is_some());
                    // SkeletonEntity.tryDamage: a wither skeleton's hit adds the wither effect for 200 ticks
                    if l.wither_attack {
                        self.player_add_effect(&mut p, crate::entity::EffectInstance::new(20, 200, 0));
                    }
                    // CaveSpiderEntity.tryDamage: poison for 7 seconds on normal, 15 on hard
                    if kind == MobKind::CaveSpider {
                        let seconds = match self.difficulty {
                            2 => 7,
                            3 => 15,
                            _ => 0,
                        };
                        if seconds > 0 {
                            self.player_add_effect(&mut p, crate::entity::EffectInstance::new(19, seconds * 20, 0));
                        }
                    }
                }
                self.entity_map.insert(target, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(m)) => {
                let target_kind = m.kind;
                amount += super::monsters::ench_extra_damage(held, super::monsters::mob_type_of(Some(target_kind)));
                let knockback = super::monsters::ench_level(held, 19);
                let fire_aspect = super::monsters::ench_level(held, 20);
                let attacker = Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true, looting: 0 };
                // ZombieEntity.onKill draws from the zombie's own Random while the victim dies: lend it to the world
                if kind == MobKind::Zombie {
                    self.killer_random = Some(std::mem::replace(&mut l.random, mc_jvm::JavaRandom::new(0)));
                }
                let hit = self.mob_deal_damage(attacker, target, amount);
                if kind == MobKind::Zombie {
                    l.random = self.killer_random.take().expect("lent");
                }
                if hit {
                    if knockback > 0 {
                        // target.addVelocity(-sin(yaw) * level * 0.5F, 0.1, cos(yaw) * level * 0.5F); the attacker slows down
                        let a = e.yaw * std::f32::consts::PI / 180.0f32;
                        if let Some(v) = self.entity_map.get_mut(&target) {
                            let b = v.base_mut();
                            b.velocity_x += (-crate::math_helper::sin(a) * knockback as f32 * 0.5f32) as f64;
                            b.velocity_y += 0.1;
                            b.velocity_z += (crate::math_helper::cos(a) * knockback as f32 * 0.5f32) as f64;
                            b.velocity_dirty = true;
                        }
                        e.velocity_x *= 0.6;
                        e.velocity_z *= 0.6;
                    }
                    if fire_aspect > 0 {
                        self.entity_set_on_fire_for(target, fire_aspect * 4);
                    }
                    // ThornsEnchantment.applyDamageWildcard(this, target, this.random): the victim's armour (the victim stays in the map)
                    let (equipment, vpos) = match self.entity_map.get(&target) {
                        Some(Entity::PathMob(v)) => (v.living.equipment.clone(), (v.base.x, v.base.y, v.base.z)),
                        _ => unreachable!("the victim of a hit"),
                    };
                    let (damage, worn) = self.thorns_roll(&equipment, &l.random);
                    if let Some(d) = damage {
                        // the monster takes the damage through its own takeDamage (the zombie's reinforcements, the walk target)
                        let atk = Attacker { id: target, x: vpos.0, y: vpos.1, z: vpos.2, player: false, living: true, looting: 0 };
                        self.monster_take_damage_parts(e, l, mp, kind, Some(atk), d as f32, false, None);
                        self.living_sound(e, "damage.thorns", 0.5f32, 1.0f32);
                    }
                    if worn.is_some() {
                        let Some(Entity::PathMob(mut v)) = self.entity_map.remove(&target) else { unreachable!() };
                        self.thorns_wear_mob(&v.base, &mut v.living, worn, damage.is_some());
                        self.entity_map.insert(target, Entity::PathMob(v));
                    }
                    // CaveSpiderEntity.tryDamage: poison for 7 seconds on normal, 15 on hard
                    if kind == MobKind::CaveSpider {
                        let seconds = match self.difficulty {
                            2 => 7,
                            3 => 15,
                            _ => 0,
                        };
                        if seconds > 0 {
                            let Some(Entity::PathMob(mut v)) = self.entity_map.remove(&target) else { unreachable!() };
                            self.mob_add_effect(&mut v.living, crate::entity::EffectInstance::new(19, seconds * 20, 0));
                            self.entity_map.insert(target, Entity::PathMob(v));
                        }
                    }
                }
                hit
            }
            // (NP3, D: the target is the attack target of a goal (a player, a villager, or the `LivingEntity` that last hurt the mob: a
            // player or a mob, never a bat, which does not attack) or the old AI's walk target, `source.getAttacker()`: a living
            // attacker, or a shooterless arrow or fireball (its own attacker), which is removed in the tick it hurt the mob, so
            // `walkTarget.isAlive()` is false before `targetInSight` can run)
            // (the target is no longer in this world: it left it, or the mob was carried through a portal in its own tick with a target of the
            // world it left - `Entity.changeDimension` ticks the old object once in the destination, and the copy made of its NBT has no target:
            // that tick attacks nothing)
            None => false,
            other => panic!("a monster attacking {other:?} is not ported"),
        };
        // ZombieEntity.tryDamage: `isOnFire()` (the timer or the synced flag; a zombie is never fire-immune)
        if kind == MobKind::Zombie && hit && l.equipment[0].is_none() && (e.on_fire_timer > 0 || e.fire_flag) && l.random.next_float() < self.difficulty as f32 * 0.3f32 {
            self.entity_set_on_fire_for(target, 2 * self.difficulty);
        }
        hit
    }
}

impl World {
    /// `PlayerEntity.attack(target)` on a minecart or a boat (not living: no enchantment bonus or critical hit, no item
    /// wear): `takeDamage(DamageSource.player(this), damage)`, knockback when sprinting, the fatigue.
    fn player_attack_vehicle(&mut self, p: &mut PlayerEntity, target: u64) {
        // the attack damage attribute: base 1 and every modifier (added; times the sum; times each: Strength is operation 2)
        let dmg = crate::entity::attribute_value(p.attack_base, &p.attack_mods) as f32;
        let knockback = if p.base.sprinting { 1 } else { 0 };
        if dmg > 0.0 {
            // (the vehicle stays in the world while it takes the damage: its rider is put back on it)
            let mut t = self.entity_map.get(&target).cloned().expect("the target");
            let hit = match &mut t {
                Entity::Minecart(m) => self.minecart_take_damage(m, dmg, Some(p)),
                Entity::Boat(b) => self.boat_take_damage(b, dmg, Some(p)),
                _ => unreachable!(),
            };
            if hit {
                if knockback > 0 {
                    let a = p.base.yaw * std::f32::consts::PI / 180.0f32;
                    let b = t.base_mut();
                    b.velocity_x += (-crate::math_helper::sin(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_y += 0.1;
                    b.velocity_z += (crate::math_helper::cos(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_dirty = true;
                    p.base.velocity_x *= 0.6;
                    p.base.velocity_z *= 0.6;
                    Self::player_set_sprinting(p, false);
                }
                if dmg >= 18.0f32 {
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + 25, amount: 1 });
                }
                // setLastAttackedMob(boat / minecart): not a LivingEntity, so null (the time is still set)
                p.living.last_attacked_mob = None;
                p.living.last_attack_time = p.base.ticks;
            }
            // the entity may have been removed (the world drops it at the end of the tick); what its damage changed stays
            self.entity_map.insert(target, t);
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + 0.3f32).min(40.0f32);
            }
        }
    }
}
