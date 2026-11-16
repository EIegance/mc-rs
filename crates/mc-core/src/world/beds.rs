//! Beds (D125): `BedBlock` (placement, use, neighbour update, spawn point), `BedItem`, and the sleeping parts of
//! `PlayerEntity` / `ServerPlayerEntity` / `ServerWorld` (trySleep, wakeUp, the night skip).

use super::*;
use crate::entity::{Entity, PlayerEntity};
use crate::math_helper::floor_d;

/// `BedBlock.BED_OFFSETS`.
pub const BED_OFFSETS: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

/// `PlayerEntity.SleepAllowedStatus`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SleepStatus {
    Ok,
    NotPossibleHere,
    NotPossibleNow,
    TooFarAway,
    OtherProblem,
    NotSafe,
}

impl World {
    /// `BedBlock.updateState(world, x, y, z, occupied)`: bit 4 of the metadata (flags 4).
    pub fn bed_update_state(&mut self, x: i32, y: i32, z: i32, occupied: bool) {
        let mut m = self.get_block_metadata(x, y, z);
        if occupied {
            m |= 4;
        } else {
            m &= -5;
        }
        self.set_block_metadata(x, y, z, m, 4);
    }

    /// `BedBlock.getSpawnPoint(world, x, y, z, skip)`.
    pub fn bed_spawn_point(&mut self, x: i32, y: i32, z: i32, mut skip: i32) -> Option<(i32, i32, i32)> {
        let meta = self.get_block_metadata(x, y, z);
        let f = (meta & 3) as usize;
        for i in 0..=1 {
            let min_x = x - BED_OFFSETS[f][0] * i - 1;
            let min_z = z - BED_OFFSETS[f][1] * i - 1;
            for xx in min_x..=min_x + 2 {
                for zz in min_z..=min_z + 2 {
                    if self.has_solid_top(xx, y - 1, zz)
                        && !self.get_material(xx, y, zz).props().solid_blocking
                        && !self.get_material(xx, y + 1, zz).props().solid_blocking
                    {
                        if skip <= 0 {
                            return Some((xx, y, zz));
                        }
                        skip -= 1;
                    }
                }
            }
        }
        None
    }

    /// `BedBlock.neighborChanged`: a half whose other half is gone is removed (the foot drops the bed item).
    pub(super) fn bed_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let meta = self.get_block_metadata(x, y, z);
        let f = (meta & 3) as usize;
        if meta & 8 != 0 {
            if self.get_block(x - BED_OFFSETS[f][0], y, z - BED_OFFSETS[f][1]) != 26 {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        } else if self.get_block(x + BED_OFFSETS[f][0], y, z + BED_OFFSETS[f][1]) != 26 {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            self.drop_items(x, y, z, 26, meta);
        }
    }

    /// `BedItem.useOn` (on the server).
    pub fn bed_item_use_on(&mut self, p: &PlayerEntity, stack: &mut crate::item::ItemStack, x: i32, mut y: i32, z: i32, face: i32) -> bool {
        // (`if (world.isMultiplayer) return true;` comes first: the client's world leaves everything to the server)
        if self.is_multiplayer {
            return true;
        }
        if face != 1 {
            return false;
        }
        y += 1;
        let facing = floor_d((p.base.yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3;
        let (mut dx, mut dz) = (0, 0);
        if facing == 0 {
            dz = 1;
        }
        if facing == 1 {
            dx = -1;
        }
        if facing == 2 {
            dz = -1;
        }
        if facing == 3 {
            dx = 1;
        }
        // canUseItemOn x2: the abilities allow building
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.is_air(x, y, z) && self.is_air(x + dx, y, z + dz) && self.has_solid_top(x, y - 1, z) && self.has_solid_top(x + dx, y - 1, z + dz) {
            self.set_block_with_metadata(x, y, z, 26, facing, 3);
            if self.get_block(x, y, z) == 26 {
                self.set_block_with_metadata(x + dx, y, z + dz, 26, facing + 8, 3);
            }
            stack.size -= 1;
            true
        } else {
            false
        }
    }

    /// (sleeping, sleepingPos, sleepingTime) of the player `id` (`cur`, the player being worked on, is out of the map).
    #[allow(clippy::type_complexity)]
    fn player_sleeping_state(&self, id: u64, cur: Option<&PlayerEntity>) -> Option<(bool, Option<(i32, i32, i32)>, i32)> {
        if let Some(c) = cur {
            if c.base.id == id {
                return Some((c.living.sleeping, c.sleeping_pos, c.sleeping_time));
            }
        }
        match self.entity_map.get(&id) {
            Some(Entity::Player(q)) => Some((q.living.sleeping, q.sleeping_pos, q.sleeping_time)),
            _ => None,
        }
    }

    /// The world's list of player positions (random ticks, spawning read the live entities in the original) follows a
    /// player that was moved by something other than `PlayerManager.move`.
    pub fn sync_player_pos(&mut self, id: u64, pos: (f64, f64, f64)) {
        if let Some(i) = self.player_ids.iter().position(|&e| e == id) {
            self.players[i] = pos;
        }
    }

    /// [`World::sync_player_pos`] from the entity map.
    pub fn sync_player_pos_from_map(&mut self, id: u64) {
        if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
            let pos = (p.base.x, p.base.y, p.base.z);
            self.sync_player_pos(id, pos);
        }
    }

    /// `ServerWorld.updatePlayersSleepingStatus`.
    pub fn update_players_sleeping_status(&mut self, cur: Option<&PlayerEntity>) {
        let mut all = !self.player_ids.is_empty();
        for &id in &self.player_ids {
            let sleeping = self.player_sleeping_state(id, cur).is_some_and(|s| s.0);
            if !sleeping {
                all = false;
                break;
            }
        }
        self.all_players_sleeping = all;
    }

    /// `ServerWorld.canSkipNight`.
    pub fn can_skip_night(&self) -> bool {
        if self.all_players_sleeping {
            for &id in &self.player_ids {
                // isSleepingLongEnough
                if !self.player_sleeping_state(id, None).is_some_and(|s| s.0 && s.2 >= 100) {
                    return false;
                }
            }
            true
        } else {
            false
        }
    }

    /// `ServerWorld.wakeSleepingPlayers` (and `clearWeather`).
    pub fn wake_sleeping_players(&mut self) {
        self.all_players_sleeping = false;
        for id in self.player_ids.clone() {
            if self.player_sleeping_state(id, None).is_some_and(|s| s.0) {
                let mut e = self.entity_map.remove(&id).expect("the player entity");
                if let Entity::Player(p) = &mut e {
                    self.player_wake_up(p, false, false, true);
                }
                self.entity_map.insert(id, e);
            }
        }
        if self.weather_frozen() {
            // (`doWeatherCycle` false: the night's end does not clear the weather either)
            return;
        }
        self.weather.rain_time = 0;
        self.weather.raining = false;
        self.weather.thunder_time = 0;
        self.weather.thundering = false;
    }

    /// `BedBlock.use` (on the server, in the overworld).
    pub fn bed_use(&mut self, mut x: i32, y: i32, mut z: i32, p: &mut PlayerEntity) {
        let mut meta = self.get_block_metadata(x, y, z);
        if meta & 8 == 0 {
            let f = (meta & 3) as usize;
            x += BED_OFFSETS[f][0];
            z += BED_OFFSETS[f][1];
            if self.get_block(x, y, z) != 26 {
                return;
            }
            meta = self.get_block_metadata(x, y, z);
        }
        // `dimension.hasSpawnPoint() && getBiome(x, z) != HELL` (the overworld; a superflat one can have the biome Hell), at the head's cell
        if self.dimension != 0 || self.get_biome(x, z).id == crate::biome_layer::biome::HELL {
            // the bed explodes: both halves removed (flags 3), the blast at the foot's centre (the head's neighbour on the
            // facing side, whether or not it is a bed): power 5, with fire
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            let f = (meta & 3) as usize;
            let bx = x + BED_OFFSETS[f][0];
            let bz = z + BED_OFFSETS[f][1];
            if self.get_block(bx, y, bz) == 26 {
                self.set_block_with_metadata(bx, y, bz, 0, 0, 3);
            }
            // (the blast hurts the player too: he is put back among the entities for it)
            let id = p.base.id;
            self.entity_map.insert(id, Entity::Player(Box::new(p.clone())));
            self.explode_full(None, (bx as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (bz as f32 + 0.5f32) as f64, 5.0f32, true, true);
            if let Some(Entity::Player(q)) = self.entity_map.remove(&id) {
                *p = *q;
            }
            return;
        }
        if meta & 4 != 0 {
            let mut occupied = false;
            for &id in &self.player_ids {
                if let Some((true, Some(pos), _)) = self.player_sleeping_state(id, Some(p)) {
                    if pos == (x, y, z) {
                        occupied = true;
                    }
                }
            }
            if occupied {
                self.entity_notify(EntityEvent::Message { player: p.base.id, key: "tile.bed.occupied" });
                return;
            }
            self.bed_update_state(x, y, z, false);
        }
        match self.player_try_sleep(p, x, y, z) {
            SleepStatus::Ok => {
                self.bed_update_state(x, y, z, true);
                // `bp_more_stats`: slept in a bed, and the time since the last rest starts again
                self.bp_stat(p.base.id, crate::bp_ext::stats::SLEEP_IN_BED, 1);
                self.bp_stat(p.base.id, crate::bp_ext::stats::TIME_SINCE_REST, crate::bp_ext::stats::RESET);
            }
            SleepStatus::NotPossibleNow => self.entity_notify(EntityEvent::Message { player: p.base.id, key: "tile.bed.noSleep" }),
            SleepStatus::NotSafe => self.entity_notify(EntityEvent::Message { player: p.base.id, key: "tile.bed.notSafe" }),
            _ => {}
        }
    }

    /// The rest of `LivingEntity.tickPostDeath` for a server's player, after `PlayerEntity.remove()` closed its menus: the 20 `explode` puffs
    /// (drawn from the player's Random, kept for the client-side particle log as for any body going).
    pub fn player_finish_removal(&mut self, p: &mut PlayerEntity) {
        if let Some((id, pos, w, h)) = self.pending_player_puffs {
            if id == p.base.id {
                self.pending_player_puffs = None;
                let puffs = super::client_ticks::death_puffs(pos, w, h, &p.living.random);
                if self.log_client_particles || self.is_multiplayer {
                    self.client_particles.extend(puffs);
                }
            }
        }
    }

    /// The extension `announce-sleep` (not in 1.6.4): the `announceSleep` rule (default on) exists and a sleeper is announced in chat. Off, the
    /// rule is neither listed nor found (`/gamerule` has vanilla's nine) and nothing extra is sent.
    pub fn set_announce_sleep(&mut self, on: bool) {
        self.announce_sleep = on;
        if on {
            self.game_rules.unhide("announceSleep");
        } else {
            self.game_rules.hide("announceSleep");
        }
    }

    /// The `modern_commands` extension: the `doWeatherCycle` rule (default true) exists. Off, it is neither listed nor found and the weather cycles as in vanilla.
    pub fn set_weather_rule(&mut self, on: bool) {
        if on {
            self.game_rules.unhide("doWeatherCycle");
        } else {
            self.game_rules.hide("doWeatherCycle");
        }
    }

    /// `ServerPlayerEntity.trySleep(x, y, z)` (`PlayerEntity.trySleep` on the server, then the packets).
    pub fn player_try_sleep(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) -> SleepStatus {
        if p.living.sleeping || !p.living.is_alive(&p.base) {
            return SleepStatus::OtherProblem;
        }
        // (`!dimension.isNatural()` -> NOT_POSSIBLE_HERE: a bed outside the overworld explodes before this)
        assert!(self.dimension == 0, "sleeping outside the overworld is not ported");
        if self.ambient_darkness < 4 {
            return SleepStatus::NotPossibleNow;
        }
        if (p.base.x - x as f64).abs() > 3.0 || (p.base.y - y as f64).abs() > 2.0 || (p.base.z - z as f64).abs() > 3.0 {
            return SleepStatus::TooFarAway;
        }
        // `getEntitiesOfType(MonsterEntity.class, ..)`: every `MonsterEntity` (not the slimes, ghasts or the dragon, which only
        // implement `Monster`)
        let b = crate::entity::Aabb::new(x as f64 - 8.0, y as f64 - 5.0, z as f64 - 8.0, x as f64 + 8.0, y as f64 + 5.0, z as f64 + 8.0);
        for id in self.entities_in_box(None, &b) {
            if let Some(Entity::PathMob(m)) = self.entity_map.get(&id) {
                use crate::entity::MobKind as K;
                if matches!(
                    m.kind,
                    K::Zombie | K::Skeleton | K::Creeper | K::Spider | K::CaveSpider | K::Enderman | K::ZombiePigman | K::Silverfish | K::Witch | K::Blaze | K::Wither
                ) {
                    return SleepStatus::NotSafe;
                }
            }
        }
        self.player_sleep_core(p, x, y, z);
        self.update_players_sleeping_status(Some(p));
        // the PlayerSleepPacket to the trackers, the teleport (the entity is put where it already is), the packet again
        let (px, py, pz, yaw, pitch) = (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch);
        Self::update_position_and_angles(&mut p.base, &mut p.living, px, py, pz, yaw, pitch);
        self.sync_player_pos(p.base.id, (px, py, pz));
        self.entity_notify(EntityEvent::Sleep { player: p.base.id, x, y, z, px, py, pz, yaw: p.base.yaw, pitch: p.living.pitch });
        // extension `announce-sleep` (ours): the gamerule announceSleep (default on) and the chat lines, with the count of the overworld's players asleep
        if self.announce_sleep && self.game_rules.get_bool("announceSleep") {
            let total = self.player_ids.len() as i32;
            let sleeping = self.player_ids.iter().filter(|&&id| self.player_sleeping_state(id, Some(p)).is_some_and(|s| s.0)).count() as i32;
            self.entity_notify(EntityEvent::SleepAnnounce { player: p.base.id, sleeping, total });
        }
        SleepStatus::Ok
    }

    /// `ClientNetworkHandler.handlePlayerSleep` -> `PlayerEntity.trySleep(x, y, z)` on a client (`world.isMultiplayer`: none of the
    /// checks, no `updatePlayersSleepingStatus`): the player lies in the bed, the box 0.2 x 0.2.
    pub fn player_try_sleep_client(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) {
        assert!(self.is_multiplayer, "a client's trySleep is for a client world");
        self.player_sleep_core(p, x, y, z);
    }

    /// `PlayerEntity.trySleep` after its checks: off the vehicle, the size and eye height of a sleeper, the place on the pillow.
    fn player_sleep_core(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) {
        if p.base.vehicle.is_some() {
            if self.is_multiplayer {
                // PlayerEntity.startRiding(null) on a client: the vehicle forgets its rider (no dismount)
                if let Some(v) = p.base.vehicle {
                    if let Some(ve) = self.entity_map.get_mut(&v) {
                        ve.base_mut().rider = None;
                    }
                }
                p.base.riding_pitch_delta = 0.0;
                p.base.riding_yaw_delta = 0.0;
                p.base.vehicle = None;
            } else {
                self.player_start_riding(p, None);
            }
        }
        p.base.set_size(0.2f32, 0.2f32);
        p.base.eye_height = 0.2f32;
        // (`ClientChunkCache.hasChunk` is always true)
        if self.is_multiplayer || self.is_chunk_loaded_at(x >> 4, z >> 4) {
            let meta = self.get_block_metadata(x, y, z);
            let facing = meta & 3;
            let mut fx = 0.5f32;
            let mut fz = 0.5f32;
            match facing {
                0 => fz = 0.9f32,
                1 => fx = 0.1f32,
                2 => fz = 0.1f32,
                3 => fx = 0.9f32,
                _ => {}
            }
            p.base.set_position((x as f32 + fx) as f64, (y as f32 + 0.9375f32) as f64, (z as f32 + fz) as f64);
        } else {
            p.base.set_position((x as f32 + 0.5f32) as f64, (y as f32 + 0.9375f32) as f64, (z as f32 + 0.5f32) as f64);
        }
        p.living.sleeping = true;
        p.sleeping_time = 0;
        p.sleeping_pos = Some((x, y, z));
        p.base.velocity_x = 0.0;
        p.base.velocity_y = 0.0;
        p.base.velocity_z = 0.0;
    }

    /// `ServerPlayerEntity.wakeUp(resetSleepTimer, updateAllPlayersSleeping, setSpawnPoint)`.
    pub fn player_wake_up(&mut self, p: &mut PlayerEntity, reset_timer: bool, update_all: bool, set_spawn: bool) {
        if p.living.sleeping {
            self.entity_notify(EntityEvent::Animation { entity: p.base.network_id, action: 3 });
        }
        self.player_wake_up_core(p, reset_timer, update_all, set_spawn, 0.0f32);
        // networkHandler.teleport(x, y, z, yaw, pitch)
        let (px, py, pz, yaw, pitch) = (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch);
        Self::update_position_and_angles(&mut p.base, &mut p.living, px, py, pz, yaw, pitch);
        self.sync_player_pos(p.base.id, (px, py, pz));
        self.entity_notify(EntityEvent::Teleport { player: p.base.id, x: px, y: py, z: pz, yaw: p.base.yaw, pitch: p.living.pitch });
    }

    /// `PlayerEntity.readCustomNbt`'s end of a sleeper: `sleepingPos` is the block of the saved position, then
    /// `wakeUp(true, true, false)`. The player is only being read (no tracker entry, no network handler): there is nobody to tell,
    /// so only `PlayerEntity.wakeUp` runs - in the world the player object was made in (the overworld).
    pub fn player_read_asleep(&mut self, p: &mut PlayerEntity) {
        if !p.living.sleeping {
            return;
        }
        p.sleeping_pos = Some((p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
        self.player_wake_up_core(p, true, true, false, 0.0f32);
    }

    /// `ClientNetworkHandler.handleEntityAnimation` 3 -> `PlayerEntity.wakeUp(false, false, false)` on a client. `own`: the local
    /// player (`setEyeHeight` 1.62); a `RemoteClientPlayerEntity` has 0.
    pub fn player_wake_up_client(&mut self, p: &mut PlayerEntity, own: bool) {
        assert!(self.is_multiplayer, "a client's wakeUp is for a client world");
        self.player_wake_up_core(p, false, false, false, if own { 1.62f32 } else { 0.0f32 });
    }

    /// `PlayerEntity.wakeUp(resetSleepTimer, updateAllPlayersSleeping, setSpawnPoint)`; `eye_height` is what the class's
    /// `setEyeHeight()` gives (the server's player and a remote player 0, a client's own player 1.62).
    fn player_wake_up_core(&mut self, p: &mut PlayerEntity, reset_timer: bool, update_all: bool, set_spawn: bool, eye_height: f32) {
        // PlayerEntity.wakeUp: back to 0.6 x 1.8 (growing moves the box back by the width gained, after the first tick)
        let old = p.base.width;
        p.base.set_size(0.6f32, 1.8f32);
        if p.base.width > old && !p.base.first_tick && !self.is_multiplayer {
            let d = (old - p.base.width) as f64;
            self.player_move(p, d, 0.0, d);
        }
        // setEyeHeight()
        p.base.eye_height = eye_height;
        if let Some((bx, by, bz)) = p.sleeping_pos {
            if self.get_block(bx, by, bz) == 26 {
                self.bed_update_state(bx, by, bz, false);
                let (sx, sy, sz) = self.bed_spawn_point(bx, by, bz, 0).unwrap_or((bx, by + 1, bz));
                let eye = p.base.eye_height;
                p.base.set_position((sx as f32 + 0.5f32) as f64, ((sy as f32 + eye) + 0.1f32) as f64, (sz as f32 + 0.5f32) as f64);
            }
        }
        p.living.sleeping = false;
        if update_all && !self.is_multiplayer {
            self.update_players_sleeping_status(Some(p));
        }
        p.sleeping_time = if reset_timer { 0 } else { 100 };
        if set_spawn {
            // setSpawnPoint(sleepingPos, false)
            p.spawn_point = p.sleeping_pos;
            p.respawn_forced = false;
            if let Some(at) = p.sleeping_pos {
                self.vox_note_spawn_bed(at);
            }
        }
    }
}
