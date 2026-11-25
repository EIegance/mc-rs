//! `ServerPlayNetworkHandler`: the packets a client sends, handled as the original does, and
//! `ServerPlayerEntity.tickPlayer`.
//!
//! Extending (mod system, planned, item 3): mod events (chat, commands, block and entity interactions) hook in after
//! vanilla's validation of a packet and before its effect, at the point the event's documentation names, so a refused
//! packet is refused exactly as vanilla refuses it. Mod payloads arrive on the one `MCRS|Mod` channel (see
//! `mc_net::skin_channel` for the pattern); any other unknown channel stays ignored, as `handleCustomPayload` ignores it.

use crate::Net;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::world::World;
use mc_net::packets_gen::{PlayerHealth, PlayerMove, PlayerMoveAngles, PlayerMovePosition, PlayerMovePositionAndAngles, PlayerXp};
use mc_net::{In, Packet};

/// Runs `f` on the player entity of `eid` taken out of the world's map (the world functions that move or tick it take
/// `&mut World` and the player).
pub fn with_player<R>(world: &mut World, eid: u64, f: impl FnOnce(&mut World, &mut PlayerEntity) -> R) -> R {
    let mut e = world.entity_map.remove(&eid).expect("the player entity");
    // (the entity goes back into the map even when `f` panics - the panic goes on: a server that contains a panic of one
    // connection's handler kicks the player, and its entity has to be where the kick looks for it)
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &mut e {
        Entity::Player(p) => f(world, p),
        _ => unreachable!("not a player"),
    }));
    world.entity_map.insert(eid, e);
    match r {
        Ok(r) => r,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// `PlayerMovePacket`: the four movement packets are one class in the original (flags say which parts they carry).
#[derive(Clone, Copy, Debug)]
pub struct MoveIn {
    pub x: f64,
    pub min_y: f64,
    pub z: f64,
    pub y: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub has_pos: bool,
    pub has_angles: bool,
}

/// The client packet ids `Net::handle_incoming` handles, one per arm of its dispatch `match` (the play state; 255, the
/// connection closing, is handled by the socket layer). `netio::is_queued` passes exactly these ids to the tick.
/// 202 (player abilities: `handlePlayerAbilities`) was missing from the socket layer's list, so a live server dropped it.
pub const HANDLED_IDS: &[u8] = &[0, 3, 7, 10, 11, 12, 13, 14, 15, 16, 18, 19, 27, 101, 102, 106, 107, 108, 130, 202, 203, 204, 205, 244, 245, 250];

impl Net {
    /// `ServerPlayNetworkHandler.teleport(x, y, z, yaw, pitch)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handler_teleport(&mut self, world: &mut World, idx: usize, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        // RAGDOLL V2 (not vanilla; nothing while no ragdoll exists): a teleport ends the player's body (the get-up's own teleport comes after its end)
        if !self.ragdolls.is_empty() {
            self.ragdoll_teleported(idx, [x, y, z]);
        }
        let tick = self.ticks;
        let eid = self.players[idx].eid;
        if std::env::var_os("MC_TRACE_MOVE").is_some() {
            // (diagnostics only, like the vanilla server's warnings: every setback the handler sends, packet 13)
            crate::slog!("[move] tick {tick}: {} teleported back to {x:.4} {y:.4} {z:.4}", self.players[idx].name);
        }
        {
            let p = &mut self.players[idx];
            p.teleported = false;
            p.teleport_target = (x, y, z);
        }
        with_player(world, eid, |_w, pl| World::update_position_and_angles(&mut pl.base, &mut pl.living, x, y, z, yaw, pitch));
        // the world's player positions (random ticks, spawning) are the live ones in vanilla (`World.tickChunks` reads `player.x`)
        if let Some(i) = world.player_ids.iter().position(|&e| e == eid) {
            let b = world.entity_map[&eid].base();
            world.players[i] = (b.x, b.y, b.z);
        }
        self.send(idx, tick, &Self::teleport_packet(x, y, z, yaw, pitch));
    }

    /// The network part of `ServerPlayNetworkHandler.teleport` (the entity was moved already).
    pub(crate) fn teleport_net(&mut self, idx: usize, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        let tick = self.ticks;
        {
            let p = &mut self.players[idx];
            p.teleported = false;
            p.teleport_target = (x, y, z);
        }
        self.send(idx, tick, &Self::teleport_packet(x, y, z, yaw, pitch));
    }

    /// `ServerPlayerEntity.tickPlayer()`.
    pub(crate) fn server_tick_player(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        let tick = self.ticks;
        // Entity.baseTick's portal step may change the player's dimension: the rest of the tick runs in the new world
        // (`world` is the destination from here on, and the player has a new entity id)
        let due = match &world.entity_map[&eid] {
            Entity::Player(p) => Self::portal_due(p, world.nether_allowed),
            _ => unreachable!(),
        };
        if due {
            // (`PlayerEntity.tick` looks at the bed of a sleeping player before `Entity.baseTick`'s portal step: in the world he leaves)
            let sleeping = matches!(&world.entity_map[&eid], Entity::Player(p) if p.living.sleeping);
            if sleeping {
                with_player(world, eid, |w, p| w.player_sleep_check(p));
            }
            self.portal_travel(world, idx);
            world.sleep_checked = sleeping;
        }
        let eid = self.players[idx].eid;
        // PlayerEntity.tick up to the movement; an end portal block touched in it makes the player change dimension (in the middle of
        // `Entity.move`), and the rest of the tick runs in the End
        let was_removed = matches!(&world.entity_map[&eid], Entity::Player(p) if p.base.removed);
        let start = with_player(world, eid, |w, p| w.player_tick_first(p, None));
        let hit = world.end_portal_hit;
        // (only a player entering the End is stopped by the platform; one leaving it moves on as it did)
        // (the platform is the forcer's, which `PlayerManager.changeDimension` runs only for a player that `isAlive()`: a dead one is not stopped)
        let alive = matches!(&world.entity_map[&eid], Entity::Player(p) if p.living.health > 0.0);
        let arrived = hit && world.dimension != 1 && alive;
        if hit {
            world.end_portal_hit = false;
            self.end_portal_travel(world, idx);
        }
        let eid = self.players[idx].eid;
        if arrived {
            // (the platform stopped the player's motion in the middle of the move; the travel step's gravity and drag follow it)
            with_player(world, eid, |w, p| {
                if p.living.in_water {
                    // (`LivingEntity.travel` chose its water branch before the move)
                    w.player_end_portal_water_tail(p, start.1);
                } else {
                    p.base.velocity_y -= 0.08;
                    p.base.velocity_y *= 0.98f32 as f64;
                }
            });
        }
        // PlayerEntity.tick: after `super.tick()` (which may have changed the player's dimension) an open menu that is no longer valid is
        // closed: the chest the player had open is in the old world, and the player's coordinates are the new world's
        let invalid = match &world.entity_map[&eid] {
            Entity::Player(p) if p.open_menu.is_some() => {
                let p = crate::menu_net::MenuViewer::of(p);
                !self.check_open_menu(world, &p)
            }
            _ => false,
        };
        if invalid {
            self.close_menu(world, idx);
        }
        with_player(world, eid, |w, p| w.player_tick_rest(p, start, None));
        // `LivingEntity.tickPostDeath` -> `remove()` -> `PlayerEntity.remove()` (death tick 20): the menus close now - the cursor stack and the
        // crafting grid fall as items, an open chest's viewer count goes down - and the open window stays the player's `menu` (the client's
        // close packet closes it again; so do the respawn and the quit)
        if !was_removed && matches!(&world.entity_map[&eid], Entity::Player(p) if p.base.removed) {
            self.player_removed_menus(world, idx);
            with_player(world, eid, |w, p| w.player_finish_removal(p));
        }
        assert!(!world.portal_change_pending, "a player changing dimension outside the server's tick is not ported");
        // (what the player's tick made the listeners see: sounds, pickups, entities)
        self.drain_entity_events(world);
        // ServerPlayerEntity.tickPlayer: the network-synced items (filled maps) send their update packets
        for slot in 0..36 {
            let upd = with_player(world, eid, |w, p| if p.inventory.items[slot].as_ref().is_some_and(|s| s.id == mc_core::world::maps::FILLED_MAP) { w.map_update_data(p, slot) } else { None });
            if let Some((id, data)) = upd {
                self.send(idx, tick, &mc_net::packets::MapData { type_: mc_core::world::maps::FILLED_MAP as i16, id, data: Some(data) });
            }
        }
        let (health, food, saturation, xp, xp_progress, xp_level, absorption) = match &world.entity_map[&eid] {
            Entity::Player(p) => (p.living.health, p.food_level, p.saturation, p.xp, p.xp_progress, p.xp_level, p.living.absorption),
            _ => unreachable!(),
        };
        let sp = &mut self.players[idx];
        if health != sp.last_health || sp.last_hunger != food || (saturation == 0.0) != sp.was_hungry {
            sp.last_health = health;
            sp.last_hunger = food;
            sp.was_hungry = saturation == 0.0;
            self.send(idx, tick, &PlayerHealth { health, hunger: food, saturation });
        }
        let sp = &mut self.players[idx];
        // the health criterion: health + absorption changed, every `health` objective takes the new value
        if health + absorption != sp.complete_health {
            sp.complete_health = health + absorption;
            let name = sp.name.clone();
            world.sb_player_health(&name, health, absorption);
            self.drain_entity_events(world);
        }
        let sp = &mut self.players[idx];
        if xp != sp.last_sent_xp {
            sp.last_sent_xp = xp;
            self.send(idx, tick, &PlayerXp { levelProgress: xp_progress, xp, level: xp_level });
        }
    }

    /// `ServerPlayNetworkHandler.handlePlayerMove(packet)` for a player that rides nothing and is awake.
    pub(crate) fn handle_player_move(&mut self, world: &mut World, idx: usize, pk: &MoveIn) {
        let eid = self.players[idx].eid;
        self.players[idx].moved = true;
        if self.players[idx].leaving_the_end {
            // (ServerPlayNetworkHandler.handlePlayerMove does nothing for a player leaving the End)
            return;
        }
        if !self.players[idx].teleported {
            let (tx, ty, tz) = self.players[idx].teleport_target;
            let d = pk.min_y - ty;
            if pk.x == tx && d * d < 0.01 && pk.z == tz {
                self.players[idx].teleported = true;
            }
        }
        if !self.players[idx].teleported {
            if self.players[idx].handler_ticks % 20 == 0 {
                let (tx, ty, tz) = self.players[idx].teleport_target;
                let (yaw, pitch) = match &world.entity_map[&eid] {
                    Entity::Player(p) => (p.base.yaw, p.living.pitch),
                    _ => unreachable!(),
                };
                self.handler_teleport(world, idx, tx, ty, tz, yaw, pitch);
            }
            return;
        }
        if self.ragdoll_holds(world, idx, eid) {
            // RAGDOLL V2 (not vanilla; only while the player is a ragdoll): the body puts the player where it lies, the moves are not looked at
            return;
        }
        if world.entity_map[&eid].base().vehicle.is_some() {
            // a player on a vehicle: the vehicle puts it where it belongs, it ticks, and the world ticks it as a rider
            let (mut nyaw, mut npitch) = match &world.entity_map[&eid] {
                Entity::Player(p) => (p.base.yaw, p.living.pitch),
                _ => unreachable!(),
            };
            let v = world.entity_map[&eid].base().vehicle.expect("a vehicle");
            let (px, py, pz) = with_player(world, eid, |w, p| {
                let ve = w.entity_map[&v].clone();
                let (x, y, z) = w.vehicle_rider_position(&ve, &p.base, true, false);
                p.base.set_position(x, y, z);
                (x, y, z)
            });
            if pk.has_angles {
                nyaw = pk.yaw;
                npitch = pk.pitch;
            }
            with_player(world, eid, |_w, p| p.base.on_ground = pk.on_ground);
            self.server_tick_player(world, idx);
            with_player(world, eid, |_w, p| {
                p.base.eye_height_sneak_offset = 0.0;
                World::update_position_and_angles(&mut p.base, &mut p.living, px, py, pz, nyaw, npitch);
            });
            let v2 = world.entity_map[&eid].base().vehicle;
            if let Some(v2) = v2 {
                with_player(world, eid, |w, p| {
                    let ve = w.entity_map[&v2].clone();
                    let (x, y, z) = w.vehicle_rider_position(&ve, &p.base, true, false);
                    p.base.set_position(x, y, z);
                });
            }
            self.player_manager_move(world, eid);
            if self.players[idx].teleported {
                let (x, y, z) = match &world.entity_map[&eid] {
                    Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
                    _ => unreachable!(),
                };
                self.players[idx].teleport_target = (x, y, z);
            }
            let mut f = |w: &mut World, p: &mut PlayerEntity| self.server_player_tick(w, p);
            world.tick_entity_with_player_tick(eid, &mut f);
            world.sync_player_pos_from_map(eid);
            self.drain_entity_events(world);
            return;
        }
        if matches!(&world.entity_map[&eid], Entity::Player(p) if p.living.sleeping) {
            // a sleeping player: ticked, put back where the teleport left it, and the entity ticks (again)
            let from_dim = world.dimension;
            self.server_tick_player(world, idx);
            // (the tick may have carried the player to another dimension: a new entity)
            let eid = self.players[idx].eid;
            let (tx, ty, tz) = self.players[idx].teleport_target;
            with_player(world, eid, |_w, p| {
                let (yaw, pitch) = (p.base.yaw, p.living.pitch);
                World::update_position_and_angles(&mut p.base, &mut p.living, tx, ty, tz, yaw, pitch);
            });
            if world.dimension != from_dim {
                // `var2.updateEntity(player)`: `var2` is the world the handler started in; it ticks the entity only where its chunks
                // exist within 32 blocks of the entity's (new) coordinates
                let cur = world.dimension;
                self.swap_to(world, from_dim);
                let (fx, fz) = (tx.floor() as i32, tz.floor() as i32);
                let exist = world.is_area_loaded_box(fx - 32, 0, fz - 32, fx + 32, 0, fz + 32);
                self.swap_to(world, cur);
                if !exist {
                    world.sync_player_pos_from_map(eid);
                    self.drain_entity_events(world);
                    return;
                }
            }
            let mut f = |w: &mut World, p: &mut PlayerEntity| self.server_player_tick(w, p);
            world.tick_entity_with_player_tick(eid, &mut f);
            world.sync_player_pos_from_map(eid);
            self.drain_entity_events(world);
            return;
        }
        let (px0, py0, pz0, pyaw, ppitch) = match &world.entity_map[&eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        let start_y = py0;
        self.players[idx].teleport_target = (px0, py0, pz0);
        let (mut nx, mut ny, mut nz) = (px0, py0, pz0);
        let (mut nyaw, mut npitch) = (pyaw, ppitch);
        let mut has_pos = pk.has_pos;
        if has_pos && pk.min_y == -999.0 && pk.y == -999.0 {
            has_pos = false;
        }
        if has_pos {
            nx = pk.x;
            ny = pk.min_y;
            nz = pk.z;
            let stance = pk.y - pk.min_y;
            if stance > 1.65 || stance < 0.1 {
                self.disconnect(world, idx, "Illegal stance");
                return;
            }
            // (`server-hardening`: a `y` outside the world, or a position that is no number, is as illegal as one past the border)
            if pk.x.abs() > 3.2E7 || pk.z.abs() > 3.2E7 || (self.hardening && crate::hardening::illegal_position(nx, ny, nz)) {
                self.disconnect(world, idx, "Illegal position");
                return;
            }
        }
        if pk.has_angles {
            nyaw = pk.yaw;
            npitch = pk.pitch;
        }
        self.server_tick_player(world, idx);
        // (the tick may have carried the player to another dimension: a new entity)
        let eid = self.players[idx].eid;
        let (tx, ty, tz) = self.players[idx].teleport_target;
        with_player(world, eid, |_w, p| {
            p.base.eye_height_sneak_offset = 0.0;
            World::update_position_and_angles(&mut p.base, &mut p.living, tx, ty, tz, nyaw, npitch);
        });
        // (a tick that changed the player's dimension teleported it: nothing more to check until the client answers)
        if !self.players[idx].teleported {
            return;
        }
        let (dx, dy, dz, vel) = match &world.entity_map[&eid] {
            Entity::Player(p) => (nx - p.base.x, ny - p.base.y, nz - p.base.z, (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z)),
            _ => unreachable!(),
        };
        let (mx, my, mz) = (mc_jvm::jmin_d(dx.abs(), vel.0.abs()), mc_jvm::jmin_d(dy.abs(), vel.1.abs()), mc_jvm::jmin_d(dz.abs(), vel.2.abs()));
        let speed2 = mx * mx + my * my + mz * mz;
        // (the owner of an integrated world may move as fast as it likes)
        // (`server-hardening`: the later rule too, the whole distance less the whole velocity: the per-axis `min` above passes a far target with a
        // small velocity, a teleport that also sweeps the player's box over every block on the way)
        let too_quick = speed2 > 100.0 || (self.hardening && crate::hardening::moved_too_quickly(dx, dy, dz, vel));
        if too_quick && !self.is_owner(&self.players[idx].name) {
            // "moved too quickly" (this is not the owner's singleplayer game): back to where it was
            let (yaw, pitch) = match &world.entity_map[&eid] {
                Entity::Player(p) => (p.base.yaw, p.living.pitch),
                _ => unreachable!(),
            };
            self.handler_teleport(world, idx, tx, ty, tz, yaw, pitch);
            return;
        }
        let g = 0.0625f32 as f64;
        let (free_before, was_on_ground, creative, spectator) = with_player(world, eid, |w, p| {
            let b = p.base.shape.contract(g, g, g);
            (w.collisions_empty(&b), p.base.on_ground, p.abilities.creative_mode, p.is_spectator())
        });
        with_player(world, eid, |w, p| {
            if was_on_ground && !pk.on_ground && dy > 0.0 && !p.abilities.invulnerable {
                // addFatigue(0.2)
                p.exhaustion = (p.exhaustion + 0.2f32).min(40.0f32);
            }
            w.player_move(p, dx, dy, dz);
        });
        // EndPortalBlock.onEntityCollision called changeDimension(1) in the middle of the move: the rest of the packet's handling
        // goes on with the player in the End (`var2`, the world it started in, stays the old one)
        let from_dim = world.dimension;
        if world.end_portal_hit {
            world.end_portal_hit = false;
            self.end_portal_travel(world, idx);
        }
        let eid = self.players[idx].eid;
        with_player(world, eid, |w, p| {
            p.base.on_ground = pk.on_ground;
            w.player_movement_stats(p, dx, dy, dz);
        });
        // (what the move made - a burn in lava or fire: its damage, the statistic - is sent where it happens)
        self.drain_entity_events(world);
        let (ex, ez) = match &world.entity_map[&eid] {
            Entity::Player(p) => (nx - p.base.x, nz - p.base.z),
            _ => unreachable!(),
        };
        // (the vertical error is zeroed: `var41 > -0.5 || var41 < 0.5` is always true)
        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;
        if moved_wrongly && std::env::var_os("MC_TRACE_MOVE").is_some() {
            crate::slog!("[move] tick {}: {} moved wrongly!", self.ticks, self.players[idx].name);
        }
        let boxed = with_player(world, eid, |_w, p| {
            World::update_position_and_angles(&mut p.base, &mut p.living, nx, ny, nz, nyaw, npitch);
            p.base.shape.contract(g, g, g)
        });
        // (`var2.getCollisions`: the world the handler started in)
        let free_after = if world.dimension == from_dim {
            world.collisions_empty(&boxed)
        } else {
            let cur = world.dimension;
            self.swap_to(world, from_dim);
            let r = world.collisions_empty(&boxed);
            self.swap_to(world, cur);
            r
        };
        // (SPECTATOR: a body that goes through blocks is never set back for standing in one)
        if free_before && !spectator && (moved_wrongly || !free_after) {
            // (the teleport target is whatever the handler last set: changeDimension's teleport moved it)
            let (tx, ty, tz) = self.players[idx].teleport_target;
            self.handler_teleport(world, idx, tx, ty, tz, nyaw, npitch);
            return;
        }
        // NetServerHandler: `!isFlightAllowed() && !abilities.allowFlying && !checkBlockCollision(box)`
        let allow_flight = self.allow_flight;
        let supported = allow_flight
            || with_player(world, eid, |w, p| {
                let b = p.base.shape.grown(g, g, g).expanded(0.0, -0.55, 0.0);
                p.abilities.allow_flying || p.abilities.creative_mode || w.contains_non_air(&b)
            });
        if supported {
            self.players[idx].floating_time = 0;
        } else if dy >= -0.03125 {
            self.players[idx].floating_time += 1;
            if self.players[idx].floating_time > 80 {
                self.disconnect(world, idx, "Flying is not enabled on this server");
                return;
            }
        }
        with_player(world, eid, |_w, p| p.base.on_ground = pk.on_ground);
        self.player_manager_move(world, eid);
        let cur_y = match &world.entity_map[&eid] {
            Entity::Player(p) => p.base.y,
            _ => unreachable!(),
        };
        with_player(world, eid, |w, p| w.player_handle_fall(p, cur_y - start_y, pk.on_ground));
        if self.players[idx].leaving_the_end {
            // (the entity the player had when it left: the respawn copies from it)
            if let Some(Entity::Player(p)) = world.entity_map.get(&eid) {
                self.players[idx].leaving_stash = Some(p.clone());
            }
        }
    }

    /// `ServerPlayNetworkHandler.disconnect(reason)`: (player.onDisconnect: no rider, not sleeping) the client is told why,
    /// the connection closes, and the player leaves as with a lost connection.
    pub(crate) fn disconnect(&mut self, world: &mut World, idx: usize, reason: &str) {
        // (`if (!this.disconnected)`: a handler that already disconnected its player, or lost its connection, does nothing)
        if self.players[idx].disconnected {
            return;
        }
        let tick = self.ticks;
        // `ServerPlayerEntity.onDisconnect`: a sleeper is woken (`wakeUp(true, false, false)`: the animation, the bed free, the
        // teleport) before the 255 goes out. (A rider does not dismount here: `rider.startRiding(this)` of a rider is not ported.)
        let eid = self.players[idx].eid;
        if matches!(world.entity_map.get(&eid), Some(Entity::Player(p)) if p.living.sleeping) {
            with_player(world, eid, |w, pl| w.player_wake_up(pl, true, false, false));
            self.drain_entity_events(world);
            self.players[idx].teleported = false;
        }
        self.send(idx, tick, &mc_net::packets_gen::Disconnect { reason: mc_net::JString::from(reason) });
        // (the connection closes right after the 255: what the removal sends after it is dropped by a memory connection)
        let sent = self.players[idx].outbox.len();
        self.lost_connection(world, idx, tick);
        if self.net_mode {
            if let Some(p) = self.departed.last_mut() {
                // (a connection a 255 already closed stays closed from there: the kick's own 255 is dropped too)
                p.closed_at.get_or_insert(sent);
            }
        }
    }

    /// Handles a packet a client sent (id byte first).
    ///
    /// The ids this dispatch handles (the arms below) are listed in [`HANDLED_IDS`]; the socket layer
    /// (`netio::is_queued`) passes exactly those on, so a new arm needs its id there too (the
    /// `socket_forward` test checks the two agree).
    pub(crate) fn handle_incoming(&mut self, world: &mut World, idx: usize, bytes: &[u8]) {
        let id = bytes[0];
        if self.test_panic_packet == Some(id) {
            let eid = self.players[idx].eid;
            with_player(world, eid, |_w, _p| panic!("crash-safety test: packet {id}"));
        }
        // `handleDisconnect`: the connection is closed and `onDisconnect` follows when the tick's packets are handled (a memory
        // connection's 255; a socket's is the socket layer's, which never queues it, so it is not one of `HANDLED_IDS`)
        if id == 255 {
            let sp = &mut self.players[idx];
            sp.close_requested = true;
            // (closed now: `LocalConnection.send` drops what the rest of the queue's packets, the removal and the handler's
            // keep-alive send after this point; the first close counts)
            if self.net_mode && sp.closed_at.is_none() {
                sp.closed_at = Some(sp.outbox.len());
            }
            return;
        }
        // SPECTATOR (extension): a spectator breaks, places, uses, attacks and clicks nothing
        if self.spectator_drops(world, idx, id) {
            return;
        }
        let mut r = In::new(&bytes[1..]);
        let mv = match id {
            10 => {
                let mut p = PlayerMove::default();
                p.read(&mut r).expect("a well-formed packet");
                MoveIn { x: p.x, min_y: p.minY, z: p.z, y: p.y, yaw: p.yaw, pitch: p.pitch, on_ground: p.onGround, has_pos: p.hasPos, has_angles: p.hasAngles }
            }
            11 => {
                let mut p = PlayerMovePosition::default();
                p.read(&mut r).expect("a well-formed packet");
                MoveIn { x: p.x, min_y: p.minY, z: p.z, y: p.y, yaw: p.yaw, pitch: p.pitch, on_ground: p.onGround, has_pos: p.hasPos, has_angles: p.hasAngles }
            }
            12 => {
                let mut p = PlayerMoveAngles::default();
                p.read(&mut r).expect("a well-formed packet");
                MoveIn { x: p.x, min_y: p.minY, z: p.z, y: p.y, yaw: p.yaw, pitch: p.pitch, on_ground: p.onGround, has_pos: p.hasPos, has_angles: p.hasAngles }
            }
            13 => {
                let mut p = PlayerMovePositionAndAngles::default();
                p.read(&mut r).expect("a well-formed packet");
                MoveIn { x: p.x, min_y: p.minY, z: p.z, y: p.y, yaw: p.yaw, pitch: p.pitch, on_ground: p.onGround, has_pos: p.hasPos, has_angles: p.hasAngles }
            }
            14 => {
                let mut p = mc_net::packets_gen::PlayerHandAction::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_hand_action(world, idx, p.action, p.x, p.y, p.z, p.face);
            }
            0 => {
                // handleKeepAlive: the ping follows the answer's delay (wall clock: network mode only)
                let mut p = mc_net::packets_gen::KeepAlive::default();
                p.read(&mut r).expect("a well-formed packet");
                return self.handle_keepalive(idx, p.timeMillis);
            }
            16 => {
                let mut p = mc_net::packets_gen::SelectSlot::default();
                p.read(&mut r).expect("a well-formed packet");
                // handleSelectSlot: a hotbar slot (else a warning in the log)
                if (0..9).contains(&p.slot) {
                    self.touch(idx);
                    let eid = self.players[idx].eid;
                    with_player(world, eid, |_w, pl| pl.selected_slot = p.slot);
                }
                return;
            }
            27 => {
                let mut p = mc_net::packets_gen::PlayerInput::default();
                p.read(&mut r).expect("a well-formed packet");
                // handlePlayerInput -> ServerPlayerEntity.setPlayerInput: only while it rides something
                let eid = self.players[idx].eid;
                with_player(world, eid, |_w, pl| {
                    if pl.base.vehicle.is_some() {
                        if (-1.0f32..=1.0f32).contains(&p.sidewaysSpeed) {
                            pl.living.sideways_speed = p.sidewaysSpeed;
                        }
                        if (-1.0f32..=1.0f32).contains(&p.forwardSpeed) {
                            pl.living.forward_speed = p.forwardSpeed;
                        }
                        pl.living.jumping = p.jumping;
                        World::player_set_sneaking(pl, p.sneaking);
                    }
                });
                return;
            }
            19 => {
                let mut p = mc_net::packets_gen::PlayerMovementAction::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                let eid = self.players[idx].eid;
                match p.action {
                    1 | 2 => with_player(world, eid, |_w, pl| World::player_set_sneaking(pl, p.action == 1)),
                    4 | 5 => with_player(world, eid, |_w, pl| World::player_set_sprinting(pl, p.action == 4)),
                    // a ridden horse's jump strength (the client's jump bar), and its inventory (7)
                    6 => {
                        if let Some(v) = world.entity_map[&eid].base().vehicle {
                            if matches!(world.entity_map.get(&v), Some(Entity::PathMob(m)) if m.living.horse.is_some()) {
                                world.horse_set_jump_strength(v, p.data);
                            }
                        }
                    }
                    // HorseBaseEntity.openInventory(player) from the saddle
                    7 => {
                        if let Some(v) = world.entity_map[&eid].base().vehicle {
                            if matches!(world.entity_map.get(&v), Some(Entity::PathMob(m)) if m.living.horse.is_some()) {
                                with_player(world, eid, |w, pl| w.horse_open_inventory(pl, v));
                                self.drain_entity_events(world);
                            }
                        }
                    }
                    3 => {
                        with_player(world, eid, |w, pl| w.player_wake_up(pl, false, true, true));
                        self.drain_entity_events(world);
                        self.players[idx].teleported = false;
                    }
                    _ => {}
                }
                return;
            }
            202 => {
                let mut p = mc_net::packets::PlayerAbilities::default();
                p.read(&mut r).expect("a well-formed packet");
                // handlePlayerAbilities: `abilities.flying = packet.isFlying() && abilities.canFly` (nothing else of the packet counts)
                let eid = self.players[idx].eid;
                with_player(world, eid, |_w, pl| pl.abilities.flying = p.flying && pl.abilities.allow_flying);
                return;
            }
            204 => {
                let mut p = mc_net::packets::ClientSettings::default();
                p.read(&mut r).expect("a well-formed packet");
                // updateSettings: (language, view distance, chat colors: unused here) the chat visibility, the owner's difficulty (an
                // integrated server's `setDifficulty(packet.getDifficulty())`), the cape flag
                self.players[idx].chat_visibility = p.chatVisibility;
                if self.is_owner(&self.players[idx].name) {
                    self.set_difficulty(world, p.difficulty);
                }
                let eid = self.players[idx].eid;
                with_player(world, eid, |_w, pl| {
                    // setHidesCape(1, !showCape): bit 1 of the player flags
                    if p.showCape {
                        pl.player_flags &= !2;
                    } else {
                        pl.player_flags |= 2;
                    }
                });
                return;
            }
            250 => {
                let mut p = mc_net::packets::CustomPayload::default();
                p.read(&mut r).expect("a well-formed packet");
                let ch = p.channel.to_string_lossy();
                if ch == "MC|TrSel" {
                    // handleCustomPayload: the trade offer the client selected, for a trader menu
                    if let Some(d) = p.data.as_ref().filter(|d| d.len() >= 4) {
                        let index = i32::from_be_bytes([d[0], d[1], d[2], d[3]]);
                        self.trade_select(world, idx, index);
                    }
                    return;
                }
                if ch == "MC|ItemName" {
                    // handleCustomPayload: the name typed into an anvil menu (cut to its valid characters, 30 at most)
                    return self.anvil_item_name(world, idx, p.data.as_deref());
                }
                if ch == "MC|Beacon" {
                    return self.beacon_payload(world, idx, p.data.as_deref());
                }
                if ch == "MC|BEdit" || ch == "MC|BSign" {
                    return self.book_payload(world, idx, p.data.as_deref(), ch == "MC|BSign");
                }
                if ch == "MC|AdvCdm" {
                    return self.command_block_payload(world, idx, p.data.as_deref());
                }
                // the Rust port's own skin channel (extension; any other channel is ignored, as `handleCustomPayload` does)
                if ch == mc_net::skin_channel::REGISTER {
                    // `server-hardening` (audit 1122 #6): the first few REGISTERs of a connection only, each reduced to its distinct names once (about 20 handlers scan it)
                    let canonical;
                    // (packets audit 1125 S1: a cap without the switch too, a high one: the payload is not rewritten then)
                    let cap = if self.hardening { crate::hardening::MAX_REGISTERS } else { crate::hardening::MAX_REGISTERS_ALWAYS };
                    let n = &mut self.players[idx].register_count;
                    if *n >= cap {
                        return;
                    }
                    *n = n.saturating_add(1);
                    let data = if self.hardening {
                        canonical = p.data.as_deref().map(crate::hardening::canonical_register);
                        canonical.as_deref()
                    } else {
                        p.data.as_deref()
                    };
                    // (one REGISTER lists every channel the client listens on: the rework's too, ignored with the switch off)
                    // (the gated channels first: what the other registrations send may ride them)
                    let newly = self.channels_register(idx, data);
                    self.channels_resend(world, idx, newly);
                    self.ench_register(idx, data);
                    self.vox_register(world, idx, data);
                    self.sort_register(idx, data);
                    self.sonar_register(world, idx, data);
                    // (a world that has had a floor button keeps drawing it flat on the client, whatever `bp_floor_buttons` is now)
                    let mounts_used = world.bp_mounts_used || self.others.iter().any(|o| o.world.bp_mounts_used);
                    self.ext_register(idx, data, mounts_used);
                    // (after the registrations that set what the level is made of: a level that rose resends what the client was sent as stand-ins)
                    self.ids_register(world, idx, data);
                    self.proto2_register(idx, data);
                    self.biomes_register(idx, data);
                    self.gen_register(idx, data);
                    self.content_register(idx, data);
                    self.pace_register(idx, data);
                    self.far_register(idx, data);
                    self.voice_register(idx, data);
                    let art_before = self.art.is_registered(self.players[idx].conn);
                    self.art_register(idx, data);
                    if !art_before && self.art.is_registered(self.players[idx].conn) {
                        self.art_late_spawns(world, idx);
                    }
                    self.sugg_register(idx, data);
                    self.prec_register(idx, data);
                    if data.is_some_and(mc_net::zstd_channel::registers) {
                        self.players[idx].zstd_wire = true;
                    }
                    return self.skin_register(idx, data);
                }
                if ch == mc_net::ids_channel::CHANNEL {
                    return self.ids_message(world, idx, p.data.as_deref());
                }
                if ch == mc_net::ench_channel::CHANNEL {
                    return self.ench_message(idx, p.data.as_deref());
                }
                if ch == mc_net::vox_channel::CHANNEL {
                    return self.vox_message(world, idx, p.data.as_deref());
                }
                if ch == mc_net::sort_channel::CHANNEL {
                    return self.sort_message(world, idx, p.data.as_deref());
                }
                if ch == mc_content::wire::CHANNEL {
                    return self.content_message(idx, p.data.as_deref());
                }
                if ch == mc_net::proto2::CHANNEL {
                    return self.proto2_message(idx, p.data.as_deref());
                }
                if ch == mc_net::skin_channel::CHANNEL {
                    return self.skin_upload(idx, p.data.as_deref());
                }
                if ch == mc_net::chunk_pace::CHANNEL {
                    return self.pace_message(idx, p.data.as_deref());
                }
                if ch == mc_net::far_ring::CHANNEL {
                    return self.far_message(idx, p.data.as_deref());
                }
                if ch == mc_net::lod_channel::CHANNEL {
                    return self.lod_message(idx, p.data.as_deref());
                }
                if ch == mc_voice::control::CHANNEL {
                    return self.voice_message(idx, p.data.as_deref());
                }
                if ch == mc_net::art_channel::CHANNEL {
                    // (the Disc Lathe's write needs the world: the player's open menu)
                    if let Some(Ok(mc_net::art_channel::ToServer::WriteDisc { window, hash, signal, look, title })) = p.data.as_deref().map(mc_net::art_channel::ToServer::decode) {
                        return self.disc_lathe_write(world, idx, window, hash, signal, look, &title);
                    }
                    if let Some(Ok(mc_net::art_channel::ToServer::WritePainting { window, hash, w, h, clear, title })) = p.data.as_deref().map(mc_net::art_channel::ToServer::decode) {
                        return self.easel_write(world, idx, window, hash, (w, h), clear, &title);
                    }
                    return self.art_message(idx, p.data.as_deref());
                }
                if ch == mc_net::suggest_channel::CHANNEL {
                    return self.sugg_message(world, idx, p.data.as_deref());
                }
                if ch == mc_net::pick_channel::CHANNEL {
                    return self.pick_message(world, idx, p.data.as_deref());
                }
                if ch == mc_net::vehicle_channel::CHANNEL {
                    return self.vehicle_message(world, idx, p.data.as_deref());
                }
                if ch == mc_net::ragdoll_channel::CHANNEL {
                    return self.ragdoll_message(world, idx, p.data.as_deref());
                }
                return;
            }
            3 => {
                let mut p = mc_net::packets_gen::ChatMessage::default();
                p.read(&mut r).expect("a well-formed packet");
                if self.players[idx].chat_visibility != 2 {
                    self.touch(idx);
                }
                return self.handle_chat(world, idx, &p.message);
            }
            203 => {
                let mut p = mc_net::packets::CommandSuggestions::default();
                p.read(&mut r).expect("a well-formed packet");
                return self.handle_command_suggestions(world, idx, &p.command.to_string_lossy());
            }
            101 => return self.handle_menu_close(world, idx),
            205 => {
                let mut p = mc_net::packets_gen::ClientStatus::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_client_status(world, idx, p.status);
            }
            102 => {
                let mut p = mc_net::packets_gen::InventoryMenuClickSlot::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_menu_click(world, idx, &p);
            }
            107 => {
                let mut p = mc_net::packets_gen::CreativeMenuSlot::default();
                p.read(&mut r).expect("a well-formed packet");
                return self.handle_creative_slot(world, idx, &p);
            }
            108 => {
                let mut p = mc_net::packets_gen::MenuClickButton::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_menu_click_button(world, idx, &p);
            }
            106 => {
                let mut p = mc_net::packets_gen::InventoryMenuConfirm::default();
                p.read(&mut r).expect("a well-formed packet");
                return self.handle_menu_confirm(idx, &p);
            }
            15 => {
                let mut p = mc_net::packets::PlayerUse::default();
                p.read(&mut r).expect("a well-formed packet");
                // an integrated game's packet is the client's object: its cursor was never rounded to sixteenths
                if let Some(e) = self.players[idx].exact_use.pop_front() {
                    if mc_net::packets::PlayerUse::wire_cursor(e) == [p.faceX, p.faceY, p.faceZ] {
                        [p.faceX, p.faceY, p.faceZ] = e;
                    }
                }
                return self.handle_player_use(world, idx, &p);
            }
            // WG-D5: the protocol v2 versions of 14 and 15 (a y outside the core band); only a client that negotiated v2 may send them
            244 => {
                let mut p = mc_net::proto2::DigV2::default();
                p.read(&mut r).expect("a well-formed packet");
                if !self.v2_input_allowed(world, idx) {
                    return;
                }
                self.touch(idx);
                return self.handle_hand_action(world, idx, p.action, p.x, p.y, p.z, p.face);
            }
            245 => {
                let mut p = mc_net::proto2::PlaceV2::default();
                p.read(&mut r).expect("a well-formed packet");
                let mut p = p.0;
                if let Some(e) = self.players[idx].exact_use.pop_front() {
                    if mc_net::packets::PlayerUse::wire_cursor(e) == [p.faceX, p.faceY, p.faceZ] {
                        [p.faceX, p.faceY, p.faceZ] = e;
                    }
                }
                if !self.v2_input_allowed(world, idx) {
                    return;
                }
                return self.handle_player_use(world, idx, &p);
            }
            130 => {
                let mut p = mc_net::packets::SignUpdate::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_sign_update(world, idx, &p);
            }
            18 => {
                let mut p = mc_net::packets_gen::EntityAnimation::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_animation(world, idx, p.action);
            }
            7 => {
                let mut p = mc_net::packets_gen::PlayerInteractEntity::default();
                p.read(&mut r).expect("a well-formed packet");
                self.touch(idx);
                return self.handle_interact_entity(world, idx, p.targetId, p.action);
            }
            // (NP4, unreachable: the socket layer queues exactly `HANDLED_IDS` (`netio::is_queued`), and the memory link sends only those)
            other => panic!("handling packet {other} is not ported"),
        };
        self.handle_player_move(world, idx, &mv);
        // (what the move caused - damage statistics, sounds - goes out before the keep-alive that follows in the tick)
        self.drain_entity_events(world);
    }
}
