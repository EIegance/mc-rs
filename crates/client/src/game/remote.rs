//! A game on a server (D179): `ClientWorld` driven by `ClientNetworkHandler` instead of the integrated server. The world is the
//! chunks the server sends (`net_client`), the body is the `LocalClientPlayerEntity` - walked by the keys with the client's
//! prediction, sending its position at the vanilla rate (`sendMovement`) - and the other entities are the server's, interpolated.
//! Nothing here ticks the world as a server would: no random ticks, no scheduled ticks, no spawning.
//!
//! Not ported on this path: the inventory and container screens (their clicks, `clickSlot`), attacking and using entities,
//! riding, the client's prediction of `useOn` (the server's block change arrives instead), sounds and particles of the packets.

use super::*;
use crate::net_client::interaction::Interaction;
use crate::net_client::{Event, Failure, LoginInfo, Remote};
use mc_core::chunk::Chunk;
use mc_core::inventory::PlayerInventory;
use mc_net::packets::CommandSuggestions;
use mc_net::packets_gen::{CloseInventoryMenu, KeepAlive};

pub(super) struct RemoteGame {
    pub net: Box<Remote>,
    pub inter: Interaction,
    pub info: LoginInfo,
    /// Ticks spent before the first position packet (`DownloadingTerrainScreen.ticks`).
    pub ticks: i32,
    /// The first position packet came (`started`).
    pub started: bool,
    /// The game just started: the downloading screen closes (`openScreen(null)`).
    pub entered: bool,
    /// A dimension change: the downloading screen again.
    pub downloading_again: bool,
    /// `LocalClientPlayerEntity.healthInitialized`.
    pub health_initialized: bool,
    /// The server's last health, food and saturation (the body's own hunger and healing are not the client's).
    pub vitals: (f32, i32, f32),
    pub left: Option<Failure>,
    /// A container the server opened that this client cannot show was reported once.
    pub told_windows: bool,
    /// An item that is used for a while (food, a bow, a drink, a raised sword) was started: letting go of the button stops it.
    pub using: bool,
    /// `--walk N` (scripted runs): ticks left of walking forward (jumping) without keys.
    pub script_walk: i32,
}

/// The `ClientWorld` of a login: `new ClientWorld(handler, settings, dimension, difficulty)` with the spawn point at (8, 64, 8).
pub fn client_world(info: &LoginInfo) -> World {
    let mut w = World::new(info.dimension != -1 && info.dimension != 1);
    w.dimension = info.dimension;
    w.difficulty = info.difficulty;
    w.spawn_point = (8, 64, 8);
    w.log_changes = false;
    w
}

/// The world handed to `Game::new` for a login: empty (the chunks come as packets), seen from above the spawn point.
pub fn loaded_world(info: &LoginInfo, name: &str, atlas: Arc<Atlas>, colors: Arc<Colormaps>, ao: i32, fancy: bool) -> LoadedWorld {
    LoadedWorld {
        name: name.to_string(),
        chunks: std::collections::HashMap::new(),
        camera: (8.0, 65.62, 8.0, 0.0, 0.0),
        hardcore: info.hardcore,
        notes: Vec::new(),
        meshes: Vec::new(),
        atlas: Some(atlas),
        ao,
        world: Some(crate::world_load::SendWorld(Box::new(client_world(info)))),
        colors: Some(colors),
        fancy,
        sky: crate::sky::SkyEnv::default(),
    }
}

/// The body of `minecraft.player`: made away from the real world (the chunks around the player may not be there yet) and put
/// where the first position packet says.
fn make_remote_body(name: &str, creative: bool) -> Box<PlayerEntity> {
    let mut scratch = World::new(true);
    for cx in 0..2 {
        for cz in 0..2 {
            scratch.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    survival::make_body(&mut scratch, name, (8, 64, 8), creative)
}

/// `WorldSettings.GameMode.apply(abilities)`.
fn apply_mode(b: &mut PlayerEntity, mode: i32) {
    let creative = mode == 1;
    b.abilities.invulnerable = creative;
    b.abilities.allow_flying = creative;
    b.abilities.creative_mode = creative;
    if !creative {
        b.abilities.flying = false;
    }
    b.abilities.may_build = mode != 2;
    b.game_mode = mode;
}

impl Game {
    /// `ClientNetworkHandler.handleLogin` for the game: the connection is the game's from now on.
    pub fn enter_remote(&mut self, net: Box<Remote>, info: LoginInfo) {
        {
            let mut p = self.player.borrow_mut();
            p.inv = PlayerInventory::default();
            p.creative = info.game_mode == 1;
            p.selected = 0;
        }
        self.show_tips = false;
        self.remote = Some(Box::new(RemoteGame {
            net,
            inter: Interaction::default(),
            info,
            ticks: 0,
            started: false,
            entered: false,
            downloading_again: false,
            health_initialized: false,
            vitals: (20.0, 20, 5.0),
            left: None,
            told_windows: false,
            using: false,
            script_walk: 0,
        }));
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// `--walk N`: the player walks forward, jumping, for N ticks (a scripted run has no keyboard).
    pub fn script_walk(&mut self, ticks: i32) {
        if let Some(r) = self.remote.as_mut() {
            r.script_walk = ticks;
        }
    }

    /// The first position packet came: the screen of the download closes.
    pub fn take_remote_entered(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.entered))
    }

    /// A dimension change: the downloading screen opens again.
    pub fn take_downloading_again(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.downloading_again))
    }

    /// The connection ended (kicked or lost).
    pub fn take_remote_failure(&mut self) -> Option<Failure> {
        self.remote.as_mut().and_then(|r| r.left.take())
    }

    /// The player stands in the world and has been for a few ticks (the scripted run sends its chat line then).
    pub fn remote_ready(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.started && r.net.chunks_loaded > 0) && self.age > 30
    }

    /// What a scripted run reports at its screenshot: the chunks and entities the server's packets made.
    pub fn remote_summary(&self) -> Option<String> {
        let r = self.remote.as_ref()?;
        let chunks = self.world.as_ref().map_or(0, |w| w.chunk_map().len());
        Some(format!(
            "chunks={chunks} entities={} players={} packets={} player={:.2},{:.2},{:.2} peers=[{}]",
            r.net.entities.map.len(),
            r.net.entities.map.values().filter(|e| e.kind == "player").count(),
            r.net.packets_in.values().sum::<u32>(),
            self.pos.0,
            self.pos.1,
            self.pos.2,
            r.net
                .entities
                .map
                .values()
                .filter(|e| e.kind == "player")
                .map(|e| format!("{}@{:.2},{:.2}", e.name, e.entity.base().x, e.entity.base().z))
                .collect::<Vec<_>>()
                .join(" ")
        ))
    }

    /// The lines the debug screen adds for a server game.
    pub(super) fn remote_debug_lines(&self) -> Vec<String> {
        let Some(r) = self.remote.as_ref() else { return Vec::new() };
        vec![format!(
            "Server: {}:{}  entity {}  chunks received: {}  entities: {}  in {} / out {} bytes",
            r.net.host,
            r.net.port,
            r.info.entity_id,
            r.net.chunks_loaded,
            r.net.entities.map.len(),
            r.net.bytes_received(),
            r.net.bytes_sent()
        )]
    }

    /// What `ClientNetworkHandler` does in a client tick, then the player's own update (`LocalClientPlayerEntity.tick`).
    pub(super) fn tick_remote(&mut self, ctx: &Ctx, playing: bool, keys: &WalkKeys) {
        let Some(mut r) = self.remote.take() else { return };
        ctx.chat.borrow_mut().ticks = self.player.borrow().gui_ticks;
        // the chat line sent and the Tab requests
        let (lines, tabs) = {
            let mut c = ctx.chat.borrow_mut();
            (std::mem::take(&mut c.outgoing), std::mem::take(&mut c.completions))
        };
        for l in lines {
            r.net.send_chat(&l);
        }
        for t in tabs {
            r.net.send(&CommandSuggestions { command: mc_net::JString::from(t.as_str()) });
        }
        // PlayerInventory.tick: the pop animation of the stacks
        {
            let mut p = self.player.borrow_mut();
            for v in p.inv.pop.iter_mut() {
                if *v > 0 {
                    *v -= 1;
                }
            }
        }
        // ClientPlayerInteractionManager.tick -> updateSelectedHotbarSlot
        let selected = self.player.borrow().selected as i32;
        r.inter.update_slot(&mut r.net, selected);
        // DownloadingTerrainScreen.tick: the keep-alive every 20 ticks until the first position packet
        if !r.started {
            r.ticks += 1;
            if r.ticks % 20 == 0 {
                r.net.send(&KeepAlive { timeMillis: 0 });
            }
        }
        // ClientWorld.tick: the weather, the clocks, then the connection
        let Some(mut world) = self.world.take() else {
            self.remote = Some(r);
            return;
        };
        if world.has_sky_light {
            let wt = &mut world.weather;
            wt.prev_rain = wt.rain;
            wt.rain = if wt.raining { (wt.rain as f64 + 0.01) as f32 } else { (wt.rain as f64 - 0.01) as f32 };
            wt.rain = wt.rain.clamp(0.0, 1.0);
            wt.prev_thunder = wt.thunder;
            wt.thunder = if wt.thundering { (wt.thunder as f64 + 0.01) as f32 } else { (wt.thunder as f64 - 0.01) as f32 };
            wt.thunder = wt.thunder.clamp(0.0, 1.0);
        }
        world.time += 1;
        world.day_time += 1;
        world.ambient_darkness = world.calculate_ambient_darkness(1.0);
        let events = r.net.tick(&mut world);
        self.world = Some(world);
        for e in events {
            self.remote_event(ctx, &mut r, e);
        }
        // the player's update: the keys only while no screen is open (`Input.tick` after `unPressAllKeys`)
        let keys = if r.script_walk > 0 {
            r.script_walk -= 1;
            WalkKeys { forward: true, jump: true, ..WalkKeys::default() }
        } else if playing {
            *keys
        } else {
            WalkKeys::default()
        };
        self.sneaking = keys.sneak;
        self.tick_remote_body(&mut r, &keys);
        // the target, and what the buttons do with it
        self.target = self.raycast();
        if self.use_key_cooldown > 0 {
            self.use_key_cooldown -= 1;
        }
        self.remote = Some(r);
        if playing && ctx.mouse_right && self.use_key_cooldown == 0 && self.body.as_ref().is_some_and(|b| b.item_in_use.is_none()) {
            self.use_item();
        }
        let holding = playing && ctx.mouse_down && !self.is_dead();
        match (holding, self.target) {
            (true, Some(h)) => {
                let creative = self.player.borrow().creative;
                self.remote_parts(|r, w, b| r.inter.tick(&mut r.net, w, b, creative, h.x, h.y, h.z, h.face));
                self.swing_arm();
                self.hit_particles(h);
            }
            _ => self.remote_stop_mining(),
        }
        // `Minecraft.runTick`: the button released while an item is used: `stopUsingHand`
        if !ctx.mouse_right {
            let slot = self.player.borrow().selected as i32;
            if let Some(r) = self.remote.as_mut() {
                if std::mem::take(&mut r.using) {
                    r.inter.stop_using(&mut r.net, slot);
                }
            }
        }
        if let Some(b) = self.body.as_ref() {
            self.player.borrow_mut().effects = b.living.effects.values().map(|e| (e.id, e.amplifier, e.duration)).collect();
        }
        // `Minecraft.tick`: the random displays around the player and the particles' ticks (the client's world makes no events here)
        let body = self.body.as_ref().map(|b| crate::particles::kinds::PlayerView { x: b.base.x, y: b.base.y, z: b.base.z, min_y: b.base.shape.min_y, velocity_y: b.base.velocity_y });
        if let Some(w) = self.world.as_mut() {
            crate::particles::client_tick(&mut self.particles, w, &self.colors, self.pos, body);
        }
        self.remesh();
    }

    /// `f` with the connection, the world and the body, the body holding the inventory the player sees.
    fn remote_parts<R>(&mut self, f: impl FnOnce(&mut RemoteGame, &mut World, &mut PlayerEntity) -> R) -> Option<R> {
        let (Some(r), Some(w), Some(b)) = (self.remote.as_mut(), self.world.as_mut(), self.body.as_mut()) else { return None };
        swap_inventory(&self.player, b);
        let out = catch_unwind(AssertUnwindSafe(|| f(r, w, b)));
        swap_inventory(&self.player, b);
        match out {
            Ok(v) => {
                self.flush_breaks();
                Some(v)
            }
            Err(e) => {
                let t = panic_text(e);
                self.say(format!("Not ported: {t}"));
                None
            }
        }
    }

    /// `stopMiningBlock` when the button is up: the dig is aborted on the server.
    fn remote_stop_mining(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.inter.stop(&mut r.net);
        }
    }

    /// `LocalClientPlayerEntity.tick`: while the chunk under it is loaded, the movement (`InputClientPlayerEntity`) and
    /// `sendMovement`. The server's health and hunger are the body's (the client neither heals nor starves).
    fn tick_remote_body(&mut self, r: &mut RemoteGame, keys: &WalkKeys) {
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return };
        if !r.started {
            return;
        }
        if !w.is_chunk_loaded_at((b.base.x.floor() as i32) >> 4, (b.base.z.floor() as i32) >> 4) {
            return;
        }
        b.base.yaw = self.yaw;
        b.living.pitch = self.pitch;
        self.last_walk_distance = b.base.walk_distance;
        swap_inventory(&self.player, b);
        let walk = &mut self.walk;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let keys = if b.living.health <= 0.0 { WalkKeys::default() } else { *keys };
            walk.tick(w, b, &keys);
        }));
        swap_inventory(&self.player, b);
        // (the client's health is the server's: LocalClientPlayerEntity.heal / takeDamage do nothing)
        b.food_level = r.vitals.1;
        b.saturation = r.vitals.2;
        b.exhaustion = 0.0;
        if let Err(e) = result {
            let t = panic_text(e);
            self.say(format!("Not ported: {t}"));
            return;
        }
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.last_portal_time = self.portal_time;
        self.portal_time = (self.portal_time - 0.05).max(0.0);
        r.net.send_movement(b.base.x, b.base.shape.min_y, b.base.y, b.base.z, b.base.yaw, b.living.pitch, b.base.on_ground, keys.sneak, b.base.sprinting);
    }

    /// One thing a packet asked of the game.
    fn remote_event(&mut self, ctx: &Ctx, r: &mut RemoteGame, ev: Event) {
        match ev {
            Event::Chat(raw) => {
                let text = crate::net_client::text::build_chat_string(&ctx.lang, &raw);
                ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
            }
            Event::GameMessage(key) => {
                let text = ctx.lang.translate(&key);
                ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
            }
            Event::Disconnected(f) => {
                if r.left.is_none() {
                    r.left = Some(f);
                }
            }
            Event::Suggestions(list) => ctx.chat.borrow_mut().suggestions = Some(list),
            Event::Teleport { x, eye_y, feet_y: _, z, yaw, pitch } => {
                let creative = self.player.borrow().creative;
                if self.body.is_none() {
                    let mut b = make_remote_body(&self.local_name, creative);
                    apply_mode(&mut b, r.info.game_mode);
                    self.body = Some(b);
                }
                let b = self.body.as_mut().expect("the body");
                b.base.velocity_x = 0.0;
                b.base.velocity_y = 0.0;
                b.base.velocity_z = 0.0;
                World::update_position_and_angles(&mut b.base, &mut b.living, x, eye_y, z, yaw, pitch);
                // handlePlayerMove: the packet goes back with where the player is now
                r.net.send_teleport_echo(b.base.x, b.base.shape.min_y, b.base.y, b.base.z, yaw, pitch);
                self.pos = (b.base.x, b.base.y, b.base.z);
                self.yaw = b.base.yaw;
                self.pitch = b.living.pitch;
                if !r.started {
                    self.prev = self.pos;
                    r.started = true;
                    r.entered = true;
                    eprintln!("[client] spawned at {:.2} {:.2} {:.2}", self.pos.0, self.pos.1, self.pos.2);
                }
            }
            Event::Health { health, food, saturation } => {
                r.vitals = (health, food, saturation);
                if let Some(b) = self.body.as_mut() {
                    // LocalClientPlayerEntity.damageTo / InputClientPlayerEntity.damageTo
                    if !r.health_initialized {
                        b.living.health = health;
                        r.health_initialized = true;
                    } else {
                        let lost = b.living.health - health;
                        if lost <= 0.0 {
                            b.living.health = health;
                            if lost < 0.0 {
                                b.living.invulnerable_timer = 20 / 2;
                            }
                        } else {
                            b.living.last_damage_taken = lost;
                            b.living.invulnerable_timer = 20;
                            b.living.health = health;
                            b.living.damaged_timer = 10;
                            b.living.damaged_time = 10;
                        }
                    }
                    b.food_level = food;
                    b.saturation = saturation;
                }
            }
            Event::Xp { progress, total: _, level } => {
                if let Some(b) = self.body.as_mut() {
                    b.xp_progress = progress;
                    b.xp_level = level;
                }
            }
            Event::Slot { window, slot, item } => {
                if window == 0 && (0..45).contains(&slot) {
                    let mut p = self.player.borrow_mut();
                    // handleInventoryMenuSlotContent: a bigger stack in the hotbar pops
                    if (36..45).contains(&slot) {
                        let old = p.menu_slot(slot as usize).map(|s| s.size);
                        if item.as_ref().is_some_and(|n| old.is_none_or(|o| o < n.size)) {
                            p.inv.pop[(slot - 36) as usize] = 5;
                        }
                    }
                    *p.menu_slot_mut(slot as usize) = item;
                }
            }
            Event::Items { window, items } => {
                if window == 0 {
                    let mut p = self.player.borrow_mut();
                    for (i, it) in items.into_iter().enumerate().take(45) {
                        *p.menu_slot_mut(i) = it;
                    }
                }
            }
            Event::OpenWindow { id, kind, title, slots: _ } => {
                // (the container screens are not ported on this path: the window is closed again so the server does not wait on it)
                r.net.send(&CloseInventoryMenu { id });
                if !r.told_windows {
                    r.told_windows = true;
                    self.say(format!("Not ported: the container screen {kind} ({title}) of a server"));
                }
            }
            Event::CloseWindow(_) | Event::Confirm { .. } => {}
            Event::Time { time, day_time } => {
                if let Some(w) = self.world.as_mut() {
                    w.time = time;
                    w.day_time = day_time;
                }
            }
            Event::SpawnPoint(x, y, z) => {
                if let Some(w) = self.world.as_mut() {
                    w.spawn_point = (x, y, z);
                }
            }
            Event::SelectSlot(s) => {
                // handleSelectSlot: only a slot of the hotbar
                if (0..9).contains(&s) {
                    self.player.borrow_mut().select(s as usize);
                }
            }
            Event::GameMode(mode) => {
                self.player.borrow_mut().creative = mode == 1;
                if let Some(b) = self.body.as_mut() {
                    apply_mode(b, mode);
                }
            }
            Event::Rain(begin) => {
                if let Some(w) = self.world.as_mut() {
                    w.weather.raining = begin;
                    let v = if begin { 0.0 } else { 1.0 };
                    w.weather.rain = v;
                    w.weather.prev_rain = v;
                }
            }
            Event::Respawn { dimension, difficulty, game_mode } => {
                // handlePlayerRespawn: another dimension is a new world and a new download
                let same = dimension == r.info.dimension;
                if !same {
                    r.started = false;
                    r.info.dimension = dimension;
                    r.info.difficulty = difficulty;
                    let mut info = r.info.clone();
                    info.difficulty = difficulty;
                    self.world = Some(Box::new(client_world(&info)));
                    self.mesh = MeshQueue::new(render_world::chunk_count(ctx.options.view_distance));
                    self.renderer.reset_window();
                    r.net.chunks_loaded = 0;
                    r.downloading_again = true;
                }
                // minecraft.respawnPlayer: a new player (the server then puts it somewhere)
                self.body = None;
                r.health_initialized = false;
                r.vitals = (20.0, 20, 5.0);
                self.walk = WalkClient::default();
                self.player.borrow_mut().creative = game_mode == 1;
                r.info.game_mode = game_mode;
            }
            Event::Abilities { invulnerable, flying, allow_flying, creative } => {
                if let Some(b) = self.body.as_mut() {
                    b.abilities.invulnerable = invulnerable;
                    b.abilities.flying = flying;
                    b.abilities.allow_flying = allow_flying;
                    b.abilities.creative_mode = creative;
                }
            }
            Event::ChunkLoaded(x, z) => {
                // the chunk packet's notifyRegionChanged over the whole column
                self.mesh.notify_chunk(x, z);
            }
            Event::ChunkUnloaded(x, z) => {
                self.mesh.notify_chunk(x, z);
            }
            Event::Aux { event, x, y, z, data, global } => {
                // (the sounds of the packets are not handled yet; a global event has no particles)
                if !global {
                    let colors = self.colors.clone();
                    if let Some(w) = self.world.as_mut() {
                        self.particles.settings.camera = self.pos;
                        self.particles.world_event(w, &colors, event, x, y, z, data);
                    }
                }
            }
            Event::Particle { name, x, y, z, vx, vy, vz } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    self.particles.try_add(w, &name, x, y, z, vx, vy, vz);
                }
            }
            Event::Status { status, x, y, z, width, height } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    self.particles.entity_status(w, status, x, y, z, width, height);
                }
            }
            Event::Explosion { x, y, z, power, blocks } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    let rec = mc_core::world::ExplosionRecord { x, y, z, power, blocks, velocities: Vec::new() };
                    self.particles.explosion(w, &rec);
                }
            }
            Event::Attach { rider, vehicle } => {
                if rider == r.info.entity_id && vehicle >= 0 {
                    self.say("Not ported: riding a vehicle on a server");
                }
            }
        }
    }

    /// Left click in a server game: an entity is not ported; a block starts to be mined (`startMiningBlock`).
    pub(super) fn remote_break_block(&mut self) {
        // `handleMouseClick(0)`: `player.swingArm()` whatever the crosshair is on
        self.swing_arm();
        let Some(h) = self.target else { return };
        let creative = self.player.borrow().creative;
        self.remote_parts(|r, w, b| r.inter.start(&mut r.net, w, b, creative, h.x, h.y, h.z, h.face));
    }

    /// Right click in a server game (`handleMouseClick(1)` for a block): `useBlock` sends the click with the held stack; what the
    /// block or the item does comes back as the server's changes. A click the client would not have used (food, a bow) is also the
    /// item used in the air (`useItem`).
    pub(super) fn remote_use_item(&mut self) {
        if self.is_dead() {
            return;
        }
        // `useKeyCooldown = 4`: holding the button repeats the use every fourth tick
        self.use_key_cooldown = 4;
        let held = self.player.borrow().selected_stack().cloned();
        let slot = self.player.borrow().selected as i32;
        let sneaking = self.sneaking;
        let mut in_air = true;
        if let Some(h) = self.target {
            let id = self.world.as_ref().and_then(|w| w.chunk(h.x >> 4, h.z >> 4)).map_or(0, |c| c.get_block(h.x & 15, h.y, h.z & 15));
            if id != 0 {
                // (the client's own `Block.use` and `BlockItem.onPlace` predict the result: a placeable block or a block with a
                // use is taken as used here)
                let block_uses = !(sneaking && held.is_some()) && Self::block_has_use(id);
                let placed = held.as_ref().is_some_and(|s| s.id < 256);
                if let Some(r) = self.remote.as_mut() {
                    r.inter.use_block(&mut r.net, slot, &held, h.x, h.y, h.z, h.face, (h.fx, h.fy, h.fz));
                }
                if block_uses || placed {
                    in_air = false;
                    self.swing_arm();
                    self.hand.on_item_used();
                }
            }
        }
        if in_air && held.is_some() {
            // (what `startUsing` would start on the client: the items that are used for a while)
            let timed = held.as_ref().is_some_and(|s| {
                mc_core::world::mining::food(s.id).is_some()
                    || matches!(s.id, 261 | 267 | 268 | 272 | 276 | 283 | 335)
                    || (s.id == 373 && !mc_core::potion::is_splash(s.metadata))
            });
            if let Some(r) = self.remote.as_mut() {
                r.inter.use_item(&mut r.net, slot, &held);
                r.using = timed;
            }
            self.hand.on_item_used();
        }
    }

    /// `Respawn` of the death screen: `ClientStatusPacket(1)`.
    pub(super) fn remote_respawn(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.net.send_respawn();
        }
    }
}

impl Game {
    /// `GameGui.render`: the chat above the hotbar, with the origin moved to `(0, height - 48)`.
    pub(super) fn render_chat(&self, ctx: &mut Ctx, height: i32) {
        let chat = ctx.chat.clone();
        if chat.borrow().is_empty() {
            return;
        }
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::ALPHA_TEST);
            gl::PushMatrix();
            gl::Translatef(0.0, (height - 48) as f32, 0.0);
        }
        chat.borrow().render(ctx);
        unsafe {
            gl::PopMatrix();
            gl::Enable(gl::ALPHA_TEST);
            gl::Disable(gl::BLEND);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}
