//! The survival hazards of a player (D128): `Entity.baseTick` / `LivingEntity.baseTick` for a player (burning, lava, the
//! void, suffocation, drowning), the hazards met while moving (cactus, fire), a fall, and the `DamageTracker` whose
//! records make the death message (`CombatTracker`: the `death.fell.*` variants).
//!
//! A mob takes these through `living_take_damage`; a player must go through `player_take_damage` (the statistic, the
//! spawn protection, the tracker, the death message), so the player has its own copies of the base tick and of the fall.

use super::*;
use crate::entity::{DamageRecord, Entity, HazardOp, MobKind, PlayerEntity};
use crate::math_helper::{ceil_f, floor_d};
use mining::PlayerDamage;

/// `Entity.getDisplayName()` of a mob kind (`entity.<key>.name`, translated by the server's English language file).
pub fn mob_name(k: MobKind) -> &'static str {
    match k {
        MobKind::Chicken => "Chicken",
        MobKind::Pig => "Pig",
        MobKind::Cow => "Cow",
        MobKind::Sheep => "Sheep",
        MobKind::Zombie => "Zombie",
        MobKind::ZombiePigman => "Zombie Pigman",
        MobKind::Skeleton => "Skeleton",
        MobKind::Creeper => "Creeper",
        MobKind::Spider => "Spider",
        MobKind::CaveSpider => "Cave Spider",
        MobKind::Silverfish => "Silverfish",
        MobKind::Witch => "Witch",
        MobKind::Ocelot => "Ocelot",
        MobKind::Squid => "Squid",
        MobKind::Slime => "Slime",
        MobKind::MagmaCube => "Magma Cube",
        MobKind::Enderman => "Enderman",
        MobKind::Ghast => "Ghast",
        MobKind::Blaze => "Blaze",
        MobKind::EnderDragon => "Ender Dragon",
        MobKind::MushroomCow => "Mooshroom",
        MobKind::Wolf => "Wolf",
        MobKind::Horse => "Horse",
        MobKind::Villager => "Villager",
        MobKind::IronGolem => "Iron Golem",
        MobKind::SnowGolem => "Snow Golem",
        MobKind::Wither => "Wither",
    }
}

/// `death.attack.<name>` as a static string (`name` is a `DamageSource.name`).
fn attack_key(name: &str) -> &'static str {
    match name {
        "inFire" => "death.attack.inFire",
        "onFire" => "death.attack.onFire",
        "lava" => "death.attack.lava",
        "inWall" => "death.attack.inWall",
        "drown" => "death.attack.drown",
        "starve" => "death.attack.starve",
        "cactus" => "death.attack.cactus",
        "explosion" => "death.attack.explosion",
        "fall" => "death.attack.fall",
        "outOfWorld" => "death.attack.outOfWorld",
        "mob" => "death.attack.mob",
        "player" => "death.attack.player",
        "thorns" => "death.attack.thorns",
        "indirectMagic" => "death.attack.indirectMagic",
        "arrow" => "death.attack.arrow",
        "fireball" => "death.attack.fireball",
        "wither" => "death.attack.wither",
        "magic" => "death.attack.magic",
        "explosion.player" => "death.attack.explosion.player",
        "anvil" => "death.attack.anvil",
        "fallingBlock" => "death.attack.fallingBlock",
        // (NP3, D: the only name `PlayerDamage` has that is not above is "thrown", whose damage is always 0 (a snowball hurts only a
        // blaze): `takeDamage` returns before the tracker records it, so no death names it)
        _ => panic!("the death message of damage source {name} is not ported"),
    }
}

/// `death.attack.<name>.player` if the language file has it (`I18n.hasTranslation`).
fn attack_player_key(name: &str) -> Option<&'static str> {
    match name {
        "inFire" => Some("death.attack.inFire.player"),
        "onFire" => Some("death.attack.onFire.player"),
        "lava" => Some("death.attack.lava.player"),
        "drown" => Some("death.attack.drown.player"),
        "cactus" => Some("death.attack.cactus.player"),
        "explosion" => Some("death.attack.explosion.player"),
        _ => None,
    }
}

fn fell_accident_key(loc: Option<&'static str>) -> &'static str {
    match loc {
        None => "death.fell.accident.generic",
        Some("ladder") => "death.fell.accident.ladder",
        Some("vines") => "death.fell.accident.vines",
        Some("water") => "death.fell.accident.water",
        // (NP3, D: `next_fall_location` is only ever set to one of these three)
        Some(other) => panic!("the fall location {other} is not ported"),
    }
}

/// `death.attack.<name>.item` for the sources whose message has a variant naming the weapon (`I18n.hasTranslation`).
fn attack_item_key(name: &str) -> Option<&'static str> {
    match name {
        "player" => Some("death.attack.player.item"),
        "arrow" => Some("death.attack.arrow.item"),
        "fireball" => Some("death.attack.fireball.item"),
        "thrown" => Some("death.attack.thrown.item"),
        "indirectMagic" => Some("death.attack.indirectMagic.item"),
        _ => None,
    }
}

/// A player's name as a `&'static str` (the death message and its events carry static names): each distinct name is
/// leaked once.
pub(super) fn intern_name(name: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    // (a set, not a list scanned each time: every attack with a renamed item and every team-decorated name comes through here)
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(|| Mutex::new(HashSet::new())).lock().expect("the name table");
    if let Some(n) = names.get(name) {
        return n;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.insert(leaked);
    leaked
}

/// `MobEntity.getName()` of a mob: its custom name, else its kind's.
pub(super) fn path_mob_name(m: &crate::entity::PathMob) -> &'static str {
    if !m.living.custom_name.is_empty() {
        intern_name(&m.living.custom_name.to_string())
    } else if let Some(v) = World::variant_name(&m.living) {
        // (ST-5) an entity variant of a content pack
        v
    } else {
        mob_name(m.kind)
    }
}

/// The display name of a bat.
pub(super) fn bat_name(b: &crate::entity::BatEntity) -> &'static str {
    if !b.living.custom_name.is_empty() {
        intern_name(&b.living.custom_name.to_string())
    } else {
        "Bat"
    }
}

impl World {
    /// `Entity.getDisplayName()` of the entity `id` (a mob or a player: a player's has its team's prefix and suffix).
    pub(super) fn attacker_name(&self, id: u64) -> &'static str {
        if let Some((_, n)) = self.acting_names.iter().rev().find(|(i, _)| *i == id) {
            return n;
        }
        // an attacker that left the world (a dead shooter of the arrow): the object keeps its name
        if let (false, Some(n)) = (self.entity_map.contains_key(&id), self.removed_names.get(&id)) {
            return n;
        }
        // (an attacker that went on in another world, a ghost - a zombie through a portal - still has its object, and its name)
        match self.entity_or_ghost(id) {
            // MobEntity.getName: the custom name when there is one
            Some(Entity::PathMob(c)) if !c.living.custom_name.is_empty() => intern_name(&c.living.custom_name.to_string()),
            Some(Entity::PathMob(c)) => World::variant_name(&c.living).unwrap_or_else(|| mob_name(c.kind)),
            Some(Entity::Bat(b)) if !b.living.custom_name.is_empty() => intern_name(&b.living.custom_name.to_string()),
            Some(Entity::Bat(_)) => "Bat",
            Some(Entity::Player(pl)) => intern_name(&self.player_display_name(&pl.name)),
            // a mob that left the world (died, despawned, unloaded): the shooter of an arrow still in flight
            None if self.removed_names.contains_key(&id) => self.removed_names[&id],
            // (NP3, D: an attacker id is `source.getAttacker()` of a source a player can take, or `setAttacker(LivingEntity)`: a player, a
            // mob or a bat, above; a shooterless arrow or fireball is its own attacker and is named before this call)
            other => panic!("an attacker of that kind is not ported: {:?}", other.map(|_| "entity")),
        }
    }

    /// The portal part of `Entity.baseTick` (the nether is allowed; nothing is ridden): inside a portal the time
    /// counts up and, at `getMaxNetherPortalTime()` (80; 0 when invulnerable; 0 for other entities), `changeDimension`
    /// is due (the return value; the cooldown is set); outside it decays by 4. The cooldown counts down.
    pub fn portal_step(e: &mut crate::entity::EntityBase, invulnerable: bool, nether_allowed: bool) -> bool {
        let max = if e.portal_player && !invulnerable { 80 } else { 0 };
        let mut change = false;
        if e.in_portal {
            // (`allow-nether=false`: nothing happens, and `inPortal` stays set - the decay below is the `else` of `inPortal`)
            if nether_allowed {
                // (`vehicle == null && portalTime++ >= max`: a rider does not count up)
                if e.vehicle.is_none() {
                    let t = e.portal_time;
                    e.portal_time += 1;
                    if t >= max {
                        e.portal_time = max;
                        e.portal_cooldown = e.portal_cooldown_len();
                        change = true;
                    }
                }
                e.in_portal = false;
            }
        } else {
            if e.portal_time > 0 {
                e.portal_time -= 4;
            }
            if e.portal_time < 0 {
                e.portal_time = 0;
            }
        }
        // (`changeDimension` copies the entity inside the portal block, before this decrement: the copy of an object that
        // goes over, which the caller makes from this one, keeps the cooldown it was just given; the old one is removed)
        if e.portal_cooldown > 0 && !(change && !e.portal_player) {
            e.portal_cooldown -= 1;
        }
        change
    }

    /// `PlayerEntity.baseTick` as the server runs it: `Entity.baseTick` (burning, lava, the void) and
    /// `LivingEntity.baseTick` (suffocation, drowning, the timers), each damage through `player_take_damage`.
    pub(super) fn player_base_tick(&mut self, p: &mut PlayerEntity) {
        let p_invulnerable = p.abilities.invulnerable;
        let p_flying = p.abilities.flying;
        {
            let (e, l) = (&mut p.base, &mut p.living);
            l.last_attack_animation_progress = l.attack_animation_progress;
            // Entity.baseTick
            l.last_x = e.x;
            l.last_y = e.y;
            l.last_z = e.z;
            l.last_pitch = l.pitch;
            if !self.portal_step_done {
                l.last_yaw = e.yaw;
            }
            // the portal timers (`changeDimension` itself is the network layer's, hoisted before the tick:
            // `portal_step_done`). Not sprinting.
            if self.portal_step_done {
                self.portal_step_done = false;
            } else if !self.is_multiplayer {
                // (`!world.isMultiplayer && world instanceof ServerWorld`: a client of a server has no portal step at all)
                // (the caller hoists the step before the tick; one that was not - a flag raised between the hoist and the base tick -
                // leaves the change to the caller after the tick: `portal_change_pending`, the rest of that tick runs where it began)
                if Self::portal_step(e, p_invulnerable, self.nether_allowed) {
                    self.portal_change_pending = true;
                }
            }
            // Entity.baseTick: a sprinting entity out of the water spawns a block-crack particle over a block (nothing on a
            // server, but its two `nextFloat` for the position are drawn from the entity's Random; a client shows it)
            if let Some(cp) = self.sprint_particle(e, l.in_water, &l.random) {
                if self.log_client_particles || self.is_multiplayer {
                    self.client_particles.push(cp);
                }
            }
            // (PlayerEntity.hasLiquidCollision: a flying player is not pushed by the flow)
            let before = std::mem::replace(&mut self.liquid_push_off, p_flying);
            self.living_check_water_pub(e, l);
            self.liquid_push_off = before;
        }
        if self.is_multiplayer {
            // (`Entity.baseTick`: a client's timer is 0, `isOnFire()` reads the synced flag 0 there)
            p.base.on_fire_timer = 0;
        } else if p.base.on_fire_timer > 0 {
            // not immune to fire: ON_FIRE 1 every 20 ticks
            if p.base.on_fire_timer % 20 == 0 {
                self.player_take_damage(p, PlayerDamage::OnFire, 1.0);
            }
            p.base.on_fire_timer -= 1;
        }
        if self.is_in_lava(&p.base) {
            // takeLavaDamage: LAVA 4, on fire for 15 seconds; the fall halves
            // (a client's `LivingEntity.damage` is false: the server's hit comes as packets)
            if !self.is_multiplayer {
                self.player_take_damage(p, PlayerDamage::Lava, 4.0);
            }
            // setOnFireFor(15): fire protection shortens it
            let ticks = super::protection::modify_on_fire_timer(&p.inventory.armor, 300);
            if p.base.on_fire_timer < ticks {
                p.base.on_fire_timer = ticks;
            }
            p.base.fall_distance *= 0.5f32;
        }
        if p.base.y < self.void_y() {
            // voidTick (LivingEntity): OUT_OF_WORLD 4
            self.player_take_damage(p, PlayerDamage::OutOfWorld, 4.0);
        }
        // (`if (!world.isMultiplayer) setFlag(0, onFireTimer > 0)`: a client's flag is the server's, from the synced data)
        if !self.is_multiplayer {
            p.base.set_fire_flag(p.base.on_fire_timer > 0);
        }
        p.base.first_tick = false;
        // LivingEntity.baseTick
        // (PlayerEntity.isInWall: not while sleeping)
        // The eyes: `y + getEyeHeight()` (`ServerPlayerEntity`: 1.62), whatever `y` is. A server player has `y` at the feet
        // and the offset 0; the walk probe's body (`eyeHeight` 1.62, y at the eyes by hand) has its eyes 1.62 higher still,
        // and `Entity.isSubmergedIn` / `isInWall` add `getEyeHeight()` to that `y` all the same (pnbt: the walk's Air).
        // The sandbox's body (client `make_body`) keeps `y` at the eyes with the height offset 1.62 and stands for the server player
        // at `y - offset` (a sleeping server player has the offset 0.2 with `y` still at the feet): its eyes are 1.62 over the feet,
        // not over `y` (D210: the lintel of a nether portal, 3 blocks over the feet, must not suffocate a player standing in it).
        // Only the walk probe's hand-moved body (`eyes_over_y`) is vanilla's `y + getEyeHeight()` over an eye-high `y`.
        let offset = if p.eyes_over_y || p.living.sleeping { 0.0 } else { p.base.eye_height as f64 };
        // (`ServerPlayerEntity.getEyeHeight()` is the constant 1.62F, not the height * 0.85 = 1.53 of `LivingEntity`: found by the
        // boat-ride oracle, P16: a rider's head 0.09 under a ceiling block)
        let eyes = p.base.y - offset + 1.62f32 as f64;
        if p.living.is_alive(&p.base) && !p.living.sleeping && !p.base.no_clip && (self.ragdoll_limp.is_empty() || !self.ragdoll_limp.contains(&p.base.id)) && self.is_in_wall_eyes(&p.base, eyes) {
            self.player_take_damage(p, PlayerDamage::InWall, 1.0);
        }
        let invulnerable = p.abilities.invulnerable;
        if p.living.is_alive(&p.base) && self.is_submerged_in_water_eyes(&p.base, eyes) {
            if !invulnerable && !p.living.has_effect(super::effects::WATER_BREATHING) {
                // updateBreathUnderwater (no water breathing): one less per tick unless Respiration saves it; at -20 the air is
                // reset, 8 bubbles' positions are drawn (3 float differences each) and DROWN 2 hurts
                p.living.breath = super::protection::update_breath_underwater(&p.inventory.armor, p.living.breath, &p.living.random);
                if p.living.breath == -20 {
                    p.living.breath = 0;
                    for _ in 0..8 {
                        // addParticle("bubble", x + (r - r), y + (r - r), z + (r - r), vx, vy, vz): a client shows it
                        let r = &p.living.random;
                        let dx = r.next_float() - r.next_float();
                        let dy = r.next_float() - r.next_float();
                        let dz = r.next_float() - r.next_float();
                        self.client_particle(super::client_ticks::ClientParticle {
                            name: "bubble".into(),
                            pos: (p.base.x + dx as f64, p.base.y + dy as f64, p.base.z + dz as f64),
                            vel: (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z),
                        });
                    }
                    self.player_take_damage(p, PlayerDamage::Drown, 2.0);
                }
            }
            p.base.on_fire_timer = 0;
            // a rider of a living entity is thrown off when its head is under water
            // (`!this.world.isMultiplayer &&`: the server throws the rider off)
            if let Some(v) = p.base.vehicle.filter(|_| !self.is_multiplayer) {
                if matches!(self.entity_map.get(&v), Some(Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_))) {
                    self.player_start_riding(p, None);
                }
            }
        } else {
            p.living.breath = crate::bp_ext::air::out_of_water(self.backports.is(mc_backports::Feature::AirRefill), p.living.breath);
        }
        let (e, l) = (&mut p.base, &mut p.living);
        l.last_tilt = l.tilt;
        if l.attack_timer > 0 {
            l.attack_timer -= 1;
        }
        if l.damaged_timer > 0 {
            l.damaged_timer -= 1;
        }
        if l.invulnerable_timer > 0 {
            l.invulnerable_timer -= 1;
        }
        if l.health <= 0.0 {
            let level = p.xp_level;
            // (`LivingEntity.tickPostDeath`: `!world.isMultiplayer && ...` - the orbs of a dead client body are the server's)
            if !self.is_multiplayer {
                self.player_death_xp(e, l, level);
            }
            self.living_tick_post_death_xp(e, l, false);
        }
        if l.player_hit_timer > 0 {
            l.player_hit_timer -= 1;
        } else {
            l.attacking_player = None;
        }
        if let Some(m) = l.last_attacked_mob {
            if !self.entity_alive(m) {
                l.last_attacked_mob = None;
            }
        }
        if let Some(a) = l.attacker {
            if !self.entity_alive(a) {
                l.attacker = None;
                l.last_attacked_time = e.ticks;
            }
        }
        self.player_tick_effects(p);
        let (e, l) = (&mut p.base, &mut p.living);
        l.last_total_walk_distance = l.total_walk_distance;
        l.last_body_yaw = l.body_yaw;
        l.last_head_yaw = l.head_yaw;
        l.last_yaw = e.yaw;
        l.last_pitch = l.pitch;
    }

    /// The experience a dead player drops (`LivingEntity.tickPostDeath` at the 20th tick: `shouldDropXp()` is true for a
    /// player, `getXpDrop` is `min(level * 7, 100)` unless keepInventory): orbs of `roundSize` pieces, added before the
    /// body is removed. (`playerHitTimer > 0 || shouldDropXp()` is true for a player either way.)
    fn player_death_xp(&mut self, e: &crate::entity::EntityBase, l: &crate::entity::LivingBase, level: i32) {
        if l.death_ticks + 1 != 20 {
            return;
        }
        // tickPostDeath: only with the doMobLoot rule; getXpDrop: none with keepInventory
        let mut xp = if !self.game_rules.get_bool("doMobLoot") || self.game_rules.get_bool("keepInventory") { 0 } else { (level * 7).min(100) };
        while xp > 0 {
            let r = crate::entity::XpOrbEntity::round_size(xp);
            xp -= r;
            let o = crate::entity::XpOrbEntity::new(e.x, e.y, e.z, r, self.entity_randoms);
            self.add_entity(Entity::XpOrb(o));
        }
    }

    /// What `Entity.move` met on the way (cactus, fire, the fizz of a burning entity put out), taken in order.
    pub(super) fn player_drain_hazards(&mut self, p: &mut PlayerEntity) {
        let ops = match p.living.hazard_ops.as_mut() {
            Some(v) if !v.is_empty() => std::mem::take(v),
            _ => return,
        };
        for op in ops {
            match op {
                HazardOp::Cactus => {
                    self.player_take_damage(p, PlayerDamage::Cactus, 1.0);
                }
                HazardOp::Fire => {
                    self.player_take_damage(p, PlayerDamage::Fire, 1.0);
                }
                HazardOp::Portal => {
                    let (lx, lz) = (p.living.last_x, p.living.last_z);
                    // PortalBlock.onEntityCollision: a rider and a mount do nothing
                    p.base.on_portal_block_collision(lx, lz);
                }
                HazardOp::EndPortal => unreachable!("a player's touch of an end portal sets end_portal_hit"),
                HazardOp::Fizz => {
                    let r = &p.living.random;
                    let pitch = 1.6f32 + (r.next_float() - r.next_float()) * 0.4f32;
                    self.living_sound(&p.base, "random.fizz", 0.7f32, pitch);
                }
            }
        }
    }

    /// `ServerPlayerEntity.handleFall(dy, onGround)` -> `LivingEntity.checkFallDamage` -> `Entity.checkFallDamage`:
    /// water collisions when not in water, the landing block (`onFallenOn`: farmland turns to dirt), then `takeFallDamage` on landing
    /// or the distance grown.
    pub fn player_check_fall(&mut self, p: &mut PlayerEntity, dy: f64, on_ground: bool) {
        if !p.living.in_water {
            self.player_check_water(p);
        }
        if on_ground && p.base.fall_distance > 0.0 {
            let (x, y, z, id) = self.block_under_feet_at(&p.base);
            if id > 0 {
                self.block_fallen_on(id, x, y, z, true, p.base.fall_distance);
            }
        }
        if on_ground {
            if p.base.fall_distance > 0.0 {
                let d = p.base.fall_distance;
                self.player_take_fall_damage(p, d);
                p.base.fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            p.base.fall_distance = (p.base.fall_distance as f64 - dy) as f32;
        }
    }

    /// `PlayerEntity.takeFallDamage` -> `LivingEntity.takeFallDamage`: the fall sound, FALL damage of
    /// `ceil(distance - 3)`, the landing block's step sound.
    pub(super) fn player_take_fall_damage(&mut self, p: &mut PlayerEntity, distance: f32) {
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
            self.living_sound(&p.base, if d > 4 { "damage.fallbig" } else { "damage.fallsmall" }, 1.0f32, 1.0f32);
            self.player_take_damage(p, PlayerDamage::Fall, d as f32);
            let id = self.get_block(floor_d(p.base.x), floor_d(p.base.y - 0.2f32 as f64 - p.base.eye_height as f64), floor_d(p.base.z));
            if id > 0 {
                let s = crate::bp_ext::bed::sounds_of(self.backports, id);
                self.living_sound(&p.base, s.step_sound, s.volume * 0.5f32, s.pitch * 0.75f32);
            }
        }
    }

    /// `DamageTracker.recordDamage(source, health, damage)`.
    pub(super) fn player_record_damage(&mut self, p: &mut PlayerEntity, source: PlayerDamage, health: f32, damage: f32) {
        // resetStatus
        let limit = if p.tracker.in_combat_with_mob { 300 } else { 100 };
        if p.tracker.taking_damage && p.base.ticks - p.tracker.last_damage_time > limit {
            p.tracker.records.clear();
            p.tracker.taking_damage = false;
            p.tracker.in_combat_with_mob = false;
        }
        // prepareForNextDamage
        p.tracker.next_fall_location = None;
        if self.is_climbing(&p.base, &p.living) {
            let id = self.get_block(floor_d(p.base.x), floor_d(p.base.shape.min_y), floor_d(p.base.z));
            if id == 65 {
                p.tracker.next_fall_location = Some("ladder");
            } else if id == 106 {
                p.tracker.next_fall_location = Some("vines");
            }
        } else if p.living.in_water {
            p.tracker.next_fall_location = Some("water");
        }
        // (a player attacker: its display name; the acting attacker of a blow is out of the entity map, it carries its name)
        let attacker = source.attacker().map(|id| match (source, self.entity_or_ghost(id)) {
            (PlayerDamage::Player { name, .. }, _) => (intern_name(&self.player_display_name(name)), true, true),
            // an arrow with no shooter is its own attacker: `Entity.getDisplayName()` of an arrow, not in combat with a mob
            (PlayerDamage::Arrow { living: false, .. }, _) => ("arrow", false, false),
            // a fireball with no shooter is its own attacker: `Entity.getDisplayName()` of the fireball (`entity.Fireball.name` /
            // `entity.SmallFireball.name`)
            (PlayerDamage::Fireball { own: 1, .. }, _) => ("Fireball", false, false),
            (PlayerDamage::Fireball { own: 2, .. }, _) => ("Small Fireball", false, false),
            (_, Some(Entity::Player(_))) => (self.attacker_name(id), true, true),
            _ => (self.attacker_name(id), true, false),
        });
        let rec = DamageRecord { source, time: p.base.ticks, health, damage, fall_location: p.tracker.next_fall_location, fall_distance: p.base.fall_distance, attacker, attacker_id: source.attacker() };
        let combat = rec.attacker.is_some_and(|a| a.1);
        p.tracker.records.push(rec);
        p.tracker.last_damage_time = p.base.ticks;
        p.tracker.taking_damage = true;
        p.tracker.in_combat_with_mob |= combat;
    }

    /// `DamageTracker.getInitialAttacker()`: the name and entity id.
    fn initial_attacker(p: &PlayerEntity) -> Option<(&'static str, u64)> {
        let mut living: Option<(&'static str, u64)> = None;
        let mut player: Option<(&'static str, u64)> = None;
        let (mut living_damage, mut player_damage) = (0.0f32, 0.0f32);
        for r in &p.tracker.records {
            if let (Some((name, is_living, is_player)), Some(id)) = (r.attacker, r.attacker_id) {
                if is_player && (player.is_none() || r.damage > player_damage) {
                    player_damage = r.damage;
                    player = Some((name, id));
                }
                if is_living && (living.is_none() || r.damage > living_damage) {
                    living_damage = r.damage;
                    living = Some((name, id));
                }
            }
        }
        if player.is_some() && player_damage >= living_damage / 3.0f32 {
            player
        } else {
            living
        }
    }

    /// `LivingEntity.getLastAttacker()`: the tracker's initial attacker, else the attacking player, else the attacker
    /// (their name and entity id).
    pub(super) fn last_attacker(&self, p: &PlayerEntity) -> Option<(&'static str, u64)> {
        if let Some(n) = Self::initial_attacker(p) {
            return Some(n);
        }
        if let Some(id) = p.living.attacking_player {
            return Some((self.attacker_name(id), id));
        }
        p.living.attacker.map(|id| (self.attacker_name(id), id))
    }

    /// `PlayerEntity.takeKillScore(victim, this.score)` of the dying player's last attacker (`ServerPlayerEntity.die`): a
    /// player adds the victim's `LivingEntity.score` - a field nothing ever writes, so 0, which changes nothing in the
    /// synced score - and counts the players-killed statistic; any other attacker does nothing.
    pub(super) fn player_take_kill_score(&mut self, p: &mut PlayerEntity, source: PlayerDamage) {
        let Some((_, k)) = self.last_attacker(p) else { return };
        let acting = source.attacker() == Some(k) && source.attacker_is_player();
        if acting || matches!(self.entity_map.get(&k), Some(Entity::Player(_))) {
            self.entity_notify(EntityEvent::Stat { player: k, stat: 2024, amount: 1 });
            self.bp_killed(k, 0);
            // the totalKillCount and playerKillCount objectives
            self.sb_take_kill_score(k, true);
        }
    }

    /// `DamageTracker.getDamageBeforeLargestFall()`: the index of the record. (The decompiled `var3` is never
    /// updated: the second candidate, a fall location with damage over 5, is never returned.)
    fn damage_before_largest_fall(p: &PlayerEntity) -> Option<usize> {
        let mut var1: Option<usize> = None;
        let mut fall = 0.0f32;
        for (i, r) in p.tracker.records.iter().enumerate() {
            let fd = if r.source == PlayerDamage::OutOfWorld { f32::MAX } else { r.fall_distance };
            if (r.source == PlayerDamage::Fall || r.source == PlayerDamage::OutOfWorld) && fd > 0.0 && (var1.is_none() || fd > fall) {
                var1 = Some(if i > 0 { i - 1 } else { i });
                fall = fd;
            }
        }
        if fall > 5.0f32 && var1.is_some() {
            var1
        } else {
            None
        }
    }

    /// `entity.getDisplayItemInHand()`'s hover name when the stack has a custom one (the death message names the weapon): a
    /// player's selected stack, a mob's hand slot (D197).
    fn display_item_name(&self, id: u64) -> Option<&'static str> {
        match self.entity_map.get(&id) {
            Some(Entity::Player(a)) => a.inventory.items[a.held_idx()].as_ref().and_then(crate::anvil::custom_hover_name).map(|n| intern_name(&n)),
            Some(Entity::PathMob(m)) => m.living.equipment[0].as_ref().and_then(crate::anvil::custom_hover_name).map(|n| intern_name(&n)),
            _ => None,
        }
    }

    /// The renamed stack in the hand of a record's attacker (a player acting out of the map carries it in the source).
    fn record_item(&self, r: &crate::entity::DamageRecord) -> Option<&'static str> {
        match r.source {
            PlayerDamage::Player { item, .. } => item,
            _ => r.attacker_id.and_then(|id| self.display_item_name(id)),
        }
    }

    /// `DamageTracker.getDeathMessage()`: the translation key, the attacker's name and the name of its renamed weapon (the
    /// player's name is the first argument, added by the server).
    #[allow(clippy::type_complexity)]
    pub(super) fn player_death_message(&mut self, p: &PlayerEntity, _source: PlayerDamage) -> (&'static str, Option<&'static str>, Option<&'static str>) {
        let t = &p.tracker;
        if t.records.is_empty() {
            return ("death.attack.generic", None, None);
        }
        let before = Self::damage_before_largest_fall(p).map(|i| &t.records[i]);
        let last = t.records.last().expect("a record");
        let last_name = last.attacker.map(|a| a.0);
        if let (Some(b), PlayerDamage::Fall) = (before, last.source) {
            let before_name = b.attacker.map(|a| a.0);
            if b.source == PlayerDamage::Fall || b.source == PlayerDamage::OutOfWorld {
                (fell_accident_key(b.fall_location), None, None)
            } else if before_name.is_some() && (last_name.is_none() || before_name != last_name) {
                match self.record_item(b) {
                    Some(item) => ("death.fell.assist.item", before_name, Some(item)),
                    None => ("death.fell.assist", before_name, None),
                }
            } else if last_name.is_some() {
                match self.record_item(last) {
                    Some(item) => ("death.fell.finish.item", last_name, Some(item)),
                    None => ("death.fell.finish", last_name, None),
                }
            } else {
                ("death.fell.killer", None, None)
            }
        } else {
            // DamageSource.getDeathMessage(entity)
            match last.source {
                PlayerDamage::Mob { .. }
                | PlayerDamage::Player { .. }
                | PlayerDamage::Thorns { .. }
                | PlayerDamage::Arrow { .. }
                | PlayerDamage::Fireball { .. }
                | PlayerDamage::Explosion { source: Some(_) }
                | PlayerDamage::PlayerExplosion { .. }
                | PlayerDamage::IndirectMagic { .. } => {
                    // EntityDamageSource / ProjectileDamageSource.getDeathMessage: the weapon in the attacker's hand, when it
                    // has a custom name and the message has a variant for it
                    match (attack_item_key(last.source.name()), self.record_item(last)) {
                        (Some(k), Some(item)) => (k, last_name, Some(item)),
                        _ => (attack_key(last.source.name()), last_name, None),
                    }
                }
                src => match (attack_player_key(src.name()), self.last_attacker(p)) {
                    (Some(k), Some(a)) => (k, Some(a.0), None),
                    _ => (attack_key(src.name()), None, None),
                },
            }
        }
    }
}

#[cfg(test)]
mod intern_tests {
    use super::intern_name;

    #[test]
    fn a_name_is_leaked_once_however_often_it_is_asked() {
        let a = intern_name("Alex the Tester");
        for _ in 0..1000 {
            assert!(std::ptr::eq(intern_name("Alex the Tester"), a), "the same string every time");
        }
        assert_eq!(a, "Alex the Tester");
        assert!(!std::ptr::eq(intern_name("Alex the Tester 2"), a));
    }
}