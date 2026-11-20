//! A player walking through a nether portal: `Entity.baseTick`'s portal step calls `ServerPlayerEntity.changeDimension`
//! (in the middle of `tickPlayer`, so the rest of that tick runs in the new world), which is
//! `PlayerManager.changeDimension(player, dimension)`: the respawn packet, the entity leaving the old world and joining
//! the new one at the coordinates scaled by 8 (the `PortalForcer` then finds or builds a portal there), the chunk map
//! following, the teleport, the world's time, the menu, the status effects.
//!
//! The port runs the portal step at the start of `server_tick_player` (nothing before it in `tickPlayer` touches the
//! world when the player is neither eating nor sleeping) and carries on in the other world: [`Net::swap_world`] puts the
//! destination into the caller's `world`.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::world::World;
use mc_net::packets::{GameMode, PlayerRespawn};

impl Net {
    /// Whether the player's base tick would call `changeDimension` this tick (see `World::portal_step`).
    pub(crate) fn portal_due(p: &PlayerEntity, nether_allowed: bool) -> bool {
        let max = if p.abilities.invulnerable { 0 } else { 80 };
        // (`vehicle == null && portalTime++ >= max`: a rider does not count up; `allow-nether=false`: never)
        nether_allowed && p.base.in_portal && p.base.vehicle.is_none() && p.base.portal_time >= max
    }

    /// The portal step of `Entity.baseTick` when it changes the player's dimension: the counters, then the transfer; the
    /// base tick that follows (in the destination) skips its own step.
    pub(crate) fn portal_travel(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        let from = world.dimension;
        let to = if from == -1 { 0 } else { -1 };
        assert!(self.has_dimension(world, -1), "the Nether is not enabled: a portal was used");
        let change = with_player(world, eid, |_w, p| {
            let invulnerable = p.abilities.invulnerable;
            World::portal_step(&mut p.base, invulnerable, true)
        });
        assert!(change, "the portal step was due");
        self.change_dimension(world, idx, to);
        // the base tick of the rest of tickPlayer has had its portal step
        world.portal_step_done = true;
    }

    /// `EndPortalBlock.onEntityCollision` for a player, carried out after the move that touched the block: `changeDimension(1)`.
    pub(crate) fn end_portal_travel(&mut self, world: &mut World, idx: usize) {
        if world.dimension == 1 {
            // EndPortalBlock.onEntityCollision in the End: the way out
            // (ServerPlayerEntity.changeDimension has no guard: touching the portal again does it all again)
            self.leave_the_end(world, idx);
            return;
        }
        assert!(self.has_dimension(world, 1), "the End is not enabled: a portal was used");
        self.change_dimension(world, idx, 1);
    }

    /// `ServerPlayerEntity.changeDimension(1)` of a player already in the End (the exit portal): the achievement, the player
    /// removed from the world (`removeEntity`: flagged, off the world's player list) and the credits' game event; the client
    /// answers with a respawn request.
    fn leave_the_end(&mut self, world: &mut World, idx: usize) {
        let tick = self.ticks;
        let eid = self.players[idx].eid;
        self.send(idx, tick, &mc_net::packets_gen::Stat { statId: 5242880 + 23, value: 1 });
        self.announce_achievement(world, idx, 5242880 + 23);
        if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.removed = true;
        }
        // `World.removeEntity(player)` is `entity.remove()` first: `PlayerEntity.remove()` closes the menus at once (the cursor stack and the
        // crafting grid fall as items where the player stands, a chest's viewer count goes down)
        self.player_removed_menus(world, idx);
        if let Some(k) = world.player_ids.iter().position(|&e| e == eid) {
            world.players.remove(k);
            world.player_ids.remove(k);
        }
        world.update_players_sleeping_status(None);
        self.players[idx].leaving_the_end = true;
        self.send(idx, tick, &mc_net::packets_gen::GameEvent { event: 4, data: 0 });
    }

    /// `ServerPlayerEntity.changeDimension(dimension)` (the Nether, the overworld and, from the overworld, the End).
    pub(crate) fn change_dimension(&mut self, world: &mut World, idx: usize, to: i32) {
        let tick = self.ticks;
        let from = world.dimension;
        assert!(matches!((from, to), (0, -1) | (-1, 0) | (0, 1) | (1, -1) | (-1, 1)), "changing dimension from {from} to {to} is not ported");
        let old = self.players[idx].eid;
        let nid = self.players[idx].network_id;
        self.drain_entity_events(world);
        if from == 0 && to == 1 {
            // incrementStat(Achievements.ENTER_THE_END), then the client is moved to the End's forced spawn point (100, 50, 0)
            // before the respawn packet: networkHandler.teleport(x, y, z, 0, 0)
            self.send(idx, tick, &mc_net::packets_gen::Stat { statId: 5242880 + 22, value: 1 });
            self.announce_achievement(world, idx, 5242880 + 22);
            self.handler_teleport(world, idx, 100.0, 50.0, 0.0, 0.0, 0.0);
        } else {
            // incrementStat(Achievements.ENTER_THE_NETHER): also for the way back (vanilla's else branch)
            self.send(idx, tick, &mc_net::packets_gen::Stat { statId: 5242880 + 18, value: 1 });
            self.announce_achievement(world, idx, 5242880 + 18);
        }
        // an open window stays open (its container is in the world the player left)
        if self.players[idx].open_id != 0 && self.players[idx].menu_dim.is_none_or(|(id, _)| id != self.players[idx].open_id) {
            self.players[idx].menu_dim = Some((self.players[idx].open_id, from));
        }
        // PlayerManager.changeDimension(player, dimension)
        let game_mode = match &world.entity_map[&old] {
            Entity::Player(p) => p.game_mode,
            _ => unreachable!(),
        };
        // (the difficulty is the old world's; the height `getHeight()` is 256 in every dimension)
        self.send(idx, tick, &PlayerRespawn { dimension: to, difficulty: world.difficulty, worldHeight: 256, gameMode: Some(GameMode::by_id(game_mode)), generatorType: Some(self.generator_type()) });
        // (the packet is on the connection's queue now, and the client reads it while this tick goes on with the portal search and the chunks it
        // generates: it switches worlds and shows the downloading screen at once, not when the whole tick is done - P7-1)
        self.flush_now(idx);
        // removeEntityNow(player) in the old world: `PlayerEntity.remove()` closes the player's menu and the open window (the cursor and the
        // crafting grid are dropped there, a chest's viewer count goes down: the window stays open as far as the player knows)
        self.player_removed_menus(world, idx);
        // (the trackers forget it, the others are told), and onChangedDimension's first half: the old chunk map lets go of the player
        self.carry_tracking = true;
        self.on_entity_removed(world, old);
        self.carry_tracking = false;
        self.chunk_map_remove_player(world, old);
        if let Some(k) = world.player_ids.iter().position(|&e| e == old) {
            world.players.remove(k);
            world.player_ids.remove(k);
        }
        world.update_players_sleeping_status(None);
        let mut p = match world.remove_entity_now(old) {
            Some(Entity::Player(p)) => p,
            _ => unreachable!("the player entity"),
        };
        p.base.removed = false;
        // PlayerManager.changeDimension(entity, ...): `entity.dimension` is already the destination, whose x and z are
        // the old ones divided by 8 (into the Nether) or multiplied by 8; the old world's `tickEntity(entity, false)`
        // (its chunk bookkeeping: not modelled, the entity is in no list of it)
        let alive = !p.base.removed && p.living.health > 0.0;
        let (ox, oy, oz, oyaw) = (p.base.x, p.base.y, p.base.z, p.base.yaw);
        let (nx, y, nz, yaw) = match to {
            // the End: the forced spawn point (`entity.y = 50`), facing 90
            1 => (100.0, 50.0, 0.0, 90.0f32),
            -1 => (ox / 8.0, p.base.y, oz / 8.0, p.base.yaw),
            _ => (ox * 8.0, p.base.y, oz * 8.0, p.base.yaw),
        };
        let pitch = p.living.pitch;
        World::set_position_and_angles(&mut p.base, &mut p.living, nx, y, nz, yaw, pitch);
        // (the mobs of this world that hold the player see the same object, alive, at the new coordinates)
        world.ghost_changed_dimension(old, (nx, y, nz));
        // the placing: the destination takes the player (the coordinates clamped as ints), its forcer finds or builds a portal
        let cx = (nx as i32).clamp(-29999872, 29999872) as f64;
        let cz = (nz as i32).clamp(-29999872, 29999872) as f64;
        self.swap_to(world, to);
        p.base.dimension = to;
        let (px, py, pz) = (p.base.x, p.base.y, p.base.z);
        let new_eid;
        // (`entity.isAlive()`: a dead player - health 0, not yet respawned - is not placed either: the same skipped branch)
        if from == 1 || !alive {
            // `PlayerManager.changeDimension(entity, dimension, ..)` is given the OLD dimension: `dimension != 1` is false for a
            // player leaving the End by a nether portal block, so the placing (`toWorld.addEntity`, the forcer) is skipped and
            // only `entity.setWorld(toWorld)` follows: the player is in no entity list of the Nether, no tracker knows it, and
            // `World.playerEntities` lacks it, yet its world is the Nether (the chunk map takes it, its handler ticks it)
            new_eid = world.add_limbo_player_entity(Entity::Player(p));
            self.players[idx].eid = new_eid;
            self.players[idx].dim = to;
            world.map_player_moved(old, new_eid);
        } else {
            new_eid = world.add_player_entity(Entity::Player(p));
            world.players.push((px, py, pz));
            world.player_ids.push(new_eid);
            world.update_players_sleeping_status(None);
            self.players[idx].eid = new_eid;
            self.players[idx].dim = to;
            world.map_player_moved(old, new_eid);
            // (notifyEntityAdded: the destination's tracker takes the player on, at the unclamped position)
            self.drain_entity_events(world);
            with_player(world, new_eid, |_w, p| {
                let (y, yaw, pitch) = (p.base.y, p.base.yaw, p.living.pitch);
                World::set_position_and_angles(&mut p.base, &mut p.living, cx, y, cz, yaw, pitch);
            });
            world.tick_entity_unforced(new_eid);
            with_player(world, new_eid, |w, p| w.portal_on_dimension_changed(p, ox, oy, oz, oyaw));
            self.drain_entity_events(world);
        }
        // the extension `fix-traveller-position`: the watchers the spawn packet reached get the placed position (a limbo player has no
        // tracker entry here: the `else` branch above is the placed one)
        if from != 1 && alive && self.fix_traveller_position {
            self.tracker_sync_placed_player(world, nid);
        }
        // onChangedDimension's second half: the new chunk map takes the player, the chunk it stands in is loaded
        let (x, y, z, yaw, pitch) = match &world.entity_map[&new_eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        if let Some(k) = world.player_ids.iter().position(|&e| e == new_eid) {
            world.players[k] = (x, y, z);
        }
        self.chunk_map_add_player(world, new_eid, x, z);
        self.players[idx].tracked_x = x;
        self.players[idx].tracked_z = z;
        world.load_chunk((x as i32) >> 4, (z as i32) >> 4);
        // networkHandler.teleport, sendWorldInfo, sendPlayerInfo, the status effects
        self.handler_teleport(world, idx, x, y, z, yaw, pitch);
        self.send_world_info(world, idx, tick);
        // (sendPlayerInfo: `setMenu(playerMenu)` - the PLAYER menu's contents, window 0, whatever window the player has open)
        self.send_player_menu_contents(world, idx);
        let slot = match &world.entity_map[&new_eid] {
            Entity::Player(p) => p.selected_slot,
            _ => unreachable!(),
        };
        self.send(idx, tick, &mc_net::packets_gen::SelectSlot { slot });
        let fx: Vec<_> = match &world.entity_map[&new_eid] {
            Entity::Player(p) => p.living.effects.values().map(crate::tracker::effect_packet_of(nid)).collect(),
            _ => unreachable!(),
        };
        for pkt in fx {
            self.send(idx, tick, &pkt);
        }
        // ServerPlayerEntity.changeDimension's tail: the client is told health, food and experience again
        let sp = &mut self.players[idx];
        sp.last_sent_xp = -1;
        sp.last_health = -1.0;
        sp.last_hunger = -1;
        self.drain_entity_events(world);
    }
}

impl Net {
    /// What `Entity.changeDimension` did to the mobs and items whose base tick called it during the tick of `world` (its
    /// `pending_transfers`): `PlayerManager.changeDimension(entity, ...)` in the middle of the entity's tick, here right after
    /// the world's entities have ticked. The entity goes into the destination (the object itself when its chunk there is
    /// loaded: it is announced and removed at the destination's next removal pass), a copy made from its NBT is added after
    /// the `PortalForcer` has placed it, and the original is removed.
    pub(crate) fn process_transfers(&mut self, world: &mut World) {
        // (`ServerPlayerEntity.tick`'s idle kick, carried out once the world's entities have ticked)
        for eid in std::mem::take(&mut self.idle_kicks) {
            if let Some(idx) = self.players.iter().position(|p| p.eid == eid) {
                self.disconnect(world, idx, "You have been idle for too long!");
            }
        }
        let pending = std::mem::take(&mut world.pending_transfers);
        for (old, to) in pending {
            self.transfer_entity(world, old, to);
        }
    }

    /// `Entity.changeDimension(1)` of an item or an experience orb in the End (the exit portal): `PlayerManager.changeDimension`
    /// puts the object at the overworld's spawn point in the End and does not add it to the destination; a new entity made from its
    /// NBT is placed on the overworld's surface at the spawn point and added there, and the old one is removed.
    fn transfer_from_end(&mut self, world: &mut World, mut old: Entity, reserved: Option<PortalCopy>) {
        assert!(self.has_dimension(world, 0), "the overworld exists");
        let spawn = self.with_dimension(world, 0, |w| w.spawn_point);
        old.base_mut().removed = false;
        // (`Entity.changeDimension` leaves `dimension` 0 here: the "from the overworld" branch scales x and z by 8 and keeps the
        // yaw; the entity stays in the End, so it is not unobservable only through the NBT copy made from it)
        let (ox, oy, oz, oyaw) = (old.base().x, old.base().y, old.base().z, old.base().yaw);
        Self::place_any(&mut old, ox * 8.0, oy, oz * 8.0, oyaw);
        // (an entity with no registry key - a fishing bobber - has no copy: no surface height is read either)
        let nbt = mc_core::entity_nbt::write_entity(&old);
        old.base_mut().removed = true;
        self.swap_to(world, 0);
        if let Some(nbt) = nbt {
            let surface = world.get_surface_height(spawn.0, spawn.2);
            let mut new = world.read_portal_copy(reserved, &nbt).expect("the entity reads back");
            new.base_mut().portal_cooldown = old.base().portal_cooldown;
            new.base_mut().facing = old.base().facing;
            let yaw = new.base().yaw;
            Self::place_any(&mut new, spawn.0 as f64, surface as f64, spawn.2 as f64, yaw);
            world.add_existing_entity(new);
        }
        // the rest of the old object's move goes on in the overworld (`setWorld`), at the scaled position, where it is not listed
        old.base_mut().id = u64::MAX;
        world.end_portal_tail(&mut old);
        self.drain_entity_events(world);
        self.swap_to(world, 1);
    }

    /// Runs `f` on dimension `dim` (in the slot or waiting).
    pub(crate) fn with_dimension<R>(&mut self, world: &mut World, dim: i32, f: impl FnOnce(&mut World) -> R) -> R {
        if world.dimension == dim {
            f(world)
        } else {
            f(&mut self.others.iter_mut().find(|o| o.world.dimension == dim).expect("the dimension exists").world)
        }
    }

    /// `Entity.setPositionAndAngles(x, y, z, yaw, pitch 0)` of an entity carried over.
    fn place_any(e: &mut Entity, x: f64, y: f64, z: f64, yaw: f32) {
        e.place_at(x, y, z, yaw, 0.0);
    }

    /// `Entity.changeDimension(1)` of an entity in the overworld or the Nether that touched an end portal block: `PlayerManager.changeDimension`
    /// puts it at the End's forced spawn point (100, 50, 0) facing 90 (`entity.y = 50` first), adds it to the End (where its chunk is
    /// loaded), puts it there again (`entity.y` is now 50 plus its yOffset: the second `setPositionAndAngles` adds the offset
    /// again), and the End's `PortalForcer` builds the 5 x 5 obsidian platform under it and places it; a copy made from its NBT
    /// is added and the original is removed. What was left of its tick is not run.
    fn transfer_to_end(&mut self, world: &mut World, mut old: Entity, reserved: Option<PortalCopy>) {
        assert!(self.has_dimension(world, 1), "the End is not enabled: an end portal block was used");
        assert!(!old.base().removed, "a dead entity changing dimension is not ported: {}", format!("{old:?}").chars().take(60).collect::<String>());
        // (a mob dying is not `isAlive()`: it is neither added to the End nor placed by its forcer, only copied)
        let alive = Self::entity_alive(&old);
        let (orig_id, move_only) = (old.base().id, old.base().move_only_tail);
        let from = world.dimension;
        let (ox, oy, oz, oyaw) = (old.base().x, old.base().y, old.base().z, old.base().yaw);
        old.base_mut().y = 50.0;
        old.place_at(100.0, 50.0, 0.0, 90.0, 0.0);
        self.swap_to(world, 1);
        // toWorld.addEntity(entity): where its chunk is loaded; announced at (100, 50 + yOffset, 0)
        let added = if alive { world.add_existing_entity(old.clone()) } else { None };
        self.drain_entity_events(world);
        if let Some(id) = added {
            old = world.entity_map.remove(&id).expect("the entity just added");
        }
        if alive {
            let (y, yaw, pitch) = (old.base().y, old.base().yaw, old.pitch());
            old.place_at(100.0, y, 0.0, yaw, pitch);
        }
        if let Some(id) = added {
            world.entity_map.insert(id, old);
            world.tick_entity_unforced(id);
            old = world.entity_map.remove(&id).expect("the entity");
        }
        if alive {
            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);
        }
        let nbt = mc_core::entity_nbt::write_entity(&old);
        let new = nbt.map(|nbt| {
            let mut new = world.read_portal_copy(reserved, &nbt).expect("the entity reads back");
            new.base_mut().portal_cooldown = old.base().portal_cooldown;
            new.base_mut().facing = old.base().facing;
            new
        });
        old.base_mut().removed = true;
        if let Some(new) = new {
            world.add_existing_entity(new);
        }
        // the rest of the old object's tick runs in the End (`changeDimension` returns into the middle of its move): see
        // `World::end_portal_tail`
        if added.is_none() {
            // (a dying mob is not listed in the End: it excludes nothing)
            old.base_mut().id = u64::MAX;
        }
        world.end_portal_tail(&mut old);
        // (a piston moved it: this was no tick of its own, so the old object is still in the list of the world it left, flagged removed, until that
        // world's next pass - at the place and in the state the End left it in, as the same Java object)
        let lingering = move_only.then(|| old.clone());
        if let Some(id) = added {
            world.entity_map.insert(id, old);
        }
        self.drain_entity_events(world);
        self.swap_to(world, from);
        if let Some(mut gone) = lingering {
            if let Some(slot) = world.entity_map.get_mut(&orig_id) {
                gone.base_mut().id = orig_id;
                *slot = gone;
            }
        }
    }

    /// `Entity.changeDimension` of a queued entity (see [`Net::process_transfers`]), then its tail: `fromWorld.resetIdleTimeout();
    /// toWorld.resetIdleTimeout()` - a world nobody is in (1200 ticks without a player) ticks its entities and block entities again.
    fn transfer_entity(&mut self, world: &mut World, old: Entity, to: i32) {
        let from = world.dimension;
        // (the copy's Random seed, network id and Math.random() state were taken when the entity touched the portal)
        let reserved = world.portal_copies.remove(&old.base().id);
        let dest = if from == 1 && to == 0 { 0 } else { to };
        self.transfer_entity_inner(world, old, to, reserved);
        world.idle_timeout = 0;
        self.with_dimension(world, dest, |w| w.idle_timeout = 0);
    }

    fn transfer_entity_inner(&mut self, world: &mut World, mut old: Entity, to: i32, reserved: Option<PortalCopy>) {
        if world.dimension == 1 && to == 0 {
            // (an end portal block in the End: `Entity.changeDimension(1)` with `dimension == 1` goes to the overworld)
            return self.transfer_from_end(world, old, reserved);
        }
        if to == 1 {
            return self.transfer_to_end(world, old, reserved);
        }
        assert!(self.has_dimension(world, -1), "the Nether is not enabled: a portal was used");
        let from = world.dimension;
        assert!(matches!((from, to), (0, -1) | (-1, 0) | (1, -1)), "changing dimension from {from} to {to} is not ported");
        assert!(!old.base().removed, "a dead entity changing dimension is not ported");
        // (`PlayerManager.changeDimension` ticks, adds and places only an entity that `isAlive()`: a mob dying, health 0 with
        // `deathTime` running, is carried over by the NBT copy alone, at the scaled position; and it is given the OLD dimension:
        // for 1 (a nether portal block in the End) `dimension != 1` is false and the placing is skipped the same way)
        let alive = from != 1 && Self::entity_alive(&old);
        let (ox, oy, oz, oyaw) = (old.base().x, old.base().y, old.base().z, old.base().yaw);
        // (what the mob holds on to in this world: the same Java objects in the destination)
        let players = world.foreign_refs_of(&old);
        let removed = world.foreign_removed_of(&old);
        let village_refs = world.village_refs_of(&old);
        // PlayerManager.changeDimension: x and z divided by 8 (into the Nether) or multiplied; the old world's tickEntity(entity,
        // false) only files the entity into a chunk list of the world it is leaving
        let (nx, nz) = if to == -1 { (ox / 8.0, oz / 8.0) } else { (ox * 8.0, oz * 8.0) };
        Self::place_entity(&mut old, nx, oy, nz, oyaw);
        let cx = (nx as i32).clamp(-29999872, 29999872) as f64;
        let cz = (nz as i32).clamp(-29999872, 29999872) as f64;
        self.swap_to(world, to);
        world.adopt_foreign_players(players);
        world.adopt_foreign_removed(removed);
        world.adopt_village_refs(&mut old, village_refs);
        // toWorld.addEntity(entity): where its chunk is loaded; the trackers see it at the scaled position
        let added = if alive { world.add_existing_entity(old.clone()) } else { None };
        self.drain_entity_events(world);
        if let Some(id) = added {
            old = world.entity_map.remove(&id).expect("the entity just added");
        }
        let yaw = old.base().yaw;
        if alive {
            Self::place_entity(&mut old, cx, oy, cz, yaw);
        }
        if let Some(id) = added {
            world.entity_map.insert(id, old);
            world.tick_entity_unforced(id);
            old = world.entity_map.remove(&id).expect("the entity");
        }
        if alive {
            match &mut old {
                Entity::PathMob(m) => world.portal_on_dimension_changed(&mut **m, ox, oy, oz, oyaw),
                Entity::Item(i) => world.portal_on_dimension_changed(i, ox, oy, oz, oyaw),
                other => world.portal_on_dimension_changed(other, ox, oy, oz, oyaw),
            }
        }
        // Entities.createSilently + copyNbtFrom: a new entity from the old one's NBT, with its portal cooldown and facing (an
        // entity with no registry key, an egg, has none: nothing is made)
        let nbt = mc_core::entity_nbt::write_entity(&old);
        let new = nbt.map(|nbt| {
            let mut new = world.read_portal_copy(reserved, &nbt).expect("the entity reads back");
            new.base_mut().portal_cooldown = old.base().portal_cooldown;
            new.base_mut().facing = old.base().facing;
            new
        });
        // (the old object is flagged removed at the end of changeDimension; the destination removes it on its next pass)
        old.base_mut().removed = true;
        if let Some(id) = added {
            world.entity_map.insert(id, old.clone());
        }
        if let Some(new) = new {
            world.add_existing_entity(new);
        }
        self.drain_entity_events(world);
        // changeDimension returns into the entity's base tick, whose world is now the destination (`setWorld(toWorld)`): the
        // rest of the tick runs there, at the position the forcer gave it, flagged removed
        let mut old = match added {
            Some(id) => world.entity_map.remove(&id).expect("the old object"),
            None => old,
        };
        world.resume_after_portal(&mut old);
        if let Some(id) = added {
            world.entity_map.insert(id, old);
        }
        self.drain_entity_events(world);
        self.swap_to(world, from);
    }

    /// `Entity.isAlive()`: a living entity is alive while it is not removed and has health left (a mob in its death throes,
    /// `deathTime` > 0, is not); anything else while it is not removed.
    fn entity_alive(e: &Entity) -> bool {
        match e {
            Entity::PathMob(m) => m.living.is_alive(&m.base),
            Entity::Bat(b) => b.living.is_alive(&b.base),
            other => !other.base().removed,
        }
    }

    /// `Entity.setPositionAndAngles(x, y, z, yaw, pitch)` of the entity (the pitch it has).
    fn place_entity(e: &mut Entity, x: f64, y: f64, z: f64, yaw: f32) {
        let pitch = e.pitch();
        e.place_at(x, y, z, yaw, pitch);
    }
}

/// What `Entity.changeDimension` took for the copy it makes (`Entities.createSilently`): the entity Random seed, the network id and the
/// `Math.random()` state, as `World::push_transfer` reserved them at the portal touch.
type PortalCopy = (i64, i32, mc_jvm::JavaRandom);
