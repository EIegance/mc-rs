//! Thrown projectiles (`ThrownEntity`: snowballs, eggs), bug-for-bug: their tick (block ray trace, the nearest entity
//! whose box grown by 0.3 the path clips, collision, drag 0.99 or 0.8 in water, gravity 0.03, yaw / pitch eased from
//! atan2) and the parts of `Entity.baseTick` they use (water splash with the entity's Random, fire, lava, the void).
//!
//! Also arrows (`ArrowEntity`) and the bow (`BowItem`, D116): drawing (`startUsing`), releasing (`stopUsing`: the charge,
//! the shooter constructor, wear, sound, the arrow consumed), an arrow hitting a block or a living entity (damage, the
//! stuck-arrow count, the hit sound) and being picked up again (`onPlayerCollision`).
//!
//! A skeleton's shot (D120): the aiming constructor and `SkeletonEntity.doRangedAttack`; its arrow hitting a player
//! (`PlayerDamage::Arrow`, the stuck arrows).
//!
//! Snowballs, eggs and ender pearls thrown by a player (D141): `startUsing` (the stack, the `random.bow` sound from the
//! static Item.random, the thrower's constructor), the impact (`onCollision`: damage 0 to a hit entity - a player, an
//! animal or a squid; an egg's chickens; a pearl's 32 particle draws and the thrower's teleport and 5 of fall damage).
//! Eggs are not saved (not registered in 1.6.4).
//!
//! Not ported (panics): a throwable entering a nether portal, a throwable hitting a monster or a blaze; enchanted bows,
//! an arrow hitting a monster, an arrow without a shooter hitting a living entity, a player's arrow hitting a player.

use super::mobs::Attacker;
use super::*;
use crate::entity::{Entity, EntityBase, LivingBase, MobKind, PathMob, PlayerEntity, ThrownEntity, ThrownKind};
use crate::item::ItemStack;

impl World {
    /// `Entity.baseTick` for an entity that is not an item: `checkWaterCollisions` (the box lowered by 0.4 and shrunk by
    /// 0.001; entering water, unless on the first tick, draws a splash: 2 floats for the sound, then per particle 3 and
    /// 2 floats), the fire timer, lava, the void.
    pub(super) fn thrown_base_tick(&mut self, t: &mut ThrownEntity) -> bool {
        if !self.portal_resume {
            t.last_pitch = t.pitch;
            t.last_yaw = t.base.yaw;
            // the portal step: true when `changeDimension` is due (the caller carries the entity over)
            if !self.empty_for_missing && Self::portal_step(&mut t.base, false, self.nether_allowed) {
                return true;
            }
        }
        let b = t.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut t.base) {
            if !t.in_water && !t.base.first_tick {
                // `playSound("liquid.splash", volume from the velocity, 1.0F + (nextFloat - nextFloat) * 0.4F)`: the sound goes to every
                // listener (a throwable is no player: nobody is left out)
                let v = &t.base;
                let sum = v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64;
                let mut vol = crate::math_helper::sqrt_d(sum) * 0.2f32;
                if vol > 1.0f32 {
                    vol = 1.0f32;
                }
                let pitch = 1.0f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
                self.living_sound(&t.base, "liquid.splash", vol, pitch);
                self.water_entry_particles(&t.base, &t.random);
            }
            t.base.fall_distance = 0.0;
            t.in_water = true;
            t.base.on_fire_timer = 0;
        } else {
            t.in_water = false;
        }
        if self.remote_mob_move {
            // `Entity.baseTick` on a multiplayer client: `onFireTimer = 0` (whether it burns is the synced flag, data 0 bit 0)
            t.base.on_fire_timer = 0;
        } else if t.base.on_fire_timer > 0 {
            if t.base.on_fire_timer % 20 == 0 {
                // takeDamage(ON_FIRE, 1): Entity.takeDamage only marks it damaged (a velocity packet follows)
                t.base.damaged |= !t.base.invulnerable;
            }
            t.base.on_fire_timer -= 1;
        }
        let s = t.base.shape;
        let lava_box = crate::entity::Aabb::new(
            s.min_x + 0.1f32 as f64,
            s.min_y + 0.4f32 as f64,
            s.min_z + 0.1f32 as f64,
            s.max_x - 0.1f32 as f64,
            s.max_y - 0.4f32 as f64,
            s.max_z - 0.1f32 as f64,
        );
        if self.contains_material_pub(&lava_box, Material::Lava) {
            // takeLavaDamage: takeDamage(LAVA, 4) marks it damaged, setOnFireFor(15)
            t.base.damaged |= !t.base.invulnerable;
            if t.base.on_fire_timer < 300 {
                t.base.on_fire_timer = 300;
            }
            t.base.fall_distance *= 0.5f32;
        }
        if t.base.y < self.void_y() {
            t.base.removed = true;
        }
        if !self.remote_mob_move {
            // (`!isMultiplayer`: a client's flag is what the server's data packets set)
            t.base.set_fire_flag(t.base.on_fire_timer > 0);
        }
        t.base.first_tick = false;
        false
    }

    /// `ThrownEntity.tick`.
    pub(super) fn thrown_tick(&mut self, t: &mut ThrownEntity) {
        let (lx, lz) = (t.base.x, t.base.z);
        if self.thrown_base_tick(t) {
            // Entity.changeDimension: the throwable as it is now goes over, this object is removed
            self.queue_dimension_change(Entity::Thrown(t.clone()));
            t.base.removed = true;
            return;
        }
        self.portal_resume = false;
        if t.shake > 0 {
            t.shake -= 1;
        }
        if t.in_ground {
            if self.get_block(t.block_x, t.block_y, t.block_z) == t.in_block {
                t.ticks_in_block += 1;
                if t.ticks_in_block == 1200 {
                    t.base.removed = true;
                }
                return;
            }
            t.in_ground = false;
            t.base.velocity_x *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_y *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_z *= (t.random.next_float() * 0.2f32) as f64;
            t.ticks_in_block = 0;
            t.ticks_in_air = 0;
        } else {
            t.ticks_in_air += 1;
        }
        let from = (t.base.x, t.base.y, t.base.z);
        let mut to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        self.vec3_pool.create_n(2);
        let block_hit = self.ray_trace(from, to);
        self.vec3_pool.create_n(2 + usize::from(block_hit.is_some()));
        if let Some(h) = &block_hit {
            to = h.point;
        }
        // the nearest entity the path clips (no thrower: dispensed); the thrower is passed by for its first 5 ticks
        let thrower = self.thrower_of(t);
        let area = t.base.shape.expanded(t.base.velocity_x, t.base.velocity_y, t.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(t.base.id), &area) {
            // (an ender dragon's part: `EnderDragonPart.hasCollision()` is true, the box is its own)
            let shape = match super::dragon::part_shape(self, id) {
                Some((shape, _)) => shape,
                None => {
                    let e = &self.entity_map[&id];
                    if !e.has_collision() {
                        continue;
                    }
                    // (var10 != var8 || ticksInAir >= 5)
                    if Some(id) == thrower && t.ticks_in_air < 5 {
                        continue;
                    }
                    e.base().shape
                }
            };
            let g = 0.3f32 as f64;
            let (clipped, made) = shape.grown(g, g, g).clip_counted(from, to);
            self.vec3_pool.create_n(made);
            if let Some(p) = clipped {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = Some(id);
                    best = d;
                }
            }
        }
        if hit_entity.is_some() {
            self.vec3_pool.create_n(1);
        }
        // (a hit entity replaces the block hit; a nether portal block hit is no impact: the throwable flies on, in the portal)
        let portal_hit = hit_entity.is_none() && block_hit.as_ref().is_some_and(|h| self.get_block(h.x, h.y, h.z) == 90);
        if portal_hit {
            t.base.on_portal_collision(lx, lz);
        } else if hit_entity.is_some() || block_hit.is_some() {
            if let Some(hid) = hit_entity {
                self.projectile_entity_hits += 1;
                // onCollision: the entity takes the throwable's damage (nothing happens to falling blocks or TNT); a
                // PotionEntity's onCollision does not damage it
                if !matches!(t.kind, ThrownKind::Potion | ThrownKind::XpBottle) {
                    self.thrown_damage_entity(hid, thrower, Some(t.kind), t.by_snow_golem);
                }
            }
            match t.kind {
                ThrownKind::Snowball => {}
                ThrownKind::Egg => self.egg_hatch(t),
                ThrownKind::EnderPearl => self.ender_pearl_land(t, thrower),
                ThrownKind::Potion => self.potion_impact(t, thrower, hit_entity),
                ThrownKind::XpBottle => self.xp_bottle_impact(t),
            }
            t.base.removed = true;
        }
        t.base.x += t.base.velocity_x;
        t.base.y += t.base.velocity_y;
        t.base.z += t.base.velocity_z;
        let h = (t.base.velocity_x * t.base.velocity_x + t.base.velocity_z * t.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        t.base.yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * 180.0 / pi_f) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        while t.pitch - t.last_pitch < -180.0f32 {
            t.last_pitch -= 360.0f32;
        }
        while t.pitch - t.last_pitch >= 180.0f32 {
            t.last_pitch += 360.0f32;
        }
        while t.base.yaw - t.last_yaw < -180.0f32 {
            t.last_yaw -= 360.0f32;
        }
        while t.base.yaw - t.last_yaw >= 180.0f32 {
            t.last_yaw += 360.0f32;
        }
        t.pitch = t.last_pitch + (t.pitch - t.last_pitch) * 0.2f32;
        t.base.yaw = t.last_yaw + (t.base.yaw - t.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if t.in_water {
            drag = 0.8f32;
        }
        t.base.velocity_x *= drag as f64;
        t.base.velocity_y *= drag as f64;
        t.base.velocity_z *= drag as f64;
        t.base.velocity_y -= t.gravity() as f64;
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        t.base.set_position(x, y, z);
    }

    /// `Entity.getThrower()` (`ThrownEntity.getThrower`): the thrower's entity id; a thrower known only by name (a
    /// thrown entity loaded from a save) is looked up among the players once, as `World.getPlayer(name)`.
    fn thrower_of(&self, t: &mut ThrownEntity) -> Option<u64> {
        if t.thrower.is_none() && !t.thrower_name.is_empty() {
            t.thrower = self.player_ids.iter().copied().find(|id| matches!(self.entity_map.get(id), Some(Entity::Player(p)) if p.name == t.thrower_name));
        }
        t.thrower
    }

    /// `ThrownEntity(world, thrower)` (the thrower's constructor, D141): at the thrower's eyes (`setPositionAndAngles`
    /// with `y + getEyeHeight()`, the eye height of the thrown entity being 0 here), 0.1 lower and 0.16 back, aimed by
    /// the thrower's yaw and pitch with speed 0.4 and `dispense(..., getPower() = 1.5, 1.0)` (the entity's Random). The
    /// entity takes the next entity seed (`World::add_entity` counts it).
    pub fn new_thrown_by(&self, kind: ThrownKind, p: &PlayerEntity) -> ThrownEntity {
        let mut t = ThrownEntity::new(kind, 0.0, 0.0, 0.0, self.entity_randoms);
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        t.thrower = Some(p.base.id);
        t.thrower_name = p.name.clone();
        // setPositionAndAngles(thrower.x, thrower.y + thrower.getEyeHeight(), thrower.z, thrower.yaw, thrower.pitch),
        // then 0.16 back and 0.1 down, then setPosition
        t.base.yaw = yaw;
        t.pitch = pitch;
        let x = p.base.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        // (the feet: `y` less the height offset the sandbox's body keeps, 1.62; 0 on a server player)
        let y = p.base.y - p.base.eye_height as f64 + 1.62f32 as f64 - 0.1f32 as f64;
        let z = p.base.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        let var3 = 0.4f32;
        let vx = -crate::math_helper::sin(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        // (PotionEntity and ExperienceBottleEntity: the vertical velocity is aimed 20 degrees higher, the power is 0.5 / 0.7)
        let offset = if matches!(kind, ThrownKind::Potion | ThrownKind::XpBottle) { -20.0f32 } else { 0.0f32 };
        let vy = -crate::math_helper::sin((pitch + offset) / 180.0f32 * pi) * var3;
        let power = match kind {
            ThrownKind::Potion => 0.5f32,
            ThrownKind::XpBottle => 0.7f32,
            _ => 1.5f32,
        };
        t.dispense(vx as f64, vy as f64, vz as f64, power, 1.0f32);
        t
    }

    /// `SnowballItem.startUsing` / `EggItem.startUsing` / `EnderPearlItem.startUsing` (D141): the held stack loses one
    /// (not in creative), `playSound(player, "random.bow", 0.5F, 0.4F / (Item.random.nextFloat() * 0.4F + 0.8F))` (to
    /// everyone: the entity-source overload), and the thrown entity is added. A creative ender pearl does nothing at all.
    /// True when the stack changed, then `ServerPlayerInteractionManager.useItem` sets the slot (an emptied slot is
    /// cleared there, before the menu is sent again).
    pub fn player_throw(&mut self, p: &mut PlayerEntity, id: i32) -> bool {
        let creative = p.abilities.creative_mode;
        if id == 368 && creative {
            return false;
        }
        let kind = match id {
            332 => ThrownKind::Snowball,
            344 => ThrownKind::Egg,
            368 => ThrownKind::EnderPearl,
            384 => ThrownKind::XpBottle,
            _ => unreachable!("not a throwable"),
        };
        let sel = p.held_idx();
        if !creative {
            let st = p.inventory.items[sel].as_mut().expect("the held stack");
            st.size -= 1;
            if st.size == 0 {
                p.inventory.items[sel] = None;
            }
        }
        let r = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned");
        let pitch = 0.4f32 / (r.next_float() * 0.4f32 + 0.8f32);
        let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
        self.entity_notify(EntityEvent::Sound { name: "random.bow", x, y, z, volume: 0.5f32, pitch, except: None });
        let t = self.new_thrown_by(kind, p);
        self.add_entity(Entity::Thrown(t));
        !creative
    }

    /// `onCollision` of a throwable with an entity: `result.entity.takeDamage(DamageSource.thrown(this, getThrower()),
    /// 0)` (the blaze's 3 is not ported: no blazes). A player target takes it at 0 damage, which does nothing but wake a
    /// sleeping player (`PlayerEntity.takeDamage` returns at 0; pvp is on in the probe). An animal or squid: the
    /// `AnimalEntity.takeDamage` prelude (the flee cooldown, out of love; not for a squid), then `LivingEntity.takeDamage`
    /// with the thrower as the attacker (none when dispensed: no knockback, a random swing). A boat takes it as
    /// `BoatEntity.takeDamage` (a swing, 0 damage; a creative thrower breaks it). Other kinds panic.
    /// The result is `takeDamage`'s (a fishing bobber hooks the entity when it is true; `kind` None).
    pub(super) fn thrown_damage_entity(&mut self, hid: u64, thrower: Option<u64>, kind: Option<ThrownKind>, by_snow_golem: bool) -> bool {
        // `EnderDragonPart.takeDamage(DamageSource.thrown(..), 0)` -> `EnderDragonEntity.takeDamage(part, source, amount)`: always
        // true; only a thrower that is a player (the source's attacker) goes on to hurt the dragon (a dispensed one has none)
        if let Some((did, part)) = super::dragon::dragon_part_of(hid) {
            let source = match thrower {
                Some(tid) if matches!(self.entity_or_ghost(tid), Some(Entity::Player(_))) || (!self.entity_map.contains_key(&tid) && self.player_names.contains_key(&tid)) => {
                    let (x, y, z) = match self.entity_or_ghost(tid) {
                        Some(e) => (e.base().x, e.base().y, e.base().z),
                        None => match self.removed_positions.get(&tid) {
                            Some(p) => *p,
                            None => panic!("a throwable whose thrower is gone is not ported"),
                        },
                    };
                    super::dragon::DragonDamage::Player(Attacker { id: tid, x, y, z, player: true, living: true, looting: 0 })
                }
                _ => super::dragon::DragonDamage::Other,
            };
            // (the amount is 0 for a snowball (no blaze), an egg, a pearl and a fishing bobber)
            let _ = kind;
            return self.dragon_part_take_damage(did, part, source, 0.0f32);
        }
        // the extension `snow-golem-damage`: a snowball a snow golem threw does the setting's damage to a mob (0 is vanilla; players never)
        let golem_damage = if by_snow_golem && kind == Some(ThrownKind::Snowball) { self.snow_golem_damage as f32 } else { 0.0f32 };
        // (a player stays in the map while it is hurt: the hurt copy replaces it)
        let hit_player = matches!(self.entity_map.get(&hid), Some(Entity::Player(_)));
        let Some(mut target) = (if hit_player { self.entity_map.get(&hid).cloned() } else { self.entity_map.remove(&hid) }) else { return false };
        let result;
        // (the thrower is a Java reference: a player in the other dimension, or one that left, is still the object `getThrower()` returns)
        let attacker = thrower.map(|tid| match self.entity_or_ghost(tid) {
            Some(Entity::Player(sp)) => Attacker { id: tid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: super::monsters::ench_level(sp.inventory.items[sp.held_idx()].as_ref(), 21) },
            Some(Entity::PathMob(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
            Some(Entity::Bat(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
            // a thrower that died keeps its last position
            _ => match self.removed_positions.get(&tid) {
                Some(p) => Attacker { id: tid, x: p.0, y: p.1, z: p.2, player: false, living: true, looting: 0 },
                None => panic!("a throwable whose thrower is gone is not ported (thrower {tid}: {:?})", self.entity_or_ghost(tid).map(std::mem::discriminant)),
            },
        });
        match &mut target {
            Entity::Player(p) => {
                result = self.player_take_damage(p, super::mining::PlayerDamage::Thrown { thrower, player: attacker.is_some_and(|a| a.player) }, 0.0);
            }
            Entity::PathMob(m) => {
                // `DamageSource.thrown(..)` is a `ProjectileDamageSource` (setProjectile): an enderman teleports instead
                m.living.damage_flags = crate::entity::DamageFlags::PROJECTILE;
                if matches!(m.kind, MobKind::Chicken | MobKind::Cow | MobKind::Pig | MobKind::Sheep | MobKind::Squid) {
                    if m.kind != MobKind::Squid {
                        // AnimalEntity.takeDamage: the flee cooldown, no walk target, out of love
                        m.fast_movement_cooldown = 60;
                        m.in_love = 0;
                    }
                    result = Self::living_take_damage_from(self, &mut m.base, &mut m.living, golem_damage, false, false, None, attacker);
                } else {
                    // SnowballEntity.onCollision: 3 damage to a blaze, else 0 (no thrower when dispensed: no attacker)
                    let amount = if kind == Some(ThrownKind::Snowball) && m.kind == MobKind::Blaze { 3.0f32.max(golem_damage) } else { golem_damage };
                    result = self.pathmob_take_damage_src(m, attacker, amount, false);
                }
            }
            // Entity.takeDamage: `markDamaged` (a velocity packet follows) unless invulnerable; it never takes the hit
            Entity::FallingBlock(_) | Entity::PrimedTnt(_) => {
                let b = target.base_mut();
                if !b.invulnerable {
                    b.damaged = true;
                }
                result = false;
            }
            // BatEntity.takeDamage: a roosting bat wakes; then LivingEntity.takeDamage at 0 damage
            Entity::Bat(b) => {
                b.living.damage_flags = crate::entity::DamageFlags::PROJECTILE;
                result = Self::living_take_damage_from(self, &mut b.base, &mut b.living, 0.0, false, false, Some(&mut b.roosting), attacker);
            }
            // MinecartEntity.takeDamage(thrown, 0): as a boat's below
            Entity::Minecart(m) => match thrower.filter(|t| matches!(self.entity_map.get(t), Some(Entity::Player(_)))) {
                Some(tid) => {
                    let Some(Entity::Player(mut tp)) = self.entity_map.get(&tid).cloned() else { unreachable!("the thrower is a player") };
                    result = self.minecart_take_damage(m, 0.0, Some(&mut tp));
                    self.entity_map.insert(tid, Entity::Player(tp));
                }
                None => {
                    result = self.minecart_take_damage(m, 0.0, None);
                }
            },
            // BoatEntity.takeDamage(thrown, 0): the swing and the damage timer; the thrower is the attacker, so a creative
            // player's boat breaks at once (no item). The thrower is out of the map while the boat is hurt (a rider
            // among them is remounted through it, as vanilla's `rider.startRiding`).
            Entity::Boat(b) => match thrower.filter(|t| matches!(self.entity_map.get(t), Some(Entity::Player(_)))) {
                Some(tid) => {
                    let Some(Entity::Player(mut tp)) = self.entity_map.get(&tid).cloned() else { unreachable!("the thrower is a player") };
                    result = self.boat_take_damage(b, 0.0, Some(&mut tp));
                    self.entity_map.insert(tid, Entity::Player(tp));
                }
                None => {
                    result = self.boat_take_damage(b, 0.0, None);
                }
            },
            // EnderCrystalEntity.takeDamage: any damage (here 0) makes it explode
            Entity::Crystal(_) => {
                self.entity_map.insert(hid, target);
                return self.crystal_take_damage(hid);
            }
            // DecorationEntity.takeDamage(DamageSource.thrown(..), 0): even no damage breaks it (the thrower is the attacker)
            Entity::Hanging(h) => {
                let creative = thrower.and_then(|t| match self.entity_map.get(&t) {
                    Some(Entity::Player(p)) => Some(p.abilities.creative_mode),
                    _ => None,
                });
                result = self.hanging_take_damage(h, creative);
            }
            // ProjectileEntity.takeDamage(DamageSource.thrown(..), 0) of a ghast's fireball: marked damaged; a thrower deflects it along
            // its look vector and becomes its shooter (a dispenser's throwable has none: false)
            Entity::Fireball(f) => {
                result = match attacker {
                    Some(a) => {
                        let look = self.attacker_look_vector(a.id);
                        let nid = self.entity_network_id(a.id);
                        Self::fireball_take_damage(f, Some((a.id, look)), nid)
                    }
                    None => Self::fireball_take_damage(f, None, 0),
                };
            }
            _ => unreachable!("an entity without collision"),
        }
        self.entity_map.insert(hid, target);
        result
    }

    /// `ExperienceBottleEntity.onCollision`: the world event 2002 (data 0) at the rounded position, then orbs worth
    /// `3 + nextInt(5) + nextInt(5)` (World.random) in all, split by `roundSize`, each at the bottle's position.
    fn xp_bottle_impact(&mut self, t: &mut ThrownEntity) {
        self.do_event(None, 2002, super::potions::round_int(t.base.x), super::potions::round_int(t.base.y), super::potions::round_int(t.base.z), 0);
        let mut n = 3 + self.random.next_int_bounded(5) + self.random.next_int_bounded(5);
        while n > 0 {
            let r = crate::entity::XpOrbEntity::round_size(n);
            n -= r;
            let o = crate::entity::XpOrbEntity::new(t.base.x, t.base.y, t.base.z, r, self.entity_randoms);
            self.add_entity(Entity::XpOrb(o));
        }
    }

    /// `EggEntity.onCollision` after the damage: when `nextInt(8) == 0` (the egg's Random, not on a multiplayer
    /// world) one chicken, or four when `nextInt(32) == 0`: baby chickens (age -24000) at the egg's position facing its
    /// yaw, pitch 0, added. The 8 snowball-poof particles are the server's no-op.
    fn egg_hatch(&mut self, t: &mut ThrownEntity) {
        if t.random.next_int_bounded(8) != 0 {
            return;
        }
        let mut count = 1;
        if t.random.next_int_bounded(32) == 0 {
            count = 4;
        }
        for _ in 0..count {
            // new ChickenEntity(world): constructed where the animal breeding constructs its child
            let mut c = self.new_animal(MobKind::Chicken, 0.0, 0.0, 0.0);
            let PathMob { base, living, age, kind, .. } = &mut c;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
            Self::set_position_and_angles(&mut c.base, &mut c.living, t.base.x, t.base.y, t.base.z, t.base.yaw, 0.0);
            self.add_entity(Entity::PathMob(Box::new(c)));
        }
    }

    /// `EnderPearlEntity.onCollision` after the damage: 32 portal particles (the server's listeners ignore them; their
    /// draws stay: `nextDouble` for the height, then two `nextGaussian` each), then the thrower, a player, teleported to
    /// the pearl's position (this tick's start: onCollision comes before the move), its fall distance cleared and 5 of
    /// fall damage (`DamageSource.FALL`). `isRiding` is never true (no vehicles are ported).
    fn ender_pearl_land(&mut self, t: &mut ThrownEntity, thrower: Option<u64>) {
        for _ in 0..32 {
            t.random.next_double();
            t.random.next_gaussian();
            t.random.next_gaussian();
        }
        let Some(tid) = thrower else { return };
        let mut p = match self.entity_map.get(&tid) {
            Some(Entity::Player(p)) if !p.base.removed => p.clone(),
            // (a removed body that stays in the map: a dead player waiting to respawn, or one that quit)
            gone => match gone.or_else(|| self.ghosts.get(&tid)) {
                // (`getThrower()` is the player object the pearl was made with, out of the world: `!networkHandler.disconnected &&
                // player.world == world` - the handler moves the player it serves now; the old object is dead or the connection is
                // closed, so its own fall damage changes nothing)
                Some(Entity::Player(g)) => {
                    let (yaw, pitch) = (g.base.yaw, g.living.pitch);
                    let (x, y, z) = (t.base.x, t.base.y, t.base.z);
                    self.entity_notify(EntityEvent::GhostTeleport { ghost: tid, x, y, z, yaw, pitch });
                    return;
                }
                _ => panic!("an ender pearl whose thrower is gone is not ported"),
            },
        };
        // ServerPlayerEntity.teleport(x, y, z) -> networkHandler.teleport(x, y, z, yaw, pitch)
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        Self::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch);
        self.sync_player_pos(tid, (x, y, z));
        self.entity_notify(EntityEvent::Teleport { player: tid, x, y, z, yaw, pitch });
        p.base.fall_distance = 0.0;
        self.player_take_damage(&mut p, super::mining::PlayerDamage::Fall, 5.0);
        self.entity_map.insert(tid, Entity::Player(p));
    }

    /// `DispenseProjectileBehavior.dispenseItem` for snowballs and eggs: the projectile at the dispense position, aimed
    /// along the face (y + 0.1F) with force 1.1 and variation 6, added; one item used.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispense_thrown(&mut self, kind: ThrownKind, x: i32, y: i32, z: i32, item: &mut crate::item::ItemStack, force: f32, variation: f32) {
        let f = ((self.get_block_metadata(x, y, z) & 7) % 6) as usize;
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
        let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
        let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
        // constructed now: its Random takes the next entity seed (World::add_entity counts it)
        let mut t = ThrownEntity::new(kind, px, py, pz, self.entity_randoms);
        t.dispense(DX[f] as f64, (DY[f] as f32 + 0.1f32) as f64, DZ[f] as f64, force, variation);
        self.add_entity(Entity::Thrown(t));
        item.size -= 1;
    }

    /// `ArrowEntity.tick`.
    pub(super) fn arrow_tick(&mut self, a: &mut crate::entity::ArrowEntity) {
        let (lx, lz) = (a.base.x, a.base.z);
        if self.arrow_base_tick(a) {
            // Entity.changeDimension: the arrow as it is now goes over, this object is removed
            self.queue_dimension_change(Entity::Arrow(a.clone()));
            a.base.removed = true;
            return;
        }
        self.portal_resume = false;
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        if a.last_pitch == 0.0 && a.last_yaw == 0.0 {
            let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
            a.last_yaw = a.base.yaw;
            a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
            a.last_pitch = a.pitch;
        }
        let id = self.get_block(a.block_x, a.block_y, a.block_z);
        if id > 0 {
            // updateShape, then getCollisionShape containing the arrow (open box) (`update_shape_at`)
            self.update_shape_at(id, a.block_x, a.block_y, a.block_z);
            if let Some(b) = self.collision_shape(id, a.block_x, a.block_y, a.block_z) {
                // (`var2.contains(getVec3dPool().create(x, y, z))`)
                self.vec3_pool.create_n(1);
                let (x, y, z) = (a.base.x, a.base.y, a.base.z);
                if x > b.min_x && x < b.max_x && y > b.min_y && y < b.max_y && z > b.min_z && z < b.max_z {
                    a.in_ground = true;
                }
            }
        }
        if a.shake > 0 {
            a.shake -= 1;
        }
        if a.in_ground {
            let b = self.get_block(a.block_x, a.block_y, a.block_z);
            let m = self.get_block_metadata(a.block_x, a.block_y, a.block_z);
            if b == a.block && m == a.block_data {
                a.in_block_ticks += 1;
                if a.in_block_ticks == 1200 {
                    a.base.removed = true;
                }
            } else {
                a.in_ground = false;
                a.base.velocity_x *= (a.random.next_float() * 0.2f32) as f64;
                a.base.velocity_y *= (a.random.next_float() * 0.2f32) as f64;
                a.base.velocity_z *= (a.random.next_float() * 0.2f32) as f64;
                a.in_block_ticks = 0;
                a.in_air_ticks = 0;
            }
            return;
        }
        a.in_air_ticks += 1;
        let from = (a.base.x, a.base.y, a.base.z);
        let mut to = (a.base.x + a.base.velocity_x, a.base.y + a.base.velocity_y, a.base.z + a.base.velocity_z);
        // (the two end points, the trace, the two end points again and the block hit's point: vectors from the pool)
        self.vec3_pool.create_n(2);
        let block_hit = self.ray_trace_ext(from, to, true);
        self.vec3_pool.create_n(2 + usize::from(block_hit.is_some()));
        if let Some(h) = &block_hit {
            to = h.point;
        }
        let area = a.base.shape.expanded(a.base.velocity_x, a.base.velocity_y, a.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(a.base.id), &area) {
            // (an ender dragon's part: `EnderDragonPart.hasCollision()` is true, the box is its own)
            let shape = match super::dragon::part_shape(self, id) {
                Some((shape, _)) => shape,
                None => {
                    let e = &self.entity_map[&id];
                    if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks < 5) {
                        continue;
                    }
                    // VOX H3 (F4): a guard's arrow passes through the villagers and golems of its side and the players of its Ledger (nothing without the overhaul)
                    if self.vox.is_some() && self.vox_arrow_passes(a.shooter, id) {
                        continue;
                    }
                    e.base().shape
                }
            };
            let g = 0.3f32 as f64;
            let (clipped, made) = shape.grown(g, g, g).clip_counted(from, to);
            self.vec3_pool.create_n(made);
            if let Some(p) = clipped {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = Some(id);
                    best = d;
                }
            }
        }
        if hit_entity.is_some() {
            self.vec3_pool.create_n(1);
        }
        // a player that cannot be hurt (abilities.invulnerable; a shooter that may not attack it: no teams) is no hit
        // at all - the block hit of that tick is dropped with it
        let mut block_hit = block_hit;
        if let Some(hid) = hit_entity {
            if let Some(Entity::Player(p)) = self.entity_map.get(&hid) {
                // (`this.shooter instanceof PlayerEntity && !shooter.canAttack(target)`: ServerPlayerEntity.canAttack is
                // false without pvp, and the shooter's team decides about its own members)
                let shooter_name = a.shooter.and_then(|s| match self.entity_or_ghost(s) {
                    Some(Entity::Player(sp)) => Some(sp.name.clone()),
                    _ => None,
                });
                if p.abilities.invulnerable || shooter_name.is_some_and(|n| !self.player_can_attack(&n, &p.name)) {
                    hit_entity = None;
                    block_hit = None;
                }
            }
        }
        if let Some(hid) = hit_entity {
            self.projectile_entity_hits += 1;
            let v = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_y * a.base.velocity_y + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            let mut dmg = crate::math_helper::ceil_d(v as f64 * a.damage);
            if a.critical {
                dmg += a.random.next_int_bounded(dmg / 2 + 2);
            }
            if self.arrow_damage_entity(a, hid, dmg as f32) {
                // (stuck arrows, the shooter's thorns check: done) the shooter's hit-a-player packet
                if let (Some(s), Some(Entity::Player(_))) = (a.shooter, self.entity_map.get(&hid)) {
                    if s != hid && matches!(self.entity_or_ghost(s), Some(Entity::Player(_))) {
                        self.entity_notify(EntityEvent::GameEventTo { player: s, event: 6 });
                    }
                }
                // the hit sound, then the arrow is gone
                let pitch = 1.2f32 / (a.random.next_float() * 0.2f32 + 0.9f32);
                let (x, y, z) = (a.base.x, a.base.y - a.base.eye_height as f64, a.base.z);
                self.entity_notify(EntityEvent::Sound { name: "random.bowhit", x, y, z, volume: 1.0f32, pitch, except: None });
                // (an arrow that hit an enderman flies on)
                if !matches!(self.entity_map.get(&hid), Some(Entity::PathMob(m)) if m.kind == MobKind::Enderman) {
                    a.base.removed = true;
                }
            } else {
                // takeDamage of a falling block or a primed TNT is false: the arrow bounces back
                a.base.velocity_x *= -0.1f32 as f64;
                a.base.velocity_y *= -0.1f32 as f64;
                a.base.velocity_z *= -0.1f32 as f64;
                a.base.yaw += 180.0f32;
                a.last_yaw += 180.0f32;
                a.in_air_ticks = 0;
            }
        } else if let Some(h) = block_hit {
            a.block_x = h.x;
            a.block_y = h.y;
            a.block_z = h.z;
            a.block = self.get_block(h.x, h.y, h.z);
            a.block_data = self.get_block_metadata(h.x, h.y, h.z);
            a.base.velocity_x = (h.point.0 - a.base.x) as f32 as f64;
            a.base.velocity_y = (h.point.1 - a.base.y) as f32 as f64;
            a.base.velocity_z = (h.point.2 - a.base.z) as f32 as f64;
            let len = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_y * a.base.velocity_y + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            a.base.x -= a.base.velocity_x / len as f64 * 0.05f32 as f64;
            a.base.y -= a.base.velocity_y / len as f64 * 0.05f32 as f64;
            a.base.z -= a.base.velocity_z / len as f64 * 0.05f32 as f64;
            let pitch = 1.2f32 / (a.random.next_float() * 0.2f32 + 0.9f32);
            let (x, y, z) = (a.base.x, a.base.y - a.base.eye_height as f64, a.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.bowhit", x, y, z, volume: 1.0f32, pitch, except: None });
            a.in_ground = true;
            a.shake = 7;
            a.critical = false;
            if a.block != 0 {
                // Block.onEntityCollision of the block the arrow stuck in
                let (bx, by, bz) = (a.block_x, a.block_y, a.block_z);
                match a.block {
                    id @ (70 | 72 | 147 | 148) => self.plate_entity_collision(id, bx, by, bz),
                    132 => self.tripwire_entity_collision(bx, by, bz),
                    143 => self.button_entity_collision(143, bx, by, bz),
                    // DetectorRailBlock.onEntityCollision
                    28 => {
                        let m = self.get_block_metadata(bx, by, bz);
                        if m & 8 == 0 {
                            self.detector_update_output_state(bx, by, bz, m);
                        }
                    }
                    // CobwebBlock.onEntityCollision: Entity.onCobwebCollision
                    30 => {
                        a.base.in_cobweb = true;
                        a.base.fall_distance = 0.0;
                    }
                    // SoulSandBlock.onEntityCollision (it has a collision box: an arrow sticks in it): the stuck arrow's velocity is cut
                    // before the step at the end of this very tick
                    88 => {
                        a.base.velocity_x *= 0.4;
                        a.base.velocity_z *= 0.4;
                    }
                    // CactusBlock.onEntityCollision: Entity.takeDamage(CACTUS, 1) marks the arrow damaged and refuses (no packet: the tracker
                    // of an arrow sends no velocity updates, so the oracle cannot see it; kept as the vanilla call)
                    81 if !a.base.invulnerable => a.base.damaged = true,
                    _ => {}
                }
                // (left, NP3: 119, the end portal block, has a collision shape (its bounds), so an arrow that flies fast enough to cross
                // its thin box in one tick sticks in it and `EndPortalBlock.onEntityCollision` changes its dimension in the middle of the
                // arrow's tick: the tail of that tick in the destination is NP7's. 90, the nether portal block, has no collision shape:
                // `rayTrace(.., false, true)` skips it, an arrow is never stuck in it (the one it flies through is `check_block_collisions`)
                assert!(a.block != 90, "an arrow stuck in a nether portal block is not ported (the block has no collision shape: unreachable)");
                if a.block == 119 {
                    // EndPortalBlock.onEntityCollision (no vehicle, no rider, a server): `changeDimension(1)` in the middle of the arrow's
                    // tick; the rest of it (the flight step, `checkBlockCollisions`) is run on the removed object in the End
                    // ([`World::arrow_tick_rest`] from [`World::end_portal_tail`]: it is `in_ground`, which a flying arrow is not)
                    self.queue_end_portal_change(Entity::Arrow(a.clone()));
                    a.base.removed = true;
                    return;
                }
                // TntBlock.onEntityCollision: a burning arrow primes it (the shooter, a living entity, is the igniter) and the block goes
                if a.block == 46 && !self.is_multiplayer && (a.base.on_fire_timer > 0 || a.base.fire_flag) {
                    let igniter = a.shooter.filter(|s| matches!(self.entity_map.get(s), Some(Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_))));
                    self.light_tnt_block_by(a.block_x, a.block_y, a.block_z, igniter);
                }
            }
        }
        self.arrow_tick_rest(a, lx, lz);
    }

    /// The end of `ArrowEntity.tick` for an arrow in flight (or one that has just stuck): the crit trail, the step, the angles, the drag,
    /// `setPosition` and `checkBlockCollisions`. It also runs on the removed old arrow in the destination of an end portal it stuck in.
    pub(super) fn arrow_tick_rest(&mut self, a: &mut crate::entity::ArrowEntity, lx: f64, lz: f64) {
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        // (the server's `spawnParticle` is a no-op: a game that shows this world - the sandbox - takes the arrow's trail from here)
        if a.critical && self.log_client_particles {
            for i in 0..4 {
                let k = i as f64;
                self.client_particles.push(super::client_ticks::ClientParticle {
                    name: "crit".into(),
                    pos: (a.base.x + a.base.velocity_x * k / 4.0, a.base.y + a.base.velocity_y * k / 4.0, a.base.z + a.base.velocity_z * k / 4.0),
                    vel: (-a.base.velocity_x, -a.base.velocity_y + 0.2, -a.base.velocity_z),
                });
            }
        }
        a.base.x += a.base.velocity_x;
        a.base.y += a.base.velocity_y;
        a.base.z += a.base.velocity_z;
        let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
        a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
        a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        while a.pitch - a.last_pitch < -180.0f32 {
            a.last_pitch -= 360.0f32;
        }
        while a.pitch - a.last_pitch >= 180.0f32 {
            a.last_pitch += 360.0f32;
        }
        while a.base.yaw - a.last_yaw < -180.0f32 {
            a.last_yaw -= 360.0f32;
        }
        while a.base.yaw - a.last_yaw >= 180.0f32 {
            a.last_yaw += 360.0f32;
        }
        a.pitch = a.last_pitch + (a.pitch - a.last_pitch) * 0.2f32;
        a.base.yaw = a.last_yaw + (a.base.yaw - a.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if a.in_water {
            if self.log_client_particles {
                for _ in 0..4 {
                    let q = 0.25f32 as f64;
                    self.client_particles.push(super::client_ticks::ClientParticle {
                        name: "bubble".into(),
                        pos: (a.base.x - a.base.velocity_x * q, a.base.y - a.base.velocity_y * q, a.base.z - a.base.velocity_z * q),
                        vel: (a.base.velocity_x, a.base.velocity_y, a.base.velocity_z),
                    });
                }
            }
            drag = 0.8f32;
        }
        a.base.velocity_x *= drag as f64;
        a.base.velocity_y *= drag as f64;
        a.base.velocity_z *= drag as f64;
        a.base.velocity_y -= 0.05f32 as f64;
        let (x, y, z) = (a.base.x, a.base.y, a.base.z);
        a.base.set_position(x, y, z);
        let mut damage = Vec::new();
        self.check_block_collisions(&mut a.base, &mut damage); // damage does nothing to an arrow
        for op in damage {
            match op {
                // PortalBlock.onEntityCollision: Entity.onPortalCollision
                crate::entity::HazardOp::Portal => a.base.on_portal_block_collision(lx, lz),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1) (the last thing the arrow's tick does)
                    self.queue_end_portal_change(Entity::Arrow(a.clone()));
                    a.base.removed = true;
                    return;
                }
                _ => {}
            }
        }
    }

    /// `Entity.baseTick` for an arrow (as for throwables).
    pub(super) fn arrow_base_tick(&mut self, a: &mut crate::entity::ArrowEntity) -> bool {
        let mut t = ThrownEntity::new(ThrownKind::Snowball, 0.0, 0.0, 0.0, 0);
        std::mem::swap(&mut t.base, &mut a.base);
        std::mem::swap(&mut t.random, &mut a.random);
        t.in_water = a.in_water;
        t.pitch = a.pitch;
        let change = self.thrown_base_tick(&mut t);
        std::mem::swap(&mut t.base, &mut a.base);
        std::mem::swap(&mut t.random, &mut a.random);
        a.in_water = t.in_water;
        a.last_pitch = t.last_pitch;
        a.last_yaw = t.last_yaw;
        change
    }

    /// `ArrowEntity` hitting entity `hid`: `target.takeDamage(DamageSource.arrow(arrow, shooter), amount)` and, when it
    /// took the damage, the stuck-arrow count of a living target (punch, the shooter's thorns check and the
    /// hit-a-player packet do nothing here). False for a falling block or a primed TNT (their `takeDamage` is false).
    /// The source's attacker is the shooter: a player target takes it as `PlayerDamage::Arrow` (not scaled with the
    /// difficulty - the source entity is the arrow - , knocked back away from the shooter).
    fn arrow_damage_entity(&mut self, a: &crate::entity::ArrowEntity, hid: u64, amount: f32) -> bool {
        // `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)`: always true; only a player's arrow
        // (the source's attacker is a player) goes on to hurt the dragon. The part is no `LivingEntity`: no stuck arrow.
        if let Some((did, part)) = super::dragon::dragon_part_of(hid) {
            // `if (isOnFire() && !(entity instanceof EndermanEntity)) entity.setOnFireFor(5)`: the part burns (the dragon ticks it)
            if a.base.on_fire_timer > 0 || a.base.fire_flag {
                self.entity_set_on_fire_for(hid, 5);
            }
            let source = match self.arrow_attacker(a) {
                at if at.player => super::dragon::DragonDamage::Player(at),
                _ => super::dragon::DragonDamage::Other,
            };
            return self.dragon_part_take_damage(did, part, source, amount);
        }
        // (a player stays in the map while it is hurt - its death drops items, which the tracker places by the players'
        // positions - and the hurt copy replaces it)
        let hit_player = matches!(self.entity_map.get(&hid), Some(Entity::Player(_) | Entity::Minecart(_) | Entity::Boat(_)));
        let Some(mut t) = (if hit_player { self.entity_map.get(&hid).cloned() } else { self.entity_map.remove(&hid) }) else { return false };
        // `if (this.isOnFire() && !(entity instanceof EndermanEntity)) entity.setOnFireFor(5)`, before the damage
        // (`isOnFire`: the arrow is never fire-immune; the synced flag follows the timer)
        if (a.base.on_fire_timer > 0 || a.base.fire_flag) && !matches!(&t, Entity::PathMob(m) if m.kind == crate::entity::MobKind::Enderman) {
            Self::entity_set_on_fire_for_ent(&mut t, 5);
        }
        // (an arrow that hits its own shooter - a bounce off something it hit first - finds him taken out of the map: he is `t`)
        let own = if a.shooter == Some(hid) {
            match &t {
                Entity::PathMob(m) => Some(Attacker { id: hid, x: m.base.x, y: m.base.y, z: m.base.z, player: false, living: true, looting: 0 }),
                Entity::Bat(b) => Some(Attacker { id: hid, x: b.base.x, y: b.base.y, z: b.base.z, player: false, living: true, looting: 0 }),
                _ => None,
            }
        } else {
            None
        };
        let attacker = |w: &World| own.unwrap_or_else(|| w.arrow_attacker(a));
        let took = match &mut t {
            Entity::Player(p) => {
                let at = attacker(self);
                let took = self.player_take_damage(p, super::mining::PlayerDamage::Arrow { shooter: at.id, x: at.x, z: at.z, player: at.player, living: at.living }, amount);
                if took {
                    p.living.stuck_arrows = ((p.living.stuck_arrows + 1) as i8) as i32;
                    Self::arrow_punch(a, &mut p.base);
                    // ArrowEntity: ThornsEnchantment.applyDamageWildcard(shooter, target, the arrow's Random) after a hit
                    let (damage, worn) = self.arrow_thorns(a, p.base.id, (p.base.x, p.base.y, p.base.z), true, &p.inventory.armor, "");
                    // (a player hit by its own arrow: the thorns hurt the victim itself, which is `p`)
                    if let (Some(d), true) = (damage, a.shooter == Some(p.base.id)) {
                        let src = super::mining::PlayerDamage::Thorns { id: p.base.id, x: p.base.x, z: p.base.z, player: true };
                        self.player_take_damage(p, src, d as f32);
                        self.living_sound(&p.base, "damage.thorns", 0.5f32, 1.0f32);
                    }
                    self.thorns_wear(p, worn, damage.is_some());
                }
                took
            }
            Entity::PathMob(m) => {
                // every kind's own takeDamage (monsters, the pigman's anger, the enderman's teleport, animals) with the shooter as attacker
                let at = attacker(self);
                m.living.damage_flags = crate::entity::DamageFlags::ARROW;
                let took = self.pathmob_take_damage_src(m, Some(at), amount, false);
                if took {
                    m.living.stuck_arrows = ((m.living.stuck_arrows + 1) as i8) as i32;
                    Self::arrow_punch(a, &mut m.base);
                    let (damage, worn) = self.arrow_thorns(a, m.base.id, (m.base.x, m.base.y, m.base.z), false, &m.living.equipment, super::hazards::path_mob_name(m));
                    // (a mob hit by its own arrow: the thorns hurt the victim itself, which is `m`)
                    if let (Some(d), true) = (damage, a.shooter == Some(m.base.id)) {
                        let atk = Attacker { id: m.base.id, x: m.base.x, y: m.base.y, z: m.base.z, player: false, living: true, looting: 0 };
                        self.pathmob_take_damage_src(m, Some(atk), d as f32, false);
                        self.living_sound(&m.base, "damage.thorns", 0.5f32, 1.0f32);
                    }
                    self.thorns_wear_mob(&m.base, &mut m.living, worn, damage.is_some());
                }
                took
            }
            Entity::Bat(b) => {
                let at = attacker(self);
                b.living.damage_flags = crate::entity::DamageFlags::ARROW;
                let took = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), Some(at));
                if took {
                    b.living.stuck_arrows = ((b.living.stuck_arrows + 1) as i8) as i32;
                    Self::arrow_punch(a, &mut b.base);
                    let (damage, worn) = self.arrow_thorns(a, b.base.id, (b.base.x, b.base.y, b.base.z), false, &b.living.equipment, super::hazards::bat_name(b));
                    self.thorns_wear_mob(&b.base, &mut b.living, worn, damage.is_some());
                }
                took
            }
            // Entity.takeDamage: `markDamaged` (a velocity packet follows) unless invulnerable; it never takes the hit
            Entity::FallingBlock(_) | Entity::PrimedTnt(_) => {
                let b = t.base_mut();
                if !b.invulnerable {
                    b.damaged = true;
                }
                false
            }
            // MinecartEntity / BoatEntity.takeDamage(arrow source, amount): the shooter's creative mode would break it at once
            // (the attacker is the shooter: a creative player breaks it at once, without a drop for a boat or a minecart that
            // has a name; the shooter is in the map, a copy of it is the attacker and is put back)
            Entity::Minecart(m) => match a.shooter.and_then(|s| match self.entity_map.get(&s) {
                Some(Entity::Player(p)) => Some((s, (**p).clone())),
                _ => None,
            }) {
                Some((sid, mut sp)) => {
                    let took = self.minecart_take_damage(m, amount, Some(&mut sp));
                    self.entity_map.insert(sid, Entity::Player(Box::new(sp)));
                    took
                }
                None => self.minecart_take_damage(m, amount, None),
            },
            Entity::Boat(b) => match a.shooter.and_then(|s| match self.entity_map.get(&s) {
                Some(Entity::Player(p)) => Some((s, (**p).clone())),
                _ => None,
            }) {
                Some((sid, mut sp)) => {
                    let took = self.boat_take_damage(b, amount, Some(&mut sp));
                    self.entity_map.insert(sid, Entity::Player(Box::new(sp)));
                    took
                }
                None => self.boat_take_damage(b, amount, None),
            },
            // DecorationEntity.takeDamage(arrow source): the shooter is the attacker (a player's creative mode drops nothing)
            Entity::Hanging(h) => {
                let creative = a.shooter.and_then(|s| match self.entity_map.get(&s) {
                    Some(Entity::Player(p)) => Some(p.abilities.creative_mode),
                    _ => None,
                });
                self.hanging_take_damage(h, creative)
            }
            // EnderCrystalEntity.takeDamage(arrow source, amount): any damage makes it explode (the fire the arrow set on it stays on
            // the crystal, `removed` now)
            Entity::Crystal(_) => {
                self.entity_map.insert(hid, t);
                return self.crystal_take_damage(hid);
            }
            // ProjectileEntity.takeDamage(DamageSource.arrow(arrow, shooter), amount) of a ghast's fireball: marked damaged; the
            // shooter deflects it along its look vector and becomes its shooter. A dispenser's arrow is its own attacker (no
            // look vector, no living entity): the fireball is only marked damaged.
            Entity::Fireball(f) => {
                let at = attacker(self);
                if at.living {
                    let look = self.attacker_look_vector(at.id);
                    let nid = self.entity_network_id(at.id);
                    Self::fireball_take_damage(f, Some((at.id, look)), nid)
                } else {
                    Self::fireball_take_damage_by_projectile(f)
                }
            }
            _ => unreachable!("an entity without collision"),
        };
        self.entity_map.insert(hid, t);
        took
    }

    /// `source.getAttacker()` of `DamageSource.arrow(arrow, shooter)`: the shooter (a player or a mob; a shooter that left the world
    /// is still the arrow's object, at the place it was removed from), and the arrow itself when it has none
    /// (`DamageSource.arrow(this, this)`: a dispenser's arrow; not a living entity, so `setAttacker` does not run for it).
    pub(super) fn arrow_attacker(&self, a: &crate::entity::ArrowEntity) -> Attacker {
        let Some(sid) = a.shooter else {
            return Attacker { id: a.base.id, x: a.base.x, y: a.base.y, z: a.base.z, player: false, living: false, looting: 0 };
        };
        match self.entity_map.get(&sid) {
            Some(Entity::Player(sp)) => Attacker { id: sid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: super::monsters::ench_level(sp.inventory.items[sp.held_idx()].as_ref(), 21) },
            Some(Entity::PathMob(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
            // (NP3, D: an arrow's shooter is a player, a skeleton or nobody: bats, withers and the rest do not shoot arrows)
            Some(_) => panic!("an arrow whose shooter is neither a player nor a mob is not ported"),
            None => match self.removed_positions.get(&sid) {
                Some(p) => Attacker { id: sid, x: p.0, y: p.1, z: p.2, player: self.player_names.contains_key(&sid), living: true, looting: 0 },
                None => panic!("an arrow whose shooter (entity {sid}) is gone, with no position known, is not ported"),
            },
        }
    }

    /// `if (punchLevel > 0) { f = sqrt(vx * vx + vz * vz); if (f > 0) victim.addVelocity(vx * punch * 0.6F / f, 0.1, vz * punch * 0.6F / f) }`
    /// for a living entity the arrow hurt.
    fn arrow_punch(a: &crate::entity::ArrowEntity, victim: &mut EntityBase) {
        if a.punch_level > 0 {
            let f = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            if f > 0.0f32 {
                let pl = a.punch_level as f64;
                victim.velocity_x += a.base.velocity_x * pl * 0.6f32 as f64 / f as f64;
                victim.velocity_y += 0.1;
                victim.velocity_z += a.base.velocity_z * pl * 0.6f32 as f64 / f as f64;
                victim.velocity_dirty = true;
            }
        }
    }

    /// `ThornsEnchantment.applyDamageWildcard(shooter, victim, arrow.random)` after an arrow hurt a living entity (D197): the roll
    /// on the arrow's Random, then the shooter (a player or a mob) takes the thorns damage - a source whose attacker is the
    /// victim - and plays the sound. Returns the damage and the index of the piece that wears (the caller wears it on its victim).
    fn arrow_thorns(&mut self, a: &crate::entity::ArrowEntity, victim: u64, at: (f64, f64, f64), victim_is_player: bool, equipment: &[Option<crate::item::ItemStack>], victim_name: &'static str) -> (Option<i32>, Option<usize>) {
        let Some(sid) = a.shooter else { return (None, None) };
        let (damage, worn) = self.thorns_roll(equipment, &a.random);
        let Some(d) = damage else { return (None, worn) };
        if sid == victim {
            // the victim is its own shooter: the caller hurts it (it is out of the map, or a copy of it)
            return (damage, worn);
        }
        match self.entity_map.get(&sid) {
            Some(Entity::Player(sp)) => {
                let mut sp = sp.clone();
                let src = super::mining::PlayerDamage::Thorns { id: victim, x: at.0, z: at.2, player: victim_is_player };
                // (a mob victim is out of the entity map while it is hurt: the damage record names it)
                if !victim_is_player {
                    self.acting_names.push((victim, victim_name));
                }
                self.player_take_damage(&mut sp, src, d as f32);
                if !victim_is_player {
                    self.acting_names.pop();
                }
                self.living_sound(&sp.base, "damage.thorns", 0.5f32, 1.0f32);
                self.entity_map.insert(sid, Entity::Player(sp));
            }
            Some(Entity::PathMob(_)) => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&sid) else { unreachable!() };
                let atk = Attacker { id: victim, x: at.0, y: at.1, z: at.2, player: victim_is_player, living: true, looting: 0 };
                self.pathmob_take_damage_src(&mut m, Some(atk), d as f32, false);
                self.living_sound(&m.base, "damage.thorns", 0.5f32, 1.0f32);
                self.entity_map.insert(sid, Entity::PathMob(m));
            }
            // (no shooter of another kind exists: a skeleton or a player shoots.) A shooter that left the world meanwhile - a despawned
            // skeleton - is still the arrow's object: it takes the damage as a removed object (its hurt sound, its Random,
            // `Math.random()`), and `ghosts` keeps its last state
            None => match self.ghosts.get(&sid) {
                Some(Entity::PathMob(g)) => {
                    let mut m = g.clone();
                    let atk = Attacker { id: victim, x: at.0, y: at.1, z: at.2, player: victim_is_player, living: true, looting: 0 };
                    self.pathmob_take_damage_src(&mut m, Some(atk), d as f32, false);
                    self.living_sound(&m.base, "damage.thorns", 0.5f32, 1.0f32);
                    self.ghosts.insert(sid, Entity::PathMob(m));
                }
                // (a player object that left the world - dead and respawned, or gone: `ServerPlayerEntity.takeDamage` on it, then the sound)
                Some(Entity::Player(g)) => {
                    let mut sp = g.clone();
                    let src = super::mining::PlayerDamage::Thorns { id: victim, x: at.0, z: at.2, player: victim_is_player };
                    if !victim_is_player {
                        self.acting_names.push((victim, victim_name));
                    }
                    self.player_take_damage(&mut sp, src, d as f32);
                    if !victim_is_player {
                        self.acting_names.pop();
                    }
                    self.living_sound(&sp.base, "damage.thorns", 0.5f32, 1.0f32);
                    self.ghosts.insert(sid, Entity::Player(sp));
                }
                _ => panic!("thorns damage to an arrow's shooter that left the world and is neither a player nor a mob is not ported"),
            },
            Some(_) => panic!("thorns damage to an arrow's shooter that is neither a player nor a mob is not ported"),
        }
        (damage, worn)
    }

    /// `ArrowEntity.onPlayerCollision(player)`: a stuck arrow that stopped shaking is taken into the inventory (pickup 1;
    /// creative players take pickup 2 without an item): the pop sound, `sendPickup`, removed.
    pub(super) fn arrow_on_player_collision(&mut self, id: u64, p: &mut PlayerEntity) {
        let creative = p.abilities.creative_mode;
        let Some(Entity::Arrow(a)) = self.entity_map.get_mut(&id) else { return };
        if !(a.in_ground && a.shake <= 0) {
            return;
        }
        let mut take = a.pickup == 1 || a.pickup == 2 && creative;
        if a.pickup == 1 {
            let mut st = ItemStack::new(262, 1, 0);
            if !p.inventory.add_item(&mut st, creative) {
                take = false;
            }
        }
        if take {
            let pitch = ((a.random.next_float() - a.random.next_float()) * 0.7f32 + 1.0f32) * 2.0f32;
            let (x, y, z, nid) = (a.base.x, a.base.y - a.base.eye_height as f64, a.base.z, a.base.network_id);
            self.entity_notify(EntityEvent::Sound { name: "random.pop", x, y, z, volume: 0.2f32, pitch, except: None });
            // sendPickup (the arrow is not removed yet); the menu listener sees the inventory as it is now
            self.entity_notify(EntityEvent::Pickup { item: nid, player: p.base.id, count: 1 });
            self.pickup_snapshots.push(Box::new(p.clone()));
            if let Some(Entity::Arrow(a)) = self.entity_map.get_mut(&id) {
                a.base.removed = true;
            }
        }
    }

    /// `new ArrowEntity(world, shooter, speed)` for a player: at its eyes (`getEyeHeight()` 1.62 on the server) moved 0.16
    /// aside and 0.1 down, along its yaw / pitch, pickup 1; the entity's Random takes the next seed and `dispense` draws
    /// the spread (variation 1).
    pub fn new_shot_arrow(&mut self, shooter: &PlayerEntity, speed: f32) -> crate::entity::ArrowEntity {
        let mut a = crate::entity::ArrowEntity::new(0.0, 0.0, 0.0, self.entity_randoms);
        a.shooter = Some(shooter.base.id);
        a.shooter_network_id = shooter.base.network_id;
        a.pickup = 1;
        let (yaw, pitch) = (shooter.base.yaw, shooter.living.pitch);
        a.base.yaw = yaw;
        a.pitch = pitch;
        let pi = std::f32::consts::PI;
        let x = shooter.base.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        let y = shooter.base.y - shooter.base.eye_height as f64 + 1.62f32 as f64 - 0.1f32 as f64;
        let z = shooter.base.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        a.base.set_position(x, y, z);
        a.base.eye_height = 0.0;
        let vx = -crate::math_helper::sin(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi);
        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi);
        let vy = -crate::math_helper::sin(pitch / 180.0f32 * pi);
        a.dispense(vx as f64, vy as f64, vz as f64, speed * 1.5f32, 1.0f32);
        // bp_arrow_momentum (bp_ext::arrow): after the spread, the shooter's own movement (nothing with the switch off)
        if self.backports.is(mc_backports::Feature::ArrowMomentum) {
            let (mx, my, mz) = crate::bp_ext::arrow::momentum(
                self.backports,
                (shooter.base.prev_x, shooter.base.prev_y, shooter.base.prev_z),
                (shooter.base.x, shooter.base.y, shooter.base.z),
                shooter.base.on_ground,
            );
            a.base.velocity_x += mx;
            a.base.velocity_y += my;
            a.base.velocity_z += mz;
        }
        a
    }

    /// `new ArrowEntity(world, shooter, target, speed, divergence)` (a mob's shot): the arrow keeps the entity default
    /// size (0.6 x 1.8: this constructor never calls `setSize`), starts 0.1 below the shooter's eyes, one block towards
    /// the target (`setPositionAndAngles` with the angles to it), aimed at a third of the target's height above its box
    /// bottom plus 0.2 per block of distance; `dispense` draws the spread from the arrow's own Random. Less than 1e-7
    /// away horizontally it is left where it is.
    /// VOX H3 (F1): the arrow of a guard: aimed like the skeleton's (launch speed 1.6) with its own spread and a fixed damage; the bow's sound; not picked up.
    pub(super) fn vox_guard_arrow(&mut self, e: &EntityBase, l: &mut LivingBase, target: u64, damage: f64, spread: f32) {
        let eye = l.eye_height(e);
        let mut a = self.new_aimed_arrow(e, eye, target, 1.6f32, spread, None);
        a.damage = damage;
        a.pickup = 0;
        let pitch = 1.0f32 / (l.random.next_float() * 0.4f32 + 0.8f32);
        // (VOX-SND: a guard's bow is the Guards slider's)
        self.living_sound(e, crate::villager_sound::tagged(crate::villager_sound::Kind::Guards, "random.bow"), 1.0f32, pitch);
        self.add_entity(Entity::Arrow(a));
    }

    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn new_aimed_arrow(&mut self, shooter: &EntityBase, eye: f32, target: u64, speed: f32, divergence: f32, dmd_aim: Option<&crate::dmd_ext::aim::DmdAim>) -> crate::entity::ArrowEntity {
        let mut a = crate::entity::ArrowEntity::new_unsized(self.entity_randoms);
        a.shooter = Some(shooter.id);
        a.shooter_network_id = shooter.network_id;
        let (mut tx, _, mut tz, _, tmin_y, _) = self.target_body(target).expect("a living target");
        let th = self.entity_or_ghost(target).expect("a living target").base().height;
        a.base.y = shooter.y + eye as f64 - 0.1f32 as f64;
        // Dynamic Mob Difficulty (an extension): the improved aim leads a moving target and takes the gravity from the flight;
        // `None` (the extension off, not unlocked, or out of reach) leaves every number below as vanilla's
        let improved = dmd_aim.and_then(|aim| crate::dmd_ext::aim::solve(aim, (shooter.x, shooter.z), a.base.y, (tx, tz), tmin_y + (th / 3.0f32) as f64));
        if let Some(s) = &improved {
            tx = s.x;
            tz = s.z;
        }
        let dx = tx - shooter.x;
        let dy = tmin_y + (th / 3.0f32) as f64 - a.base.y;
        let dz = tz - shooter.z;
        let dist = crate::math_helper::sqrt_d(dx * dx + dz * dz) as f64;
        if !(dist < 1.0E-7) {
            let pi_f = (std::f64::consts::PI as f32) as f64;
            let yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / pi_f) as f32 - 90.0f32;
            let pitch = (-(mc_jvm::strict_trig::atan2(dy, dist) * 180.0 / pi_f)) as f32;
            let (ox, oz) = (dx / dist, dz / dist);
            // setPositionAndAngles (the eye height is 0)
            let y = a.base.y;
            a.base.yaw = yaw;
            a.pitch = pitch;
            a.base.set_position(shooter.x + ox, y, shooter.z + oz);
            a.base.eye_height = 0.0;
            if let Some(s) = &improved {
                a.dispense(dx, dist * s.tan_pitch, dz, speed, divergence);
                return a;
            }
            let lead = dist as f32 * 0.2f32;
            a.dispense(dx, dy + lead as f64, dz, speed, divergence);
        }
        a
    }

    /// `SkeletonEntity.doRangedAttack(target, range)`: the aimed arrow (speed 1.6, divergence `14 - difficulty * 4`),
    /// its damage `range * 2 + (nextGaussian() * 0.25 + difficulty * 0.11F)` from the skeleton's Random (no power or
    /// punch enchantment on the bow; no flame, not a wither skeleton: not burning), the bow sound with the pitch from
    /// the skeleton's Random, the arrow added.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn skeleton_ranged_attack(&mut self, e: &EntityBase, l: &mut LivingBase, target: u64, range: f32, dmd_arrow_bonus: Option<f64>, dmd_burst: Option<(f64, f64)>, dmd_aim: Option<(crate::dmd_ext::aim::DmdAim, f64)>, dmd_speed: f64) {
        let eye = l.eye_height(e);
        let mut divergence = (14 - self.difficulty * 4) as f32;
        // Dynamic Mob Difficulty: a follow-up arrow of a burst is less accurate; a scale of 1.0 is skipped, not multiplied
        if let Some((scale, _)) = dmd_burst.filter(|b| b.0 != 1.0) {
            divergence = (divergence as f64 * scale) as f32;
        }
        // Dynamic Mob Difficulty: the improved aim also shrinks the spread (scale 1.0 is skipped, not multiplied)
        if let Some((_, scale)) = dmd_aim.filter(|a| a.1 != 1.0) {
            divergence = (divergence as f64 * scale) as f32;
        }
        // Dynamic Mob Difficulty: the launch speed grows with the target's level (`arrow-speed.*`); a factor of 1.0 is skipped, not multiplied
        let launch = if dmd_speed != 1.0 { (1.6f32 as f64 * dmd_speed) as f32 } else { 1.6f32 };
        let mut a = self.new_aimed_arrow(e, eye, target, launch, divergence, dmd_aim.as_ref().map(|a| &a.0));
        // EnchantmentHelper.getLevel of power, punch (no arrow field for it yet) and flame on the stack in the hand (a tag with
        // no enchantments, a custom name, changes nothing)
        let held = l.equipment[0].as_ref();
        let power = super::monsters::ench_level(held, 48);
        let punch = super::monsters::ench_level(held, 49);
        let flame = super::monsters::ench_level(held, 50);
        let g = l.random.next_gaussian();
        a.damage = (range * 2.0f32) as f64 + (g * 0.25 + (self.difficulty as f32 * 0.11f32) as f64);
        if power > 0 {
            // setDamage(getDamage() + power * 0.5 + 0.5): left to right
            a.damage = a.damage + power as f64 * 0.5 + 0.5;
        }
        // Dynamic Mob Difficulty (an extension): the arrow carries the target's damage bonus; skipped, not multiplied by 1.0, when off
        if let Some(bonus) = dmd_arrow_bonus {
            a.damage *= 1.0 + bonus;
        }
        if let Some((_, scale)) = dmd_burst.filter(|b| b.1 != 1.0) {
            a.damage *= scale;
        }
        if punch > 0 {
            a.punch_level = punch;
        }
        // (`|| getType() == 1`: a wither skeleton fights with a sword and never shoots)
        if flame > 0 {
            Self::arrow_set_on_fire_for(&mut a, 100);
        }
        let pitch = 1.0f32 / (l.random.next_float() * 0.4f32 + 0.8f32);
        self.living_sound(e, "random.bow", 1.0f32, pitch);
        self.add_entity(Entity::Arrow(a));
    }

    /// `BowItem.startUsing`: `setItemInUse(stack, 72000)` for a creative player or one that carries an arrow. True if the
    /// player is using an item afterwards (`hasItemInUse`).
    pub fn player_start_bow(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        if (p.abilities.creative_mode || p.inventory.items.iter().any(|s| s.as_ref().is_some_and(|s| s.id == 262))) && p.item_in_use != Some(sel) {
            p.item_in_use = Some(sel);
            p.item_use_timer = 72000;
            p.base.using_item = true;
        }
        p.item_in_use.is_some()
    }

    /// `PlayerEntity.stopUsingItem`: the item in use is released (`stopUsing`: a bow shoots), then `clearItemInUse`.
    pub fn player_stop_using_item(&mut self, p: &mut PlayerEntity) {
        if let Some(slot) = p.item_in_use {
            let id = p.inventory.items[slot].as_ref().map(|s| s.id);
            match id {
                Some(261) => self.bow_stop_using(p, slot, p.item_use_timer),
                Some(_) => {} // Item.stopUsing does nothing (food)
                // (the original releases the stack object it started to use, wherever it went; the port finds the stack by its slot, and a slot
                // that was emptied since - a creative click, a drop - releases nothing)
                None => {}
            }
        }
        Self::player_clear_item_in_use(p);
    }

    /// `arrow.setOnFireFor(seconds)`: the timer rises to `seconds * 20` (an arrow wears no armour).
    fn arrow_set_on_fire_for(a: &mut crate::entity::ArrowEntity, seconds: i32) {
        let ticks = seconds * 20;
        if a.base.on_fire_timer < ticks {
            a.base.on_fire_timer = ticks;
        }
    }

    /// `BowItem.stopUsing(stack, world, player, remainingUseTime)`.
    fn bow_stop_using(&mut self, p: &mut PlayerEntity, slot: usize, remaining: i32) {
        // `creativeMode || EnchantmentHelper.getLevel(INFINITY, stack) > 0`
        let held = p.inventory.items[slot].clone();
        let creative = p.abilities.creative_mode;
        let free = creative || super::monsters::ench_level(held.as_ref(), 51) > 0;
        if !(free || p.inventory.items.iter().any(|s| s.as_ref().is_some_and(|s| s.id == 262))) {
            return;
        }
        let used = 72000 - remaining;
        let f = used as f32 / 20.0f32;
        let mut power = (f * f + f * 2.0f32) / 3.0f32;
        if (power as f64) < 0.1 {
            return;
        }
        if power > 1.0f32 {
            power = 1.0f32;
        }
        // (the client's own copy of the player releases the bow too, `stopUsingHand`: the arrow is made and then not added
        // (`if (!world.isMultiplayer) world.addEntity`), its sound is the silent `playSound(player, ...)`; the wear and the arrow taken
        // from the inventory are real, and a bow that breaks is the local player's `random.break`)
        let client = self.is_multiplayer;
        let mut arrow = (!client).then(|| self.new_shot_arrow(p, power * 2.0f32));
        if let Some(arrow) = arrow.as_mut() {
            if power == 1.0f32 {
                arrow.critical = true;
            }
            // power (damage + level * 0.5 + 0.5, left to right), punch, flame (on fire for 100 seconds)
            let power_level = super::monsters::ench_level(held.as_ref(), 48);
            if power_level > 0 {
                arrow.damage = arrow.damage + power_level as f64 * 0.5 + 0.5;
            }
            let punch = super::monsters::ench_level(held.as_ref(), 49);
            if punch > 0 {
                arrow.punch_level = punch;
            }
            if super::monsters::ench_level(held.as_ref(), 50) > 0 {
                Self::arrow_set_on_fire_for(arrow, 100);
            }
        }
        // the bow's wear, the shot's sound (to everyone, from the static Item.random)
        if self.take_damage_and_break(p, slot, 1) && !client {
            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + 261, amount: 1 });
        }
        let draw = if client {
            self.item_random.as_ref().map(|r| r.next_float())
        } else {
            Some(self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned").next_float())
        };
        if let (Some(draw), false) = (draw, client) {
            let pitch = 1.0f32 / (draw * 0.4f32 + 1.2f32) + power * 0.5f32;
            let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.bow", x, y, z, volume: 1.0f32, pitch, except: None });
        }
        if free {
            if let Some(arrow) = arrow.as_mut() {
                arrow.pickup = 2;
            }
        } else if let Some(i) = p.inventory.items.iter().position(|s| s.as_ref().is_some_and(|s| s.id == 262)) {
            let st = p.inventory.items[i].as_mut().unwrap();
            st.size -= 1;
            if st.size <= 0 {
                p.inventory.items[i] = None;
            }
        }
        if let Some(arrow) = arrow {
            self.add_entity(Entity::Arrow(arrow));
        }
    }

    /// `PlayerEntity.stopUsingItem` on the client's own copy of the player (`ClientPlayerInteractionManager.stopUsingHand` sends the packet and
    /// then runs it): a released bow wears and takes an arrow (see `bow_stop_using`); food does nothing.
    pub fn player_client_stop_using_item(&mut self, p: &mut PlayerEntity) {
        assert!(self.is_multiplayer, "a client's stopUsingItem is for a client world");
        // (the stack in use is the one in the slot the client set it from; one the server has since changed is not the bow of the draw)
        if let Some(slot) = p.item_in_use {
            if p.inventory.items.get(slot).and_then(|s| s.as_ref()).is_some_and(|s| s.id == 261) {
                self.bow_stop_using(p, slot, p.item_use_timer);
            }
        }
        Self::player_clear_item_in_use(p);
    }

    /// The arrow dispense behaviour: an arrow (pickup 1) at the dispense position, aimed as the throwables.
    pub(super) fn dispense_arrow(&mut self, x: i32, y: i32, z: i32, item: &mut crate::item::ItemStack) {
        let f = ((self.get_block_metadata(x, y, z) & 7) % 6) as usize;
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
        let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
        let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
        let mut a = crate::entity::ArrowEntity::new(px, py, pz, self.entity_randoms);
        a.pickup = 1;
        a.dispense(DX[f] as f64, (DY[f] as f32 + 0.1f32) as f64, DZ[f] as f64, 1.1f32, 6.0f32);
        self.add_entity(Entity::Arrow(a));
        item.size -= 1;
    }
}
