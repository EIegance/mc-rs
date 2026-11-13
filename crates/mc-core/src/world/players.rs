//! Players in the world: `new ServerPlayerEntity(server, world, name, interactionManager)` (the constructors' draws
//! and the spawn search), bug-for-bug.

use super::*;
use crate::entity::{Entity, EntityBase, LivingBase, PlayerAbilities, PlayerEntity};
use crate::math_helper::floor_d;

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `setPositionAndAngles(x, y, z, yaw, pitch)` of a living entity: the previous positions, the angles, the box
    /// (the eye height is added to y).
    pub fn set_position_and_angles(b: &mut EntityBase, l: &mut LivingBase, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        let y = y + b.eye_height as f64;
        l.last_x = x;
        l.last_y = y;
        l.last_z = z;
        b.yaw = yaw;
        l.pitch = pitch;
        b.set_position(x, y, z);
    }

    /// `updatePositionAndAngles(x, y, z, yaw, pitch)`: positions, angles (`setRotation`: `% 360`), the box.
    pub fn update_position_and_angles(b: &mut EntityBase, l: &mut LivingBase, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        l.last_x = x;
        l.last_y = y;
        l.last_z = z;
        l.last_yaw = yaw;
        l.last_pitch = pitch;
        b.eye_height_sneak_offset = 0.0;
        let d = (l.last_yaw - yaw) as f64;
        if d < -180.0 {
            l.last_yaw += 360.0f32;
        }
        if d >= 180.0 {
            l.last_yaw -= 360.0f32;
        }
        b.set_position(x, y, z);
        b.yaw = yaw % 360.0f32;
        l.pitch = pitch % 360.0f32;
    }

    /// `World.containsNonAir(box)`.
    pub fn contains_non_air(&mut self, b: &crate::entity::Aabb) -> bool {
        let (mut x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (mut y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (mut z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if b.min_x < 0.0 {
            x0 -= 1;
        }
        if b.min_y < 0.0 && self.bounds.is_vanilla() {
            y0 -= 1;
        }
        if b.min_z < 0.0 {
            z0 -= 1;
        }
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if mc_block_exists(self.get_block(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `Entity.move(dx, dy, dz)` of a player (`ServerPlayerEntity.checkFallDamage` does nothing).
    pub fn player_move(&mut self, p: &mut PlayerEntity, dx: f64, dy: f64, dz: f64) {
        p.living.fire_protection = super::protection::highest_level(&p.inventory.armor, 1);
        // PlayerEntity.makesSteps: a flying player makes no steps
        p.living.makes_steps = !p.abilities.flying;
        // PlayerEntity.onCobwebCollision: a flying player is not held by a cobweb (and its fall distance is not reset)
        p.base.ignores_cobweb = p.abilities.flying;
        // (a packet's handler holds the player outside the entity map; in the original it is a world entity all the while: the plates and
        // the string the move touches look the entities up in the world's lists, and `check_block_collisions` writes the moved body into
        // the map's entry, so a copy stands in for the player until the move is done)
        let stand_in = !self.entity_map.contains_key(&p.base.id);
        if stand_in {
            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));
        }
        self.living_move_by(&mut p.base, &mut p.living, dx, dy, dz);
        if stand_in {
            self.entity_map.remove(&p.base.id);
        }
        self.player_drain_hazards(p);
    }

    /// `world.getCollisions(player, box)` is empty (blocks only: no boat or minecart boxes are modelled).
    pub fn collisions_empty(&mut self, b: &crate::entity::Aabb) -> bool {
        self.get_collisions(b).is_empty()
    }

    /// `new ServerPlayerEntity(...)` for a world whose spawn point is `spawn`: the entity's Random takes the next seed
    /// (`entity_randoms`), the living constructor draws `Math.random()` three times, the player constructor stands at
    /// the spawn point, and the server player searches a spot within `max(5, spawn_protection - 6)` of it (two draws of
    /// its own Random) on the surface, moving up out of blocks. `game_mode` is the level's default (adventure keeps the
    /// spawn point).
    pub fn new_server_player(&mut self, name: &str, spawn: (i32, i32, i32), spawn_protection: i32, game_mode: i32) -> PlayerEntity {
        let mut base = EntityBase::new();
        let f1 = (self.math_random.next_double() + 1.0) as f32 * 0.01f32;
        base.set_position(base.x, base.y, base.z);
        let f2 = self.math_random.next_double() as f32 * 12398.0f32;
        base.yaw = (self.math_random.next_double() * PI_F * 2.0) as f32;
        base.step_height = 0.5;
        base.portal_player = true;
        let mut living = LivingBase::new(20.0, base.yaw, f1, f2, self.entity_randoms);
        living.ai_enabled = false;
        // step, swim and fall sounds (to the other players)
        living.sends_sounds = true;
        // PlayerEntity.initAttributes: movementSpeed's base is 0.1F
        living.movement_speed = 0.1f32 as f64;
        // ServerPlayerEntity.checkFallDamage does nothing (the network handler calls handleFall)
        living.checks_fall = false;
        living.hazard_ops = Some(Vec::new());
        // PlayerEntity: eye height 1.62, at the spawn point, rotation offset, fire safety
        base.eye_height = 1.62;
        Self::set_position_and_angles(&mut base, &mut living, spawn.0 as f64 + 0.5, (spawn.1 + 1) as f64, spawn.2 as f64 + 0.5, 0.0, 0.0);
        base.safe_on_fire_time = 20;
        // ServerPlayerEntity
        let (mut x, mut z, mut y) = (spawn.0, spawn.2, spawn.1);
        if game_mode != 2 {
            let r = (spawn_protection - 6).max(5);
            x += living.random.next_int_bounded(r * 2) - r;
            z += living.random.next_int_bounded(r * 2) - r;
            y = self.get_surface_height(x, z);
        }
        base.step_height = 0.0;
        base.eye_height = 0.0;
        Self::set_position_and_angles(&mut base, &mut living, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.0, 0.0);
        while !self.get_collisions(&base.shape.clone()).is_empty() {
            let (px, py, pz) = (base.x, base.y + 1.0, base.z);
            base.set_position(px, py, pz);
        }
        let _ = floor_d;
        PlayerEntity {
            base,
            living,
            name: name.to_string(),
            abilities: PlayerAbilities::default(),
            selected_slot: 0,
            game_mode,
            food_level: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            starvation_timer: 0,
            last_food_level: 20,
            xp_cooldown: 0,
            score: 0,
            last_xp_sound_time: 0,
            pressed_jump_twice_timer: 0,
            bob: 0.0,
            last_bob: 0.0,
            minecart_travel_start: None,
            local_stats: None,
            arm_swinging: false,
            arm_swinging_ticks: 0,
            cape: [0.0; 6],
            xp_level: 0,
            xp: 0,
            xp_progress: 0.0,
            spawn_protection_ticks: 60,
            inventory: Default::default(),
            menu: Default::default(),
            open_menu: None,
            player_flags: 0,
            last_equipment: Default::default(),
            attack_mods: crate::entity::ModList::new(),
            attack_base: 1.0,
            item_in_use: None,
            fish_hook: None,
            item_use_timer: 0,
            sleeping_pos: None,
            sleeping_time: 0,
            spawn_point: None,
            respawn_forced: false,
            tracker: Default::default(),
            ender_items: vec![None; 27],
            eyes_over_y: false,
        }
    }

    /// `Entity.checkFallDamage(dy, onGround)` as `ServerPlayerEntity.handleFall` calls it (`PlayerEntity.takeFallDamage`
    /// is skipped by `abilities.canFly`).
    pub fn player_handle_fall(&mut self, p: &mut PlayerEntity, dy: f64, on_ground: bool) {
        p.base.on_ground = on_ground;
        self.player_check_fall(p, dy, on_ground);
    }

    /// `ServerPlayerEntity.tickPlayer()`'s `super.tick()`: `PlayerEntity.tick` for a player on the server.
    pub fn player_tick_player(&mut self, p: &mut PlayerEntity) {
        self.player_tick_with(p, None);
    }

    /// `player_tick_player`; with a `WalkInput` the player is driven as the client's `InputClientPlayerEntity` does
    /// (D127): the sneaking offset and the flying climb before `mobTick`, the input as `aiTick` leaves it.
    pub(super) fn player_tick_with(&mut self, p: &mut PlayerEntity, input: Option<super::WalkInput>) {
        let start = self.player_tick_first(p, input.as_ref());
        self.player_tick_rest(p, start, input.as_ref());
    }

    /// The sleeping part of `PlayerEntity.tick`: the timer, and the player wakes when his bed is gone or the day has come.
    pub fn player_sleep_check(&mut self, p: &mut PlayerEntity) {
        p.sleeping_time += 1;
        if p.sleeping_time > 100 {
            p.sleeping_time = 100;
        }
        // (a client waits for the server's animation 3: `!world.isMultiplayer`)
        if !self.is_multiplayer {
            let (bx, by, bz) = p.sleeping_pos.expect("the bed it sleeps in");
            if self.get_block(bx, by, bz) != 26 {
                self.player_wake_up(p, true, true, false);
            } else if self.ambient_darkness < 4 {
                self.player_wake_up(p, false, true, true);
            }
        }
    }

    /// `PlayerEntity.tick`'s item in use (the selected stack is still it: the slot and the item): the bites of food and drink, the timer.
    /// A rider runs it as well (the Rust client's riding tick does not run the rest of the player tick).
    pub fn player_tick_item_use(&mut self, p: &mut PlayerEntity) {
        if let Some(slot) = p.item_in_use {
            let same = p.selected_slot as usize == slot && p.inventory.items[slot].is_some();
            if same {
                // onConsumeItem: food (EAT) and the milk bucket (DRINK) do something; a bow's and a sword's do not
                if p.item_use_timer <= 25 && p.item_use_timer % 4 == 0 {
                    self.player_on_consume(p, slot, 5);
                }
                p.item_use_timer -= 1;
                // (`--itemUseTimer == 0 && !world.isMultiplayer`: a client never finishes the item, the server's status 9 does)
                if p.item_use_timer == 0 && !self.is_multiplayer {
                    self.player_finish_using(p);
                }
            } else {
                Self::player_clear_item_in_use(p);
            }
        }
    }

    /// The first part of [`World::player_tick_player`]: `PlayerEntity.tick` up to and including the movement `LivingEntity.tick`
    /// makes (`mobTick`'s travel). A player that touched an end portal block in it has `end_portal_hit` set: the server then
    /// changes its dimension, and the rest of the tick ([`World::player_tick_rest`]) runs in the destination. Returns where the
    /// player stood before the movement.
    pub fn player_tick_first(&mut self, p: &mut PlayerEntity, input: Option<&super::WalkInput>) -> (f64, f64, f64) {
        self.player_tick_item_use(p);
        if p.xp_cooldown > 0 {
            p.xp_cooldown -= 1;
        }
        // (a player whose portal step changes his dimension did this in the world he left: `PlayerEntity.tick` checks the bed before
        // `Entity.baseTick`, whose portal step comes after)
        if std::mem::take(&mut self.sleep_checked) {
        } else if p.living.sleeping {
            self.player_sleep_check(p);
        } else if p.sleeping_time > 0 {
            p.sleeping_time += 1;
            if p.sleeping_time >= 110 {
                p.sleeping_time = 0;
            }
        }
        // LivingEntity.tick: Entity.tick (baseTick), then mobTick (PlayerEntity's)
        self.player_base_tick(p);
        Self::living_stuck_arrows_tick(&mut p.living);
        // the equipment the trackers see follows (items' attack damage modifiers with it)
        for slot in 0..5 {
            let cur = p.equipment(slot).cloned();
            let prev = &p.last_equipment[slot];
            let same = match (&cur, prev) {
                (None, None) => true,
                (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata && super::monsters::nbt_matches(a.nbt.as_ref(), b.nbt.as_ref()),
                _ => false,
            };
            if !same {
                let tag = cur.as_ref().and_then(|c| c.nbt.clone());
                let has_tag = tag.is_some();
                if let Some(t) = tag {
                    self.equipment_tags.push_back(t);
                }
                let (id, size, meta) = cur.as_ref().map_or((-1, 0, 0), |c| (c.id, c.size, c.metadata));
                self.entity_notify(EntityEvent::Equipment { entity: p.base.network_id, slot: slot as i32, id, size, meta, tag: has_tag });
                // removeModifiers(old), addModifiers(new): the held tool's or weapon's attack damage and any tag's modifiers
                crate::item_attrs::swap_equipment(&mut p.living, Some(&mut p.attack_mods), crate::item_attrs::Registered::PLAYER, prev.as_ref(), cur.as_ref());
                p.last_equipment[slot] = cur.map(|c| c.copy());
            }
        }
        if let Some(i) = input {
            self.walk_prelude(p, i);
        }
        if p.pressed_jump_twice_timer > 0 {
            p.pressed_jump_twice_timer -= 1;
        }
        if self.difficulty == 0 && p.living.health < p.living.max_health && self.game_rules.get_bool("naturalRegeneration") && p.base.ticks % 20 * 12 == 0 {
            // (`LocalClientPlayerEntity.heal` does nothing: the client's health is what packet 8 says)
            if !self.is_multiplayer {
                Self::living_heal(&mut p.living, 1.0f32);
            }
        }
        // PlayerInventory.tick(): ItemStack.tick of each main slot (a filled map)
        for slot in 0..p.inventory.items.len() {
            let selected = p.selected_slot as usize == slot;
            self.map_item_tick(p, slot, selected);
        }
        p.last_bob = p.bob;
        let (x0, y0, z0) = (p.base.x, p.base.y, p.base.z);
        p.living.damage_immune = p.abilities.invulnerable;
        // PlayerEntity.makesSteps: a flying player makes no steps
        p.living.makes_steps = !p.abilities.flying;
        // PlayerEntity.onCobwebCollision: a flying player is not held by a cobweb (and its fall distance is not reset)
        p.base.ignores_cobweb = p.abilities.flying;
        let travel = Self::walk_travel(p);
        // (as in `player_move`: the packet handler holds the player outside the entity map, in the original it is a world entity all the
        // while, and the plates and the string its own movement touches find it in the chunks' lists: S2, a dead body that is on a plate
        // when its removal falls due presses it here)
        let stand_in = !self.entity_map.contains_key(&p.base.id);
        if stand_in {
            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));
        }
        let (arm_swinging, arm_ticks) = (&mut p.arm_swinging, &mut p.arm_swinging_ticks);
        self.living_mob_tick_pt(&mut p.base, &mut p.living, Some(travel), |_w, e, l| {
            // PlayerEntity.aiTick: LivingEntity.aiTick (farFromPlayerTicks++), then updateArmSwing (duration 6)
            l.far_from_player_ticks += 1;
            if let Some(i) = input {
                // InputClientPlayerEntity.aiTick: the input
                l.sideways_speed = i.strafe;
                l.forward_speed = i.forward;
                l.jumping = i.jumping;
            }
            let duration = l.arm_swing_duration();
            if *arm_swinging {
                *arm_ticks += 1;
                if *arm_ticks >= duration {
                    *arm_ticks = 0;
                    *arm_swinging = false;
                }
            } else {
                *arm_ticks = 0;
            }
            l.attack_animation_progress = *arm_ticks as f32 / duration as f32;
            l.head_yaw = e.yaw;
        });
        if stand_in {
            self.entity_map.remove(&p.base.id);
        }
        (x0, y0, z0)
    }

    /// The tail of `LivingEntity.travel`'s water branch for a player that changed dimension in the middle of the move (an end portal block
    /// touched with the body in water: the branch was chosen before): the drag of 0.8, the sinking of 0.02 and, when the move ended
    /// against a wall (`collidedHorizontally`, from the move in the old world), the climb out of the water if the box, offset as the
    /// original computes it (`y0`: the old world's y before the move), is free in THIS world.
    pub fn player_end_portal_water_tail(&mut self, p: &mut PlayerEntity, y0: f64) {
        let e = &mut p.base;
        e.velocity_x *= 0.8f32 as f64;
        e.velocity_y *= 0.8f32 as f64;
        e.velocity_z *= 0.8f32 as f64;
        e.velocity_y -= 0.02;
        if e.colliding_horizontally {
            let dy = e.velocity_y + 0.6f32 as f64 - e.y + y0;
            if self.can_move(e, e.velocity_x, dy, e.velocity_z) {
                e.velocity_y = 0.3f32 as f64;
            }
        }
    }

    /// The rest of [`World::player_tick_player`] after the movement (see [`World::player_tick_first`]).
    pub fn player_tick_rest(&mut self, p: &mut PlayerEntity, start: (f64, f64, f64), input: Option<&super::WalkInput>) {
        let (x0, y0, z0) = start;
        self.player_drain_hazards(p);
        // PlayerEntity.jump: the fatigue (the jump cooldown was set to 10 by it)
        if p.living.jumping_cooldown == 10 && p.living.jumping {
            p.local_stat(crate::stats::JUMPS, 1);
            let amount = if p.base.sprinting { 0.8f32 } else { 0.2f32 };
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + amount).min(40.0f32);
            }
        }
        // PlayerEntity.travel (named moveRelative): the movement statistics of what LivingEntity.travel moved (a knockback)
        let (dx, dy, dz) = (p.base.x - x0, p.base.y - y0, p.base.z - z0);
        self.player_movement_stats(p, dx, dy, dz);
        // the movement speed attribute follows the abilities (the base is 0.1F already: unchanged); speed in the air
        p.living.speed_in_air = 0.02f32;
        if p.base.sprinting {
            p.living.speed_in_air = (p.living.speed_in_air as f64 + 0.02f32 as f64 * 0.3) as f32;
        }
        p.living.speed = Self::walk_speed(p);
        let mut horizontal = crate::math_helper::sqrt_d(p.base.velocity_x * p.base.velocity_x + p.base.velocity_z * p.base.velocity_z);
        let mut tilt = (mc_jvm::strict_trig::atan(-p.base.velocity_y * 0.2f32 as f64) as f32) * 15.0f32;
        if horizontal > 0.1f32 {
            horizontal = 0.1f32;
        }
        if !p.base.on_ground || p.living.health <= 0.0 {
            horizontal = 0.0;
        }
        if p.base.on_ground || p.living.health <= 0.0 {
            tilt = 0.0;
        }
        p.bob += (horizontal - p.bob) * 0.4f32;
        p.living.tilt += (tilt - p.living.tilt) * 0.8f32;
        // (a client-driven body (D127) picks nothing up: the sandbox has its own inventory)
        if p.living.health > 0.0 && input.is_none() {
            self.player_collide_entities(p);
        }
        // LivingEntity.tick's walk progress, body yaw and angle ranges
        self.living_tick_rest(&mut p.base, &mut p.living, None);
        // PlayerEntity.tick: `isOnFire()` (the timer or the synced flag, set at the end of the base tick) and invulnerable:
        // `extinguish()` (the timer to 0, not to -safeOnFireTime: that is `Entity.move`'s); the cape; the hunger manager
        if !p.base.immune_to_fire && (p.base.on_fire_timer > 0 || p.base.fire_flag) && p.abilities.invulnerable {
            p.base.on_fire_timer = 0;
        }
        let (x, y, z) = (p.base.x, p.base.y, p.base.z);
        p.cape_tick(x, y, z);
        p.local_stat(crate::stats::MINUTES_PLAYED, 1);
        if self.backports.is(mc_backports::Feature::MoreStats) {
            p.local_tick_stats_bp();
        }
        // `if (vehicle == null) minecartTravelStartPos = null`
        if p.base.vehicle.is_none() {
            p.minecart_travel_start = None;
        }
        // (`if (!world.isMultiplayer) hungerManager.tick(this)`: a client neither heals nor starves, the server's packet 8 is its health)
        if !self.is_multiplayer {
            self.hunger_tick(p);
        }
    }

    /// `PlayerEntity.tickMovement`'s collision loop: the entities in the box grown by (1, 0.5, 1) collide with the player
    /// (items and experience orbs are picked up, arrows too). The client's body (D130) calls it in survival.
    pub fn player_collide_entities(&mut self, p: &mut PlayerEntity) {
        // SPECTATOR (extension): picks up nothing
        if p.is_spectator() {
            return;
        }
        // PlayerEntity.mobTick: a rider reaches around itself and its vehicle
        let b = match p.base.vehicle.and_then(|v| self.entity_map.get(&v)).filter(|v| !v.base().removed) {
            Some(v) => {
                let (a, c) = (p.base.shape, v.base().shape);
                crate::entity::Aabb::new(a.min_x.min(c.min_x), a.min_y.min(c.min_y), a.min_z.min(c.min_z), a.max_x.max(c.max_x), a.max_y.max(c.max_y), a.max_z.max(c.max_z)).grown(1.0, 0.0, 1.0)
            }
            None => p.base.shape.grown(1.0, 0.5, 1.0),
        };
        for id in self.entities_in_box(Some(p.base.id), &b) {
            if matches!(self.entity_map.get(&id), Some(Entity::Item(it)) if !it.base.removed) {
                self.item_on_player_collision(id, p);
            } else if matches!(self.entity_map.get(&id), Some(Entity::XpOrb(o)) if !o.base.removed) {
                self.orb_on_player_collision(id, p);
            } else if matches!(self.entity_map.get(&id), Some(Entity::Arrow(a)) if !a.base.removed) {
                self.arrow_on_player_collision(id, p);
            } else if matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if matches!(m.kind, crate::entity::MobKind::Slime | crate::entity::MobKind::MagmaCube) && !m.base.removed) {
                self.slime_on_player_collision(id, p);
            }
        }
    }

    /// `Entity.setSneaking(sneaking)`: flag 1.
    pub fn player_set_sneaking(p: &mut PlayerEntity, sneaking: bool) {
        if p.base.sneaking != sneaking {
            p.base.sneak_history.push(sneaking);
        }
        p.base.sneaking = sneaking;
    }

    /// `LivingEntity.setSprinting(sprinting)`: flag 3, and the sprinting speed boost (0.3, multiply total) removed if
    /// present, then added when sprinting (each change marks the attribute changed).
    pub fn player_set_sprinting(p: &mut PlayerEntity, sprinting: bool) {
        const ID: (i64, i64) = (0x662A6B8DDA3E4C1Cu64 as i64, 0x881396EA6097278Du64 as i64);
        p.base.sprinting = sprinting;
        if let Some(i) = p.living.speed_mods.iter().position(|m| m.id == ID) {
            p.living.speed_mods.remove(i);
            p.living.speed_dirty = true;
        }
        if sprinting {
            p.living.speed_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Sprinting speed boost"), amount: 0.3f32 as f64, operation: 2, id: ID });
            p.living.speed_dirty = true;
        }
    }

    /// `ItemEntity.onPlayerCollision(player)`: taken into the inventory once the pickup delay is over; the pop sound,
    /// `sendPickup` (the server sends the pickup and the menu's changes), removed when nothing is left.
    fn item_on_player_collision(&mut self, id: u64, p: &mut PlayerEntity) {
        let creative = p.abilities.creative_mode;
        let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) else { return };
        let count = it.stack.size;
        if it.pickup_delay != 0 {
            return;
        }
        if !p.inventory.add_item(&mut it.stack, creative) {
            // (`addItem` answers false when its last round added nothing, also after an earlier round filled a stack: the items that did go in
            // are in the inventory all the same, and count as picked up)
            let (taken_id, taken) = (it.stack.id, count - it.stack.size.max(0));
            self.bp_item_stat(p.base.id, crate::bp_ext::stats::PICKED_UP, taken_id, taken);
            return;
        }
        // the pickup achievements: mineWood, killCow, diamonds, blazeRod (after the item went in)
        let achievement = match it.stack.id {
            17 => Some(1),
            334 => Some(14),
            264 => Some(17),
            369 => Some(20),
            _ => None,
        };
        let pitch = ((it.random.next_float() - it.random.next_float()) * 0.7f32 + 1.0f32) * 2.0f32;
        let (x, y, z, nid, eye) = (it.base.x, it.base.y, it.base.z, it.base.network_id, it.base.eye_height);
        let gone = it.stack.size <= 0;
        // `bp_more_stats`: the items that went into the inventory (the rest of the stack stays on the ground)
        let (picked_id, picked) = (it.stack.id, count - it.stack.size.max(0));
        if let Some(a) = achievement {
            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + a, amount: 1 });
        }
        self.bp_item_stat(p.base.id, crate::bp_ext::stats::PICKED_UP, picked_id, picked);
        self.entity_notify(EntityEvent::Sound { name: "random.pop", x, y: y - eye as f64, z, volume: 0.2f32, pitch, except: None });
        // sendPickup: the item is not removed yet
        self.entity_notify(EntityEvent::Pickup { item: nid, player: p.base.id, count });
        self.pickup_snapshots.push(Box::new(p.clone()));
        if gone {
            if let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) {
                it.base.removed = true;
            }
        }
    }

    /// `PlayerEntity.tickNonRidingMovementRelatedStats(x, y, z)`: the distance statistics (local: counted by the client's body) and the
    /// fatigue they add (`addFatigue`: not when invulnerable).
    pub fn player_movement_stats(&mut self, p: &mut PlayerEntity, x: f64, y: f64, z: f64) {
        use crate::stats::{CM_CLIMB, CM_DIVEN, CM_FLOWN, CM_SWUM, CM_WALKED};
        // (riding: tickRidingRelatedStats instead)
        if p.base.vehicle.is_some() {
            return;
        }
        let round = |v: f32| -> i32 { (v + 0.5f32).floor() as i32 };
        let sqrt3 = crate::math_helper::sqrt_d(x * x + y * y + z * z);
        let sqrt2 = crate::math_helper::sqrt_d(x * x + z * z);
        let fatigue = |p: &mut PlayerEntity, amount: f32| {
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + amount).min(40.0f32);
            }
        };
        if self.player_submerged_in_water(p) {
            let n = round(sqrt3 * 100.0f32);
            if n > 0 {
                p.local_stat(CM_DIVEN, n);
                fatigue(p, 0.015f32 * n as f32 * 0.01f32);
            }
        } else if p.living.in_water {
            let n = round(sqrt2 * 100.0f32);
            if n > 0 {
                p.local_stat(CM_SWUM, n);
                fatigue(p, 0.015f32 * n as f32 * 0.01f32);
            }
        } else if self.is_climbing(&p.base, &p.living) {
            if y > 0.0 {
                // (int) Math.round(y * 100.0)
                p.local_stat(CM_CLIMB, (y * 100.0 + 0.5).floor() as i64 as i32);
            }
        } else if p.base.on_ground {
            let n = round(sqrt2 * 100.0f32);
            if n > 0 {
                // `bp_more_stats` (modern): the sprinting and the crouching metres are counted apart from the walked ones
                let stat = if !self.backports.is(mc_backports::Feature::MoreStats) {
                    CM_WALKED
                } else if p.base.sprinting {
                    crate::bp_ext::stats::CM_SPRINT
                } else if p.base.sneaking {
                    crate::bp_ext::stats::CM_CROUCH
                } else {
                    CM_WALKED
                };
                p.local_stat(stat, n);
                if p.base.sprinting {
                    fatigue(p, 0.099999994f32 * n as f32 * 0.01f32);
                } else {
                    fatigue(p, 0.01f32 * n as f32 * 0.01f32);
                }
            }
        } else {
            let n = round(sqrt2 * 100.0f32);
            if n > 25 {
                p.local_stat(CM_FLOWN, n);
            }
        }
    }

    /// `HungerManager.tick(player)`.
    fn hunger_tick(&mut self, p: &mut PlayerEntity) {
        let difficulty = self.difficulty;
        p.last_food_level = p.food_level;
        if p.exhaustion > 4.0f32 {
            p.exhaustion -= 4.0f32;
            if p.saturation > 0.0 {
                p.saturation = (p.saturation - 1.0f32).max(0.0);
            } else if difficulty > 0 {
                p.food_level = (p.food_level - 1).max(0);
            }
        }
        let needs_healing = p.living.health > 0.0 && p.living.health < p.living.max_health;
        if self.game_rules.get_bool("naturalRegeneration") && p.food_level >= 18 && needs_healing {
            p.starvation_timer += 1;
            if p.starvation_timer >= 80 {
                // heal(1), addExhaustion(3)
                p.living.set_health(crate::math_helper::clamp_f(p.living.health + 1.0f32, 0.0, p.living.max_health));
                p.exhaustion = (p.exhaustion + 3.0f32).min(40.0f32);
                p.starvation_timer = 0;
            }
        } else if p.food_level <= 0 {
            p.starvation_timer += 1;
            if p.starvation_timer >= 80 {
                if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 1.0 && difficulty >= 2 {
                    self.player_take_damage(p, super::mining::PlayerDamage::Starve, 1.0);
                }
                p.starvation_timer = 0;
            }
        } else {
            p.starvation_timer = 0;
        }
    }
}

impl PlayerEntity {
    /// The cape's follow-through (render state; no effect on the game).
    fn cape_tick(&mut self, x: f64, y: f64, z: f64) {
        let c = &mut self.cape;
        c[0] = c[3];
        c[1] = c[4];
        c[2] = c[5];
        let dx = x - c[3];
        let dy = y - c[4];
        let dz = z - c[5];
        let m = 10.0;
        if dx > m {
            c[0] = x;
            c[3] = x;
        }
        if dz > m {
            c[2] = z;
            c[5] = z;
        }
        if dy > m {
            c[1] = y;
            c[4] = y;
        }
        if dx < -m {
            c[0] = x;
            c[3] = x;
        }
        if dz < -m {
            c[2] = z;
            c[5] = z;
        }
        if dy < -m {
            c[1] = y;
            c[4] = y;
        }
        c[3] += dx * 0.25;
        c[5] += dz * 0.25;
        c[4] += dy * 0.25;
    }
}

/// `Block.BY_ID[id] != null`.
fn mc_block_exists(id: i32) -> bool {
    id > 0 && crate::block::by_id(id).is_some()
}
