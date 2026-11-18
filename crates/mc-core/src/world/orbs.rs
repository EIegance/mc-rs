//! Experience orbs (`ExperienceOrbEntity.tick` with `Entity.baseTick`), bug-for-bug: gravity 0.03, lava bounces, `pushAwayFrom`
//! out of full cubes (without setting `noClip`, unlike items), the nearest player within 8 looked up again only when
//! `lastTargetUpdateTick < renderTicks - 20 + networkId % 100`, the pull towards the player's eyes, `Entity.move`,
//! ground friction, the -0.9 bounce, the 6000-tick despawn; picked up by a player (`onPlayerCollision`:
//! `xpCooldown`, the orb sound, `sendPickup`, `increaseXp` with its level arithmetic).

use super::*;
use crate::entity::{Entity, PlayerEntity, XpOrbEntity};
use crate::math_helper::floor_d;

/// A player a client knows (`World.players` of the client: its own and the remote ones, in that order): the id, where it is and
/// `getEyeHeight()` (0.12 for the local player, 1.82 for a `RemoteClientPlayerEntity`).
#[derive(Clone, Copy, Debug)]
pub struct OrbPlayer {
    pub id: u64,
    pub pos: (f64, f64, f64),
    pub eye: f32,
}

impl World {
    /// What `Entity.move` did to an orb on the way (as `item_move_after`): true when its tick ends (the end portal).
    pub(super) fn orb_move_after(&mut self, o: &mut XpOrbEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) -> bool {
        for op in damage {
            if op == crate::entity::HazardOp::Portal {
                // PortalBlock.onEntityCollision
                o.base.on_portal_block_collision(lx, lz);
                continue;
            }
            if op == crate::entity::HazardOp::EndPortal {
                // (`Entity.changeDimension` is `!world.isClient`: a client's orb stays where it is until the server's packet)
                if self.remote_mob_move {
                    continue;
                }
                // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1): in the End the orb goes to the overworld's spawn,
                // elsewhere to the End (the rest of this object's tick is thrown away)
                self.queue_end_portal_change(Entity::XpOrb(o.clone()));
                o.base.removed = true;
                return true;
            }
            super::items::small_take_damage(&mut o.base, &mut o.health, 1.0);
        }
        if fizz {
            let pitch = 1.6f32 + (o.random.next_float() - o.random.next_float()) * 0.4f32;
            self.orb_sound(o, "random.fizz", 0.7f32, pitch);
        }
        false
    }

    /// `ExperienceOrbEntity.tick` on a client for an orb the server told about (packet 26): the same method as the server runs - there
    /// is no `isMultiplayer` branch in it - over the client's players. Its sounds are silent: `Entity.playSound` is `World.playSound(entity,
    /// ...)`, which only calls the client's (empty) listener, and what is heard is the server's packet. No dimension change (that is the
    /// server's), no block reacts to it (`remote_mob_move`); the pickup is `onPlayerCollision`'s `!isMultiplayer` branch, the server's. The
    /// server's position packets set the orb right.
    pub fn client_orb_tick(&mut self, o: &mut XpOrbEntity, players: &[OrbPlayer]) {
        let remote = self.remote_mob_move;
        self.remote_mob_move = true;
        // (the portal step of `Entity.baseTick` is the server's)
        self.portal_resume = true;
        self.orb_tick_in(o, Some(players));
        self.remote_mob_move = remote;
        self.pending_transfers.clear();
    }

    /// `ExperienceOrbEntity.tick` on the server.
    pub(super) fn orb_tick(&mut self, o: &mut XpOrbEntity) {
        self.orb_tick_in(o, None);
    }

    /// `ExperienceOrbEntity.tick`; `players` are the client's players (None: the server's, looked up in the entity map).
    fn orb_tick_in(&mut self, o: &mut XpOrbEntity, players: Option<&[OrbPlayer]>) {
        let (lx, lz) = (o.base.x, o.base.z);
        if self.small_base_tick(&mut o.base, &mut o.health) {
            // Entity.changeDimension: the orb as it is now goes over, this one is removed
            self.queue_dimension_change(Entity::XpOrb(o.clone()));
            o.base.removed = true;
            return;
        }
        self.portal_resume = false;
        if o.pickup_delay > 0 {
            o.pickup_delay -= 1;
        }
        o.base.velocity_y -= 0.03f32 as f64;
        if self.get_material(floor_d(o.base.x), floor_d(o.base.y), floor_d(o.base.z)) == Material::Lava {
            o.base.velocity_y = 0.2f32 as f64;
            o.base.velocity_x = ((o.random.next_float() - o.random.next_float()) * 0.2f32) as f64;
            o.base.velocity_z = ((o.random.next_float() - o.random.next_float()) * 0.2f32) as f64;
            let pitch = 2.0f32 + o.random.next_float() * 0.4f32;
            self.orb_sound(o, "random.fizz", 0.4f32, pitch);
        }
        let mid_y = (o.base.shape.min_y + o.base.shape.max_y) / 2.0;
        let (x, z) = (o.base.x, o.base.z);
        self.push_away_from(&mut o.base, &mut o.random, x, mid_y, z);
        let range = 8.0f64;
        if o.last_target_tick < o.render_ticks - 20 + o.base.network_id % 100 {
            let keep = match o.igniter {
                Some(id) => {
                    let (px, py, pz) = self.orb_igniter_position(o, id, players);
                    let (dx, dy, dz) = (px - o.base.x, py - o.base.y, pz - o.base.z);
                    dx * dx + dy * dy + dz * dz <= range * range
                }
                None => false,
            };
            if !keep {
                o.igniter = match players {
                    None => self.nearest_player(o.base.x, o.base.y, o.base.z, range),
                    Some(ps) => Self::nearest_of(ps, o.base.x, o.base.y, o.base.z, range),
                };
            }
            o.last_target_tick = o.render_ticks;
        }
        if let Some(id) = o.igniter {
            let (px, py, pz) = self.orb_igniter_position(o, id, players);
            if let Some(p) = players.and_then(|ps| ps.iter().find(|p| p.id == id)) {
                o.igniter_eye = p.eye;
            }
            let dx = (px - o.base.x) / range;
            let dy = (py + o.igniter_eye as f64 - o.base.y) / range;
            let dz = (pz - o.base.z) / range;
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            let mut pull = 1.0 - d;
            if pull > 0.0 {
                pull *= pull;
                o.base.velocity_x += dx / d * pull * 0.1;
                o.base.velocity_y += dy / d * pull * 0.1;
                o.base.velocity_z += dz / d * pull * 0.1;
            }
        }
        let (vx, vy, vz) = (o.base.velocity_x, o.base.velocity_y, o.base.velocity_z);
        let (damage, fizz) = self.move_entity_ex(&mut o.base, vx, vy, vz, false, true);
        if self.orb_move_after(o, damage, fizz, lx, lz) {
            return;
        }
        self.orb_tick_rest(o);
    }

    /// `ExperienceOrbEntity.tick` after its `move`: the friction, the bounce, the ages. It also runs on the removed old orb in the
    /// destination of an end portal ([`World::end_portal_tail`]).
    pub(super) fn orb_tick_rest(&mut self, o: &mut XpOrbEntity) {
        let mut f = 0.98f32;
        if o.base.on_ground {
            f = 0.58800006f32;
            let below = self.get_block(floor_d(o.base.x), floor_d(o.base.shape.min_y) - 1, floor_d(o.base.z));
            if below > 0 {
                f = block::by_id(below).expect("registered").slipperiness * 0.98f32;
            }
        }
        o.base.velocity_x *= f as f64;
        o.base.velocity_y *= 0.98f32 as f64;
        o.base.velocity_z *= f as f64;
        if o.base.on_ground {
            o.base.velocity_y *= -0.9f32 as f64;
        }
        o.render_ticks += 1;
        o.age += 1;
        if o.age >= 6000 {
            o.base.removed = true;
        }
    }

    /// `Entity.playSound(name, volume, pitch)` of an orb: `World.playSound(entity, ...)`, heard by every player on the server. On a
    /// client it is silent (the caller still made the draws for the pitch): the listener is empty, the server's packet is what is heard.
    fn orb_sound(&mut self, o: &XpOrbEntity, name: &'static str, volume: f32, pitch: f32) {
        if self.remote_mob_move {
            return;
        }
        let (x, y, z) = (o.base.x, o.base.y - o.base.eye_height as f64, o.base.z);
        self.entity_notify(EntityEvent::Sound { name, x, y, z, volume, pitch, except: None });
    }

    /// The igniter's position on the client: where the player table has it now, or where it was last seen.
    fn orb_igniter_position(&self, o: &mut XpOrbEntity, id: u64, players: Option<&[OrbPlayer]>) -> (f64, f64, f64) {
        match players {
            None => self.igniter_position(o, id),
            Some(ps) => {
                if let Some(p) = ps.iter().find(|p| p.id == id) {
                    o.igniter_pos = p.pos;
                }
                o.igniter_pos
            }
        }
    }

    /// `World.getNearestPlayer(x, y, z, range)` over the client's players.
    fn nearest_of(players: &[OrbPlayer], x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        let mut best = -1.0f64;
        let mut found = None;
        for p in players {
            let (dx, dy, dz) = (p.pos.0 - x, p.pos.1 - y, p.pos.2 - z);
            let d = dx * dx + dy * dy + dz * dz;
            if (range < 0.0 || d < range * range) && (best == -1.0 || d < best) {
                best = d;
                found = Some(p.id);
            }
        }
        found
    }

    /// The igniter's position: the player's now, or where it was last seen.
    fn igniter_position(&self, o: &mut XpOrbEntity, id: u64) -> (f64, f64, f64) {
        if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
            o.igniter_pos = (p.base.x, p.base.y, p.base.z);
        } else if let Some(&pos) = self.removed_positions.get(&id) {
            // (the object of a player that is gone: where it was, or where the server last teleported it)
            o.igniter_pos = pos;
        }
        o.igniter_pos
    }

    /// `World.getNearestPlayer(x, y, z, range)`: the first player strictly nearest, within the range (negative: any).
    pub fn nearest_player(&self, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        self.nearest_player_where(x, y, z, range, false)
    }

    /// [`Self::nearest_player`] for the VOX shows: a spectator is nobody's audience (the other players cannot see him, so a villager that
    /// starts a beat, a chat or a moment for him acts for empty air). The vanilla callers keep `nearest_player`.
    pub fn nearest_audience(&self, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        self.nearest_player_where(x, y, z, range, true)
    }

    fn nearest_player_where(&self, x: f64, y: f64, z: f64, range: f64, skip_spectators: bool) -> Option<u64> {
        let mut best = -1.0f64;
        let mut found = None;
        for &id in &self.player_ids {
            let Some(Entity::Player(p)) = self.entity_map.get(&id) else { continue };
            if skip_spectators && p.is_spectator() {
                continue;
            }
            let (dx, dy, dz) = (p.base.x - x, p.base.y - y, p.base.z - z);
            let d = dx * dx + dy * dy + dz * dz;
            if (range < 0.0 || d < range * range) && (best == -1.0 || d < best) {
                best = d;
                found = Some(id);
            }
        }
        found
    }

    /// `ExperienceOrbEntity.onPlayerCollision(player)`: once the pickup delay and the player's `xpCooldown` are over,
    /// the cooldown is 2, the orb sound (its own Random), `sendPickup(orb, 1)`, the experience, and it is removed.
    pub(super) fn orb_on_player_collision(&mut self, id: u64, p: &mut PlayerEntity) {
        let Some(Entity::XpOrb(o)) = self.entity_map.get_mut(&id) else { return };
        if o.pickup_delay != 0 || p.xp_cooldown != 0 {
            return;
        }
        p.xp_cooldown = 2;
        let pitch = 0.5f32 * ((o.random.next_float() - o.random.next_float()) * 0.7f32 + 1.8f32);
        let (x, y, z, nid, xp) = (o.base.x, o.base.y - o.base.eye_height as f64, o.base.z, o.base.network_id, o.xp);
        self.entity_notify(EntityEvent::Sound { name: "random.orb", x, y, z, volume: 0.1f32, pitch, except: None });
        self.entity_notify(EntityEvent::Pickup { item: nid, player: p.base.id, count: 1 });
        self.pickup_snapshots.push(Box::new(p.clone()));
        self.player_increase_xp(p, xp);
        if let Some(Entity::XpOrb(o)) = self.entity_map.get_mut(&id) {
            o.base.removed = true;
        }
    }

    /// `PlayerEntity.increaseXp(amount)`: the score (synced data 18), the total (capped at `Integer.MAX_VALUE`), the
    /// progress in float steps of the level's size, a level for each whole one.
    pub fn player_increase_xp(&mut self, p: &mut PlayerEntity, amount: i32) {
        p.score = p.score.wrapping_add(amount);
        let mut amount = amount;
        let room = i32::MAX - p.xp;
        if amount > room {
            amount = room;
        }
        p.xp_progress += amount as f32 / next_level_xp(p.xp_level) as f32;
        p.xp = p.xp.wrapping_add(amount);
        while p.xp_progress >= 1.0f32 {
            p.xp_progress = (p.xp_progress - 1.0f32) * next_level_xp(p.xp_level) as f32;
            self.player_add_levels(p, 1);
            p.xp_progress /= next_level_xp(p.xp_level) as f32;
        }
    }

    /// `PlayerEntity.addXp(levels)` (`addExperienceLevel`): below 0 everything is reset; every fifth level gained
    /// plays the level-up sound (at most every 100 ticks).
    pub fn player_add_levels(&mut self, p: &mut PlayerEntity, levels: i32) {
        p.xp_level += levels;
        if p.xp_level < 0 {
            p.xp_level = 0;
            p.xp_progress = 0.0;
            p.xp = 0;
        }
        if levels > 0 && p.xp_level % 5 == 0 && (p.last_xp_sound_time as f32) < p.base.ticks as f32 - 100.0f32 {
            let v = if p.xp_level > 30 { 1.0f32 } else { p.xp_level as f32 / 30.0f32 };
            let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.levelup", x, y, z, volume: v * 0.75f32, pitch: 1.0f32, except: None });
            p.last_xp_sound_time = p.base.ticks;
        }
    }
}

/// `PlayerEntity.getNextLevelExperience()`.
fn next_level_xp(level: i32) -> i32 {
    if level >= 30 {
        62 + (level - 30) * 7
    } else if level >= 15 {
        17 + (level - 15) * 3
    } else {
        17
    }
}
