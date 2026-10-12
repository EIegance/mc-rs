//! `EntityMap` and `TrackedEntity`: which players are told about which entities, and the movement, velocity and data
//! packets that follow.

use crate::{js, Net};
use mc_core::entity::Entity;
use mc_core::math_helper::{ceil_d, floor_d, floor_f};
use mc_core::world::{EntityEvent, World};
use mc_jvm::JavaHashMap;
use mc_net::packets::*;
use mc_net::packets_gen::*;
use mc_net::{NetItem, Packet};

/// `Entity.Size.roundCoordinate`.
fn round_coordinate(size: u8, coordinate: f64) -> i32 {
    let d = coordinate - (floor_d(coordinate) as f64 + 0.5);
    let f = floor_d(coordinate * 32.0);
    let c = ceil_d(coordinate * 32.0);
    match size {
        1 => {
            if if d < 0.0 { d >= -0.3125 } else { d >= 0.3125 } {
                f
            } else {
                c
            }
        }
        2 => {
            if if d < 0.0 { d >= -0.3125 } else { d >= 0.3125 } {
                c
            } else {
                f
            }
        }
        3 => {
            if d > 0.0 {
                f
            } else {
                c
            }
        }
        4 => {
            if if d < 0.0 { d >= -0.1875 } else { d >= 0.1875 } {
                f
            } else {
                c
            }
        }
        5 => {
            if if d < 0.0 { d >= -0.1875 } else { d >= 0.1875 } {
                c
            } else {
                f
            }
        }
        _ => {
            if d > 0.0 {
                c
            } else {
                f
            }
        }
    }
}

/// `Entity.Size` from the width (`setSize`): 1..=6.
fn size_of(width: f32) -> u8 {
    let w = width % 2.0f32;
    if w < 0.375 {
        1
    } else if w < 0.75 {
        2
    } else if w < 1.0 {
        3
    } else if w < 1.375 {
        4
    } else if w < 1.75 {
        5
    } else {
        6
    }
}

fn pitch_of(e: &Entity) -> f32 {
    match e {
        Entity::Player(p) => p.living.pitch,
        Entity::PathMob(c) => c.living.pitch,
        Entity::Bat(b) => b.living.pitch,
        Entity::Arrow(a) => a.pitch,
        Entity::Thrown(t) => t.pitch,
        _ => 0.0,
    }
}

fn head_yaw_of(e: &Entity) -> f32 {
    match e {
        Entity::Player(p) => p.living.head_yaw,
        Entity::PathMob(c) => c.living.head_yaw,
        Entity::Bat(b) => b.living.head_yaw,
        _ => 0.0,
    }
}

fn is_living(e: &Entity) -> bool {
    matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_))
}

/// `EntityMap.onEntityAdded`: (tracking range, update interval, sync velocity), or None for an entity that is not tracked.
fn track_params(e: &Entity) -> Option<(i32, i32, bool)> {
    Some(match e {
        Entity::Player(_) => (512, 2, false),
        Entity::Arrow(_) => (64, 20, false),
        Entity::Thrown(_) => (64, 10, true),
        Entity::Item(_) => (64, 20, true),
        Entity::Bat(_) => (80, 3, false),
        Entity::PathMob(c) if c.kind == mc_core::entity::MobKind::Squid => (64, 3, true),
        Entity::PathMob(_) => (80, 3, true),
        Entity::PrimedTnt(_) => (160, 10, true),
        Entity::FallingBlock(_) => (160, 20, true),
    })
}

fn net_item(s: &mc_core::item::ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: s.nbt.clone().map(|c| mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: c }) }
}

/// The synced data an entity registers (in `registerSyncedData` order), with the registration values.
fn registration(e: &Entity) -> Vec<(i32, SyncedValue)> {
    use SyncedValue::*;
    let mut v = vec![(0, Byte(0)), (1, Short(300))];
    match e {
        Entity::Player(_) => {
            v.extend([(7, Int(0)), (8, Byte(0)), (9, Byte(0)), (6, Float(1.0)), (16, Byte(0)), (17, Float(0.0)), (18, Int(0))]);
        }
        Entity::Item(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::Thrown(_) => {}
        Entity::Arrow(_) => v.push((16, Byte(0))),
        _ => panic!("tracking this entity's synced data is not ported"),
    }
    v
}

/// The values the entity's state implies now (what `update` calls would have stored).
fn current(e: &Entity) -> Vec<(i32, SyncedValue)> {
    use SyncedValue::*;
    let mut v = vec![(0, Byte(e.base().fire_flag as i8)), (1, Short(300))];
    match e {
        Entity::Player(p) => {
            v.extend([
                (7, Int(0)),
                (8, Byte(0)),
                (9, Byte(0)),
                (6, Float(p.living.health)),
                (16, Byte(0)),
                (17, Float(p.living.absorption)),
                (18, Int(0)),
            ]);
        }
        Entity::Arrow(a) => v.push((16, Byte(a.critical as i8))),
        _ => {}
    }
    v
}

/// One `TrackedEntity`.
#[derive(Debug)]
pub struct Tracked {
    pub eid: u64,
    pub network_id: i32,
    range: i32,
    interval: i32,
    sync_velocity: bool,
    last_x: i32,
    last_y: i32,
    last_z: i32,
    last_yaw: i32,
    last_pitch: i32,
    last_head_yaw: i32,
    vx: f64,
    vy: f64,
    vz: f64,
    ticks: i32,
    x: f64,
    y: f64,
    z: f64,
    initialized: bool,
    ticks_without_vehicle: i32,
    riding: bool,
    pub moved: bool,
    /// The players tracking it (their network ids; a `HashSet<ServerPlayerEntity>`).
    players: JavaHashMap<(), i32>,
    synced: SyncedData,
    /// The item stack version the synced entry has seen.
    item_version: u32,
    /// The attributes changed since the last packet (name, base): `getTracked()`.
    tracked_attrs: Vec<(&'static str, f64)>,
}

/// `EntityMap`.
pub struct EntityMap {
    entities: JavaHashMap<Option<Tracked>, i32>,
    view_distance: i32,
}

impl EntityMap {
    pub fn new(view_distance: i32) -> Self {
        Self { entities: JavaHashMap::new(), view_distance }
    }
    pub fn is_tracked(&self, network_id: i32) -> bool {
        self.entities.contains_key(&network_id)
    }
}

fn dv(v: f64) -> i32 {
    let c = v.clamp(-3.9, 3.9);
    // (int)(v * 8000.0), with the clamps as written (-3.9 / 3.9 applied one component at a time)
    (c * 8000.0) as i32
}

impl Net {
    fn tracked_mut(&mut self, nid: i32) -> &mut Tracked {
        self.entity_map.entities.get_mut(&nid).and_then(|t| t.as_mut()).expect("a tracked entity")
    }

    fn player_by_network_id(&self, nid: i32) -> usize {
        self.players.iter().position(|p| p.network_id == nid).expect("a connected player")
    }

    /// `TrackedEntity.sendPacket(packet)`: to the players tracking it.
    fn tracker_send(&mut self, nid: i32, packet: &dyn Packet) {
        let tick = self.ticks;
        let players: Vec<i32> = self.tracked_mut(nid).players.key_list();
        for p in players {
            let idx = self.player_by_network_id(p);
            self.send(idx, tick, packet);
        }
    }

    /// `TrackedEntity.sendPacketToAll(packet)`: and to the entity itself if it is a player.
    fn tracker_send_all(&mut self, world: &World, eid: u64, nid: i32, packet: &dyn Packet) {
        self.tracker_send(nid, packet);
        if matches!(world.entity_map.get(&eid), Some(Entity::Player(_))) {
            let tick = self.ticks;
            let idx = self.player_by_network_id(nid);
            self.send(idx, tick, packet);
        }
    }

    /// `EntityMap.onEntityAdded` / `onEntityRemoved`.
    pub(crate) fn entity_event_impl(&mut self, world: &mut World, ev: EntityEvent) {
        match ev {
            EntityEvent::Added(eid) => self.on_entity_added(world, eid),
            EntityEvent::Removed(eid) => self.on_entity_removed(world, eid),
        }
    }

    fn on_entity_added(&mut self, world: &mut World, eid: u64) {
        let e = &world.entity_map[&eid];
        let Some((range, interval, sync_velocity)) = track_params(e) else { return };
        let is_player = matches!(e, Entity::Player(_));
        let range = range.min(self.entity_map.view_distance);
        let b = e.base();
        let nid = b.network_id;
        assert!(!self.entity_map.entities.contains_key(&nid), "Entity is already tracked!");
        // the synced data: registered with the defaults, then the state the entity is in
        let mut synced = SyncedData::new();
        for (id, v) in registration(e) {
            synced.register(id, v).unwrap();
        }
        let mut item_version = 0;
        if let Entity::Item(it) = e {
            synced.add(10, 5);
            synced.update(10, SyncedValue::Item(Some(net_item(&it.stack))), true);
            synced.mark_dirty(10);
            item_version = it.synced_version;
        }
        for (id, v) in current(e) {
            synced.update(id, v, false);
        }
        let mut tracked_attrs = Vec::new();
        if is_player {
            // LivingEntity.initAttributes: an AI-less entity's movement speed base is set to 0.1F (tracked)
            tracked_attrs.push(("generic.movementSpeed", 0.1f32 as f64));
        }
        let t = Tracked {
            eid,
            network_id: nid,
            range,
            interval,
            sync_velocity,
            last_x: floor_d(b.x * 32.0),
            last_y: floor_d(b.y * 32.0),
            last_z: floor_d(b.z * 32.0),
            last_yaw: floor_f(b.yaw * 256.0f32 / 360.0f32),
            last_pitch: floor_f(pitch_of(e) * 256.0f32 / 360.0f32),
            last_head_yaw: floor_f(head_yaw_of(e) * 256.0f32 / 360.0f32),
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            ticks: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            initialized: false,
            ticks_without_vehicle: 0,
            riding: false,
            moved: false,
            players: JavaHashMap::new(),
            synced,
            item_version,
            tracked_attrs,
        };
        self.entity_map.entities.insert(nid, Some(t));
        // startTracking: updatePlayers(world.players)
        let players: Vec<i32> = self.players.iter().map(|p| p.network_id).filter(|&p| p != 0).collect();
        if is_player {
            // onEntityAdded(player): every other tracked entity is offered to the new player
            // (done below, after this entity itself is tracked)
        }
        for p in &players {
            self.tracker_update_player(world, nid, *p);
        }
        if is_player {
            let me = nid;
            let others: Vec<i32> = self.entity_map.entities.key_list().into_iter().filter(|&k| k != me).collect();
            for k in others {
                self.tracker_update_player(world, k, me);
            }
        }
    }

    fn on_entity_removed(&mut self, world: &mut World, eid: u64) {
        let Some(e) = world.removed_entities.get(&eid).or_else(|| world.entity_map.get(&eid)) else { return };
        let nid = e.base().network_id;
        let is_player = matches!(e, Entity::Player(_));
        if is_player {
            for k in self.entity_map.entities.key_list() {
                self.tracker_remove_player(k, nid);
            }
        }
        if let Some(Some(t)) = self.entity_map.entities.remove(&nid) {
            // onRemoved: every player tracking it is told
            for p in t.players.key_list() {
                let idx = self.player_by_network_id(p);
                self.players[idx].removed_entities.push(nid);
            }
        }
    }

    /// `TrackedEntity.removePlayer(player)`.
    fn tracker_remove_player(&mut self, nid: i32, player: i32) {
        let t = self.tracked_mut(nid);
        if t.players.contains_key(&player) {
            t.players.remove(&player);
            let idx = self.player_by_network_id(player);
            self.players[idx].removed_entities.push(nid);
        }
    }

    /// `TrackedEntity.isInViewOfPlayer`.
    fn in_view_of_player(&self, world: &World, nid: i32, player: i32) -> bool {
        let t = self.entity_map.entities.get(&nid).and_then(|t| t.as_ref()).unwrap();
        let b = world.entity_map[&t.eid].base();
        let idx = self.player_by_network_id(player);
        self.chunk_within_view(idx, b.chunk_x, b.chunk_z)
    }

    /// `TrackedEntity.updatePlayer(player)`.
    pub(crate) fn tracker_update_player(&mut self, world: &mut World, nid: i32, player: i32) {
        if nid == player {
            return;
        }
        let (range, lx, lz, eid) = {
            let t = self.tracked_mut(nid);
            (t.range, t.last_x, t.last_z, t.eid)
        };
        let pidx = self.player_by_network_id(player);
        let (px, pz) = match &world.entity_map[&self.players[pidx].eid] {
            Entity::Player(p) => (p.base.x, p.base.z),
            _ => unreachable!(),
        };
        let dx = px - (lx / 32) as f64;
        let dz = pz - (lz / 32) as f64;
        let r = range as f64;
        let tick = self.ticks;
        if dx >= -r && dx <= r && dz >= -r && dz <= r {
            let has = self.tracked_mut(nid).players.contains_key(&player);
            let teleporting = world.entity_map[&eid].base().teleporting;
            if !has && (self.in_view_of_player(world, nid, player) || teleporting) {
                self.tracked_mut(nid).players.insert(player, ());
                let e = &world.entity_map[&eid];
                let pkt = self.create_add_packet(world, nid, e);
                self.send(pidx, tick, pkt.as_ref());
                let e = &world.entity_map[&eid];
                if !self.tracked_mut(nid).synced.is_empty() {
                    let all = self.tracked_mut(nid).synced.get_all();
                    self.send(pidx, tick, &EntityData { id: nid, dataEntries: all });
                }
                if is_living(e) {
                    // the trackable attributes (maxHealth, movementSpeed) of a living entity: not ported
                    if !matches!(e, Entity::Player(_)) {
                        panic!("tracking a living entity's attributes is not ported");
                    }
                }
                let (vx, vy, vz) = {
                    let b = e.base();
                    (b.velocity_x, b.velocity_y, b.velocity_z)
                };
                let sync_velocity = {
                    let t = self.tracked_mut(nid);
                    t.vx = vx;
                    t.vy = vy;
                    t.vz = vz;
                    t.sync_velocity
                };
                if sync_velocity && !is_living(e) {
                    self.send(pidx, tick, &velocity_packet(nid, vx, vy, vz));
                }
            }
        } else if self.tracked_mut(nid).players.contains_key(&player) {
            self.tracked_mut(nid).players.remove(&player);
            self.players[pidx].removed_entities.push(nid);
        }
    }

    /// `TrackedEntity.updatePlayers(players)`.
    fn tracker_update_players(&mut self, world: &mut World, nid: i32) {
        let players: Vec<i32> = self.players.iter().map(|p| p.network_id).collect();
        for p in players {
            self.tracker_update_player(world, nid, p);
        }
    }

    /// `TrackedEntity.createAddEntityPacket()`.
    fn create_add_packet(&mut self, _world: &World, nid: i32, e: &Entity) -> Box<dyn Packet> {
        let b = e.base();
        let add = |type_: i32, data: i32| -> AddEntity {
            let mut p = AddEntity {
                id: b.network_id,
                x: floor_d(b.x * 32.0),
                y: floor_d(b.y * 32.0),
                z: floor_d(b.z * 32.0),
                pitch: floor_f(pitch_of(e) * 256.0f32 / 360.0f32),
                yaw: floor_f(b.yaw * 256.0f32 / 360.0f32),
                type_,
                data,
                velocityX: 0,
                velocityY: 0,
                velocityZ: 0,
            };
            if data > 0 {
                p.velocityX = dv(b.velocity_x);
                p.velocityY = dv(b.velocity_y);
                p.velocityZ = dv(b.velocity_z);
            }
            p
        };
        match e {
            Entity::Item(_) => Box::new(add(2, 1)),
            Entity::Player(p) => {
                Box::new(AddPlayer {
                    id: b.network_id,
                    name: js(&p.name),
                    x: floor_d(b.x * 32.0),
                    y: floor_d(b.y * 32.0),
                    z: floor_d(b.z * 32.0),
                    yaw: (b.yaw * 256.0f32 / 360.0f32) as i32 as i8,
                    pitch: (p.living.pitch * 256.0f32 / 360.0f32) as i32 as i8,
                    itemInHand: 0,
                    syncedData: Some(self.tracked_mut(nid).synced.clone()),
                    dataEntries: None,
                })
            }
            Entity::FallingBlock(f) => Box::new(add(70, f.block | f.metadata << 16)),
            Entity::PrimedTnt(_) => Box::new(add(50, 0)),
            Entity::Arrow(a) => {
                // the shooter is not modelled: the arrow names itself
                let _ = a;
                Box::new(add(60, b.network_id))
            }
            Entity::Thrown(_) => panic!("tracking thrown entities is not ported"),
            _ => panic!("tracking this entity is not ported"),
        }
    }

    /// `EntityMap.addPlayer(player, chunk)`: the tracked entities standing in the chunk are offered to the player.
    pub(crate) fn entity_map_add_player(&mut self, world: &mut World, player_nid: i32, cx: i32, cz: i32) {
        for k in self.entity_map.entities.key_list() {
            if k == player_nid {
                continue;
            }
            let eid = self.tracked_mut(k).eid;
            let b = world.entity_map[&eid].base();
            if b.chunk_x == cx && b.chunk_z == cz {
                self.tracker_update_player(world, k, player_nid);
            }
        }
    }

    /// `EntityMap.tick()`.
    pub(crate) fn entity_map_tick(&mut self, world: &mut World) {
        let keys = self.entity_map.entities.key_list();
        let mut moved_players = Vec::new();
        for nid in keys {
            self.tracker_tick(world, nid);
            let t = self.tracked_mut(nid);
            if t.moved && matches!(world.entity_map.get(&t.eid), Some(Entity::Player(_))) {
                moved_players.push(nid);
            }
        }
        for p in moved_players {
            for k in self.entity_map.entities.key_list() {
                if k != p {
                    self.tracker_update_player(world, k, p);
                }
            }
        }
    }

    /// `TrackedEntity.tick(players)`.
    fn tracker_tick(&mut self, world: &mut World, nid: i32) {
        let eid = self.tracked_mut(nid).eid;
        let tick = self.ticks;
        // the entity's synced data follows its state (see `current`)
        {
            let e = &world.entity_map[&eid];
            let t = self.tracked_mut(nid);
            for (id, v) in current(e) {
                t.synced.update(id, v, false);
            }
            if let Entity::Item(it) = e {
                if it.synced_version != t.item_version {
                    t.item_version = it.synced_version;
                    t.synced.update(10, SyncedValue::Item(Some(net_item(&it.stack))), false);
                    t.synced.mark_dirty(10);
                }
            }
        }
        let b = world.entity_map[&eid].base().clone();
        let e_pitch = pitch_of(&world.entity_map[&eid]);
        let head = head_yaw_of(&world.entity_map[&eid]);
        let size = size_of(b.width);
        self.tracked_mut(nid).moved = false;
        let far = {
            let t = self.tracked_mut(nid);
            let (dx, dy, dz) = (b.x - t.x, b.y - t.y, b.z - t.z);
            !t.initialized || dx * dx + dy * dy + dz * dz > 16.0
        };
        if far {
            let t = self.tracked_mut(nid);
            t.x = b.x;
            t.y = b.y;
            t.z = b.z;
            t.initialized = true;
            t.moved = true;
            self.tracker_update_players(world, nid);
        }
        // (no vehicles, no item frames)
        let (ticks, interval) = {
            let t = self.tracked_mut(nid);
            (t.ticks, t.interval)
        };
        let dirty = self.tracked_mut(nid).synced.is_dirty();
        let is_arrow = matches!(world.entity_map[&eid], Entity::Arrow(_));
        if ticks % interval == 0 || b.velocity_dirty || dirty {
            {
                let t = self.tracked_mut(nid);
                t.ticks_without_vehicle += 1;
            }
            let nx = round_coordinate(size, b.x);
            let ny = floor_d(b.y * 32.0);
            let nz = round_coordinate(size, b.z);
            let yaw = floor_f(b.yaw * 256.0f32 / 360.0f32);
            let pitch = floor_f(e_pitch * 256.0f32 / 360.0f32);
            let (lx, ly, lz, lyaw, lpitch, twv, riding) = {
                let t = self.tracked_mut(nid);
                (t.last_x, t.last_y, t.last_z, t.last_yaw, t.last_pitch, t.ticks_without_vehicle, t.riding)
            };
            let (ddx, ddy, ddz) = (nx.wrapping_sub(lx), ny.wrapping_sub(ly), nz.wrapping_sub(lz));
            let mut pkt: Option<Box<dyn Packet>> = None;
            let moved = ddx.abs() >= 4 || ddy.abs() >= 4 || ddz.abs() >= 4 || ticks % 60 == 0;
            let turned = (yaw - lyaw).abs() >= 4 || (pitch - lpitch).abs() >= 4;
            if ticks > 0 || is_arrow {
                if !(-128..128).contains(&ddx) || !(-128..128).contains(&ddy) || !(-128..128).contains(&ddz) || twv > 400 || riding {
                    self.tracked_mut(nid).ticks_without_vehicle = 0;
                    pkt = Some(Box::new(EntityTeleport { id: nid, x: nx, y: ny, z: nz, yaw: yaw as i8, pitch: pitch as i8 }));
                } else if moved && turned {
                    pkt = Some(Box::new(EntityMovePositionAndAngles { id: nid, dx: ddx as i8, dy: ddy as i8, dz: ddz as i8, yaw: yaw as i8, pitch: pitch as i8, hasAngles: true }));
                } else if moved {
                    pkt = Some(Box::new(EntityMovePosition { id: nid, dx: ddx as i8, dy: ddy as i8, dz: ddz as i8, yaw: 0, pitch: 0, hasAngles: false }));
                } else if turned {
                    pkt = Some(Box::new(EntityMoveAngles { id: nid, dx: 0, dy: 0, dz: 0, yaw: yaw as i8, pitch: pitch as i8, hasAngles: true }));
                }
            }
            if self.tracked_mut(nid).sync_velocity {
                let t = self.tracked_mut(nid);
                let (dvx, dvy, dvz) = (b.velocity_x - t.vx, b.velocity_y - t.vy, b.velocity_z - t.vz);
                let d2 = dvx * dvx + dvy * dvy + dvz * dvz;
                if d2 > 0.02 * 0.02 || d2 > 0.0 && b.velocity_x == 0.0 && b.velocity_y == 0.0 && b.velocity_z == 0.0 {
                    t.vx = b.velocity_x;
                    t.vy = b.velocity_y;
                    t.vz = b.velocity_z;
                    let p = velocity_packet(nid, b.velocity_x, b.velocity_y, b.velocity_z);
                    self.tracker_send(nid, &p);
                }
            }
            if let Some(p) = pkt {
                self.tracker_send(nid, p.as_ref());
            }
            self.send_data_and_attributes(world, eid, nid);
            let t = self.tracked_mut(nid);
            if moved {
                t.last_x = nx;
                t.last_y = ny;
                t.last_z = nz;
            }
            if turned {
                t.last_yaw = yaw;
                t.last_pitch = pitch;
            }
            t.riding = false;
            let h = floor_f(head * 256.0f32 / 360.0f32);
            if (h - t.last_head_yaw).abs() >= 4 {
                t.last_head_yaw = h;
                self.tracker_send(nid, &EntityHeadAngles { id: nid, headYaw: h as i8 });
            }
            world.entity_map.get_mut(&eid).unwrap().base_mut().velocity_dirty = false;
        }
        self.tracked_mut(nid).ticks += 1;
        let damaged = world.entity_map[&eid].base().damaged;
        if damaged {
            let (vx, vy, vz) = (b.velocity_x, b.velocity_y, b.velocity_z);
            let _ = tick;
            let p = velocity_packet(nid, vx, vy, vz);
            self.tracker_send_all(world, eid, nid, &p);
            world.entity_map.get_mut(&eid).unwrap().base_mut().damaged = false;
        }
    }

    /// `TrackedEntity.sendDataAndAttributes()`.
    fn send_data_and_attributes(&mut self, world: &World, eid: u64, nid: i32) {
        if self.tracked_mut(nid).synced.is_dirty() {
            let list = self.tracked_mut(nid).synced.collect_dirty();
            let p = EntityData { id: nid, dataEntries: list };
            self.tracker_send_all(world, eid, nid, &p);
        }
        if is_living(&world.entity_map[&eid]) {
            let attrs = std::mem::take(&mut self.tracked_mut(nid).tracked_attrs);
            if !attrs.is_empty() {
                let entries = attrs.iter().map(|(n, base)| AttrEntry { id: js(n), baseValue: *base, modifiers: Vec::new() }).collect();
                let p = EntityAttributes { id: nid, entries };
                self.tracker_send_all(world, eid, nid, &p);
            }
        }
    }
}

/// `new EntityVelocityPacket(id, vx, vy, vz)`.
fn velocity_packet(id: i32, x: f64, y: f64, z: f64) -> EntityVelocity {
    EntityVelocity { id, velocityX: dv(x), velocityY: dv(y), velocityZ: dv(z) }
}
