//! `ClientNetworkHandler`: the Rust client's multiplayer connection (offline mode). `Remote` logs in on a 1.6.4 server (handshake, the key
//! exchange - answered locally, the session server is never asked - then the login packet), then applies what the server sends
//! to a client-side `World` (chunks, blocks) and to its own table of entities, and turns the rest into [`Event`]s for the game.

pub mod chunks;
pub mod conn;
pub mod entities;
pub mod interaction;
pub mod text;

use conn::{Connection, Raw};
use entities::{stack_of, Entities};
use mc_core::item::ItemStack;
use mc_core::world::World;
use mc_net::packets::{CustomPayload, ClientSettings, PlayerAbilities, AddEntity, AddMob, AddPainting, AddPlayer, BlocksUpdate, ClientReply, EntityData, Key, Login, PlayerRespawn, PlayerUse, RemoveEntities, WorldChunk, WorldChunks};
use mc_net::packets_gen::*;
use mc_net::{JString, NetItem, Packet};
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::collections::{BTreeMap, BTreeSet};

/// What the login packet said.
#[derive(Clone, Debug)]
pub struct LoginInfo {
    /// The player's entity id (`networkId`).
    pub entity_id: i32,
    pub game_mode: i32,
    pub hardcore: bool,
    pub dimension: i32,
    pub difficulty: i32,
    pub max_players: i32,
    pub generator: String,
}

/// The settings `GameOptions.syncClientSettings` sends.
#[derive(Clone, Debug)]
pub struct Settings {
    pub language: String,
    pub view_distance: i32,
    pub chat_visibility: i32,
    pub chat_colors: bool,
    pub difficulty: i32,
    pub show_cape: bool,
}

/// What a packet asks the game to do.
#[derive(Debug)]
pub enum Event {
    /// The raw (JSON) chat line.
    Chat(String),
    /// The connection ended: kicked (the server's reason) or lost.
    Disconnected(String),
    /// A position packet (13): the eye position (`minY` of the packet), the feet, the angles; the game moves the body and echoes it.
    Teleport { x: f64, eye_y: f64, feet_y: f64, z: f64, yaw: f32, pitch: f32 },
    Health { health: f32, food: i32, saturation: f32 },
    Xp { progress: f32, total: i32, level: i32 },
    /// `window == 0`: the player's inventory (slot 36..44 the hotbar).
    Slot { window: i32, slot: i32, item: Option<ItemStack> },
    Items { window: i32, items: Vec<Option<ItemStack>> },
    OpenWindow { id: i32, kind: i32, title: String, slots: i32 },
    CloseWindow(i32),
    Confirm { window: i32, id: i16, accepted: bool },
    Time { time: i64, day_time: i64 },
    SpawnPoint(i32, i32, i32),
    SelectSlot(i32),
    GameMode(i32),
    Rain(bool),
    Respawn { dimension: i32, difficulty: i32, game_mode: i32 },
    Abilities { invulnerable: bool, flying: bool, allow_flying: bool, creative: bool },
    ChunkLoaded(i32, i32),
    ChunkUnloaded(i32, i32),
    /// The entity the player is riding changed (`attach`): the id, or -1.
    Attach { rider: i32, vehicle: i32 },
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Phase {
    WaitKey,
    WaitReply,
    WaitLogin,
    Play,
    Closed,
}

/// `LocalClientPlayerEntity`'s record of what it last sent.
#[derive(Default)]
struct Sent {
    x: f64,
    min_y: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    sneaking: bool,
    sprinting: bool,
    ticks_since_position: i32,
}

pub struct Remote {
    conn: Connection,
    phase: Phase,
    settings: Settings,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub login: Option<LoginInfo>,
    pub entities: Entities,
    pub window0: Vec<Option<ItemStack>>,
    /// The log of what happened (the scripted run prints it).
    pub log: Vec<String>,
    pub packets_in: BTreeMap<u8, u32>,
    ignored: BTreeSet<u8>,
    sent: Sent,
    /// The first position packet came (`started`): the player stands in the world.
    pub started: bool,
    pub chunks_loaded: u32,
    pub kicked: Option<String>,
}

fn http_like_name(s: &str) -> String {
    s.to_string()
}

impl Remote {
    /// Opens the socket and sends the handshake (`ClientNetworkHandler(minecraft, address, port)` + the login's first packet).
    pub fn connect(host: &str, port: u16, username: &str, settings: Settings) -> Result<Remote, String> {
        let mut conn = Connection::open(host, port).map_err(|e| format!("{e}"))?;
        conn.send(&Handshake { version: 78, username: JString::from(username), address: JString::from(host), port: port as i32 });
        conn.flush();
        Ok(Remote {
            conn,
            phase: Phase::WaitKey,
            settings,
            host: host.to_string(),
            port,
            username: http_like_name(username),
            login: None,
            entities: Entities::new(),
            window0: vec![None; 45],
            log: Vec::new(),
            packets_in: BTreeMap::new(),
            ignored: BTreeSet::new(),
            sent: Sent::default(),
            started: false,
            chunks_loaded: 0,
            kicked: None,
        })
    }

    pub fn closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    pub fn send(&mut self, p: &dyn Packet) {
        if self.phase != Phase::Closed {
            self.conn.send(p);
        }
    }

    fn note(&mut self, s: String) {
        eprintln!("[net] {s}");
        self.log.push(s);
    }

    /// Reads the packets of the login until the login packet is in (the game then makes the world and calls [`Remote::tick`]). `Err`: the
    /// reason to show (`DisconnectedScreen`).
    pub fn pump_login(&mut self) -> Result<Option<LoginInfo>, String> {
        while self.login.is_none() {
            let Some(raw) = self.conn.next_packet() else { break };
            *self.packets_in.entry(raw.id()).or_insert(0) += 1;
            match (self.phase, raw.id()) {
                (_, 255) => {
                    let d: Disconnect = raw.parse();
                    self.phase = Phase::Closed;
                    return Err(d.reason.to_string());
                }
                (Phase::WaitKey, 253) => {
                    let k: Key = raw.parse();
                    if k.key.to_string() != "-" {
                        self.phase = Phase::Closed;
                        return Err("This server wants a Mojang session (online-mode); only offline accounts are supported.".into());
                    }
                    let der = k.publicKey.clone().ok_or("the server sent no public key")?;
                    let pubkey = RsaPublicKey::from_public_key_der(&der).map_err(|e| format!("bad public key: {e}"))?;
                    use rand::RngCore;
                    let mut rng = rand::thread_rng();
                    let mut secret = [0u8; 16];
                    rng.fill_bytes(&mut secret);
                    let reply = ClientReply {
                        reply: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).map_err(|e| e.to_string())?,
                        nonce: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &k.nonce).map_err(|e| e.to_string())?,
                    };
                    self.conn.send(&reply);
                    self.conn.flush();
                    self.conn.encrypt_from_now(&secret);
                    self.phase = Phase::WaitReply;
                    self.note("key exchange answered (offline mode: no session check)".into());
                }
                (Phase::WaitReply, 252) => {
                    self.conn.send(&ClientStatus { status: 0 });
                    self.phase = Phase::WaitLogin;
                }
                (Phase::WaitLogin, 1) => {
                    let l: Login = raw.parse();
                    let info = LoginInfo {
                        entity_id: l.gameVersion,
                        game_mode: l.gameMode.map_or(0, |g| g.id()),
                        hardcore: l.hardcore,
                        dimension: l.dimension,
                        difficulty: l.difficulty as i32,
                        max_players: l.maxPlayerCount as i32,
                        generator: l.generatorType.map_or("default", |g| g.key).to_string(),
                    };
                    self.note(format!("logged in: entity {} mode {} dimension {} difficulty {}", info.entity_id, info.game_mode, info.dimension, info.difficulty));
                    self.phase = Phase::Play;
                    self.login = Some(info.clone());
                    let s = self.settings.clone();
                    self.conn.send(&CustomPayload { channel: JString::from("MC|Brand"), size: 7, data: Some(b"vanilla".to_vec()) });
                    self.conn.send(&ClientSettings {
                        language: JString::from(s.language.as_str()),
                        viewDistance: s.view_distance,
                        chatVisibility: s.chat_visibility,
                        chatColors: s.chat_colors,
                        difficulty: s.difficulty,
                        showCape: s.show_cape,
                    });
                    self.conn.flush();
                    return Ok(Some(info));
                }
                (Phase::WaitLogin, 0) => self.keepalive(&raw),
                (p, id) => {
                    self.phase = Phase::Closed;
                    return Err(format!("Unexpected packet {id} during the login ({p:?})"));
                }
            }
        }
        if let Some(r) = self.conn.closed.clone() {
            self.phase = Phase::Closed;
            return Err(format!("Connection lost: {r}"));
        }
        Ok(None)
    }

    fn keepalive(&mut self, raw: &Raw) {
        let k: KeepAlive = raw.parse();
        self.conn.send(&KeepAlive { timeMillis: k.timeMillis });
    }

    /// `ClientNetworkHandler.tick`: reads the socket, applies every packet to `world`, moves the entities one tick.
    pub fn tick(&mut self, world: &mut World) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.phase != Phase::Play {
            return ev;
        }
        let mut budget = 4000;
        while budget > 0 {
            let Some(raw) = self.conn.next_packet() else { break };
            budget -= 1;
            *self.packets_in.entry(raw.id()).or_insert(0) += 1;
            self.apply(&raw, world, &mut ev);
            if self.phase == Phase::Closed {
                break;
            }
        }
        if self.phase != Phase::Closed {
            if let Some(r) = self.conn.closed.clone() {
                self.phase = Phase::Closed;
                let reason = if self.kicked.is_some() { self.kicked.clone().unwrap() } else { format!("Connection lost: {r}") };
                ev.push(Event::Disconnected(reason));
            }
        }
        self.entities.tick();
        self.conn.flush();
        ev
    }

    fn apply(&mut self, raw: &Raw, world: &mut World, ev: &mut Vec<Event>) {
        match raw.id() {
            0 => self.keepalive(raw),
            3 => ev.push(Event::Chat(raw.parse::<ChatMessage>().message.to_string())),
            4 => {
                let p: WorldTime = raw.parse();
                ev.push(Event::Time { time: p.time, day_time: p.timeOfDay });
            }
            5 => {
                let p: EntityEquipment = raw.parse();
                self.entities.equipment(p.id, p.slot, stack_of(&p.item));
            }
            6 => {
                let p: SpawnPoint = raw.parse();
                ev.push(Event::SpawnPoint(p.x, p.y, p.z));
            }
            8 => {
                let p: PlayerHealth = raw.parse();
                ev.push(Event::Health { health: p.health, food: p.hunger, saturation: p.saturation });
            }
            9 => {
                let p: PlayerRespawn = raw.parse();
                ev.push(Event::Respawn { dimension: p.dimension, difficulty: p.difficulty, game_mode: p.gameMode.map_or(0, |g| g.id()) });
            }
            13 => {
                let p: PlayerMovePositionAndAngles = raw.parse();
                ev.push(Event::Teleport { x: p.x, eye_y: p.minY, feet_y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch });
            }
            16 => ev.push(Event::SelectSlot(raw.parse::<SelectSlot>().slot)),
            18 => {
                let p: EntityAnimation = raw.parse();
                self.entities.animation(p.id, p.action);
            }
            20 => {
                let p: AddPlayer = raw.parse();
                self.entities.add_player(p.id, &p.name.to_string(), (p.x, p.y, p.z), p.yaw, p.pitch, p.itemInHand, &p.dataEntries);
            }
            22 => {
                let p: EntityPickup = raw.parse();
                self.entities.remove(p.id);
            }
            23 => {
                let p: AddEntity = raw.parse();
                if !self.entities.add_object(p.id, p.type_, (p.x, p.y, p.z), p.yaw, p.pitch, (p.velocityX, p.velocityY, p.velocityZ), p.data) && self.ignored.insert(200 + (p.type_ & 0x3f) as u8) {
                    self.note(format!("object type {} is not drawn yet", p.type_));
                }
            }
            24 => {
                let p: AddMob = raw.parse();
                if !self.entities.add_mob(p.id, p.type_, (p.x, p.y, p.z), p.yaw, p.pitch, p.headYaw, &p.dataEntries) && self.ignored.insert(p.type_ as u8) {
                    self.note(format!("mob type {} is not drawn yet", p.type_));
                }
            }
            25 => {
                let _p: AddPainting = raw.parse();
                // (paintings: the hanging renderer needs the motive and the facing; not wired yet)
            }
            26 => {
                let p: AddExperienceOrb = raw.parse();
                self.entities.add_orb(p.id, (p.x, p.y, p.z), p.xp);
            }
            28 => {
                let p: EntityVelocity = raw.parse();
                self.entities.velocity(p.id, (p.velocityX, p.velocityY, p.velocityZ));
            }
            29 => {
                let p: RemoveEntities = raw.parse();
                for id in p.ids.iter().flatten() {
                    self.entities.remove(*id);
                }
            }
            30 => {
                let p: EntityMove = raw.parse();
                self.entities.moved(p.id, (0, 0, 0), None);
            }
            31 => {
                let p: EntityMovePosition = raw.parse();
                self.entities.moved(p.id, (p.dx, p.dy, p.dz), None);
            }
            32 => {
                let p: EntityMoveAngles = raw.parse();
                self.entities.moved(p.id, (0, 0, 0), Some((p.yaw, p.pitch)));
            }
            33 => {
                let p: EntityMovePositionAndAngles = raw.parse();
                self.entities.moved(p.id, (p.dx, p.dy, p.dz), Some((p.yaw, p.pitch)));
            }
            34 => {
                let p: EntityTeleport = raw.parse();
                self.entities.teleport(p.id, (p.x, p.y, p.z), p.yaw, p.pitch);
            }
            35 => {
                let p: EntityHeadAngles = raw.parse();
                self.entities.head(p.id, p.headYaw);
            }
            38 => {
                let p: EntityEvent = raw.parse();
                self.entities.event(p.id, p.event);
            }
            39 => {
                let p: AttachEntity = raw.parse();
                if p.r#type == 0 {
                    ev.push(Event::Attach { rider: p.id, vehicle: p.attachedId });
                }
            }
            40 => {
                let p: EntityData = raw.parse();
                self.entities.data(p.id, &p.dataEntries);
            }
            43 => {
                let p: PlayerXp = raw.parse();
                ev.push(Event::Xp { progress: p.levelProgress, total: p.xp, level: p.level });
            }
            51 => {
                let p: WorldChunk = raw.parse();
                match chunks::apply_chunk(world, &p) {
                    Ok(chunks::ChunkEvent::Loaded(x, z)) => {
                        self.chunks_loaded += 1;
                        ev.push(Event::ChunkLoaded(x, z));
                    }
                    Ok(chunks::ChunkEvent::Unloaded(x, z)) => ev.push(Event::ChunkUnloaded(x, z)),
                    Ok(chunks::ChunkEvent::Ignored) => {}
                    Err(e) => self.note(format!("chunk {} {}: {e}", p.chunkX, p.chunkZ)),
                }
            }
            52 => {
                let p: BlocksUpdate = raw.parse();
                chunks::apply_blocks(world, &p);
            }
            53 => {
                let p: BlockUpdate = raw.parse();
                chunks::apply_block(world, &p);
            }
            56 => {
                let p: WorldChunks = raw.parse();
                match chunks::apply_chunks(world, &p) {
                    Ok(list) => {
                        for e in list {
                            if let chunks::ChunkEvent::Loaded(x, z) = e {
                                self.chunks_loaded += 1;
                                ev.push(Event::ChunkLoaded(x, z));
                            }
                        }
                    }
                    Err(e) => self.note(format!("bulk chunks: {e}")),
                }
            }
            60 => {
                let p: mc_net::packets::Explosion = raw.parse();
                for b in p.damagedBlocks.iter().flatten() {
                    chunks::set_block(world, b.x + p.x as i32, b.y + p.y as i32, b.z + p.z as i32, 0, 0);
                }
            }
            70 => {
                let p: GameEvent = raw.parse();
                match p.event {
                    1 => ev.push(Event::Rain(true)),
                    2 => ev.push(Event::Rain(false)),
                    3 => ev.push(Event::GameMode(p.data)),
                    _ => {}
                }
            }
            100 => {
                let p: mc_net::packets::OpenInventoryMenu = raw.parse();
                ev.push(Event::OpenWindow { id: p.menuId, kind: p.type_, title: p.displayName.to_string(), slots: p.size });
            }
            101 => ev.push(Event::CloseWindow(raw.parse::<CloseInventoryMenu>().id)),
            103 => {
                let p: InventoryMenuSlotContent = raw.parse();
                let item = stack_of(&p.item);
                if p.menuId == 0 && (0..45).contains(&p.slot) {
                    self.window0[p.slot as usize] = item.clone();
                }
                ev.push(Event::Slot { window: p.menuId, slot: p.slot, item });
            }
            104 => {
                let p: mc_net::packets::InventoryMenuContent = raw.parse();
                let items: Vec<Option<ItemStack>> = p.items.iter().flatten().map(stack_of).collect();
                if p.menuId == 0 {
                    for (i, it) in items.iter().enumerate().take(45) {
                        self.window0[i] = it.clone();
                    }
                }
                ev.push(Event::Items { window: p.menuId, items });
            }
            106 => {
                let p: InventoryMenuConfirm = raw.parse();
                ev.push(Event::Confirm { window: p.menuId, id: p.interactionId, accepted: p.accepted });
                if !p.accepted {
                    // (vanilla answers a refused click with the same confirmation, accepted)
                    self.send(&InventoryMenuConfirm { menuId: p.menuId, interactionId: p.interactionId, accepted: true });
                }
            }
            202 => {
                let p: PlayerAbilities = raw.parse();
                ev.push(Event::Abilities { invulnerable: p.invulnerable, flying: p.flying, allow_flying: p.allowFlying, creative: p.creativeMode });
            }
            255 => {
                let d: Disconnect = raw.parse();
                let reason = d.reason.to_string();
                self.note(format!("kicked: {reason}"));
                self.kicked = Some(reason.clone());
                self.phase = Phase::Closed;
                ev.push(Event::Disconnected(reason));
            }
            // known, drawn or heard elsewhere (or not yet): block events, sounds, particles, effects, stats, scoreboards, signs, maps...
            id => {
                if self.ignored.insert(id) {
                    self.note(format!("packet {id}: not handled yet"));
                }
            }
        }
    }

    // ---- sending

    /// `LocalClientPlayerEntity.sendMovement`: the sprint and sneak actions, then the position packet that fits what changed.
    #[allow(clippy::too_many_arguments)]
    pub fn send_movement(&mut self, x: f64, min_y: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool, sneaking: bool, sprinting: bool) {
        let id = self.login.as_ref().map_or(0, |l| l.entity_id);
        if sprinting != self.sent.sprinting {
            self.send(&PlayerMovementAction { id, action: if sprinting { 4 } else { 5 }, data: 0 });
            self.sent.sprinting = sprinting;
        }
        if sneaking != self.sent.sneaking {
            self.send(&PlayerMovementAction { id, action: if sneaking { 1 } else { 2 }, data: 0 });
            self.sent.sneaking = sneaking;
        }
        let (dx, dy, dz) = (x - self.sent.x, min_y - self.sent.min_y, z - self.sent.z);
        let (dyaw, dpitch) = (yaw as f64 - self.sent.yaw as f64, pitch as f64 - self.sent.pitch as f64);
        let moved = dx * dx + dy * dy + dz * dz > 9.0E-4 || self.sent.ticks_since_position >= 20;
        let turned = dyaw != 0.0 || dpitch != 0.0;
        let base = PlayerMove { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: moved, hasAngles: turned };
        if moved && turned {
            self.send(&PlayerMovePositionAndAngles { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: true });
        } else if moved {
            self.send(&PlayerMovePosition { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: false });
        } else if turned {
            self.send(&PlayerMoveAngles { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: false, hasAngles: true });
        } else {
            self.send(&base);
        }
        self.sent.ticks_since_position += 1;
        if moved {
            self.sent.x = x;
            self.sent.min_y = min_y;
            self.sent.y = y;
            self.sent.z = z;
            self.sent.ticks_since_position = 0;
        }
        if turned {
            self.sent.yaw = yaw;
            self.sent.pitch = pitch;
        }
    }

    /// `handlePlayerMove`'s answer: the position the body took, the angles the packet had.
    pub fn send_teleport_echo(&mut self, x: f64, min_y: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        self.send(&PlayerMovePositionAndAngles { x, minY: min_y, z, y, yaw, pitch, onGround: false, hasPos: true, hasAngles: true });
        // (the echo is what the server compares the next move against)
        self.sent.x = x;
        self.sent.min_y = min_y;
        self.sent.y = y;
        self.sent.z = z;
        self.sent.yaw = yaw;
        self.sent.pitch = pitch;
        self.sent.ticks_since_position = 0;
        self.started = true;
    }

    pub fn send_chat(&mut self, message: &str) {
        self.send(&ChatMessage { message: JString::from(message), system: false });
    }

    /// `PlayerHandActionPacket` (14): 0 start digging, 1 abort, 2 finish, 3 / 4 drop.
    pub fn send_dig(&mut self, action: i32, x: i32, y: i32, z: i32, face: i32) {
        self.send(&PlayerHandAction { x, y, z, face, action });
    }

    /// `PlayerUsePacket` (15): the block clicked (y 255 / face -1 for an item used in the air).
    #[allow(clippy::too_many_arguments)]
    pub fn send_use(&mut self, x: i32, y: i32, z: i32, face: i32, item: &Option<ItemStack>, cursor: (f32, f32, f32)) {
        let item = item.as_ref().map(|s| NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: None });
        self.send(&PlayerUse { x, y, z, face, itemInHand: item, faceX: cursor.0, faceY: cursor.1, faceZ: cursor.2 });
    }

    pub fn send_slot(&mut self, slot: i32) {
        self.send(&SelectSlot { slot });
    }

    pub fn send_swing(&mut self) {
        let id = self.login.as_ref().map_or(0, |l| l.entity_id);
        self.send(&EntityAnimation { id, action: 1 });
    }

    /// `ClientStatusPacket(1)`: the respawn button.
    pub fn send_respawn(&mut self) {
        self.send(&ClientStatus { status: 1 });
    }

    /// Leaves as `Minecraft.stopWorld` / `ClientNetworkHandler.disconnect` does: the quit packet, then the socket closes.
    pub fn disconnect(&mut self) {
        if self.phase != Phase::Closed {
            self.conn.send(&Disconnect { reason: JString::from("disconnect.quitting") });
            self.conn.flush();
            self.phase = Phase::Closed;
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.disconnect();
    }
}
