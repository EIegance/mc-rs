//! RAGDOLL V2 (docs/extensions/ragdoll/PLAN.md section 9): the server simulates every ragdoll and streams its parts on `MCRS|Ragdoll`.
//!
//! - A player presses the ragdoll key (`Up::Collapse`): a [`phys::Body`] starts from the player's standing pose and speed. While it lasts the
//!   player entity is where the body is (the torso's x / z, the body's lowest point), the player's moves are not looked at, hits and knock-back
//!   kick the body, walking entities bump it, the fall distance of the torso gives vanilla's fall damage, a slam gives impact damage.
//! - Getting up (`Up::GetUp`, the key again or a move key): at once when the body is slow and supported, else queued until it is.
//! - A player who dies limp stays a ragdoll (the body stays in the world) until the respawn removes the entity.
//! - The easter egg: a mob a player killed may die as a ragdoll (`World::ragdoll_corpses_new`); the corpse rests, then goes with vanilla's puffs.
//!
//! With `ragdoll-physics` off every message is dropped (nothing starts); the corpses depend on `ragdoll_mob_odds` alone. With no ragdoll nothing
//! here runs beyond an emptiness check.

pub mod phys;

#[cfg(test)]
mod tests;

use crate::handler::with_player;
use crate::Net;
use mc_core::block::Material;
use mc_core::entity::{Aabb, Entity, Loot};
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::ragdoll_channel as ch;
use mc_net::JString;
use phys::{BlockBox, Body, Env, Liquid, Start};

/// Messages one player may send in a window of [`RATE_WINDOW`] ticks; the others are dropped.
pub const RATE_LIMIT: u8 = 4;
pub const RATE_WINDOW: i32 = 20;
/// A move of the player entity longer than this that the body did not make (a teleport): the body ends.
pub const TELEPORT_LIMIT: f64 = 8.0;
/// A corpse goes this many ticks after it settled ...
pub const CORPSE_REST: i32 = 60;
/// ... or this many after the death at the latest.
pub const CORPSE_MAX: i32 = 600;
/// A body below this (blocks) fell out of the world: a dead one stops, a corpse goes.
pub const VOID_FREEZE: f64 = -200.0;
/// A pose is sent when a part moved more than this (blocks) or turned more than about half a degree.
const SEND_MOVE: f64 = 1.0 / 256.0;
const SEND_TURN: f32 = 0.004;
/// Impact sounds: at least this many ticks apart, only for a touch this fast (blocks per tick), never louder than this.
const SOUND_GAP: i32 = 4;
const SOUND_MIN_SPEED: f64 = 0.15;
const SOUND_MAX_VOLUME: f32 = 0.45;
/// A damage's velocity (blocks per tick) under this is not a knock-back (one tick of gravity is 0.08).
const KICK_MIN: f64 = 0.1;

pub enum Kind {
    Player { get_up: bool, dead: bool },
    Corpse { age: i32, rested: i32 },
}

pub struct Ragdoll {
    pub body: Box<Body>,
    pub eid: u64,
    pub dim: i32,
    pub kind: Kind,
    /// Where the body put the entity last (a teleport is a move away from it).
    pub last_set: [f64; 3],
    /// The last spot a standing player fitted at the body's lowest point (the collapse point at first): where a get-up, a save or a quit puts a
    /// player whose body lies where no one can stand (a slit under a slab).
    pub safe: [f64; 3],
    /// The last pose sent (late viewers get it), and the frames in it.
    pub last_pose: Option<Vec<u8>>,
    sent: Vec<([f64; 3], [f32; 4])>,
    settled_sent: bool,
    /// Ticks until the next impact sound may play.
    sound_gap: i32,
}

/// The world's blocks for a body.
struct WorldEnv<'a>(&'a mut World);

impl Env for WorldEnv<'_> {
    fn boxes(&mut self, area: &Aabb) -> Vec<BlockBox> {
        let boxes = self.0.get_block_collisions(area);
        boxes
            .into_iter()
            .map(|b| {
                let id = self.0.get_block(((b.min_x + b.max_x) * 0.5).floor() as i32, (b.max_y - 0.01).floor() as i32, ((b.min_z + b.max_z) * 0.5).floor() as i32);
                // (ice, id 79: the slippery block of 1.6.4)
                BlockBox { b: [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z], friction: if id == 79 { 0.05 } else { 0.6 } }
            })
            .collect()
    }

    fn liquid(&mut self, x: i32, y: i32, z: i32) -> Liquid {
        match self.0.get_material(x, y, z) {
            Material::Water => Liquid::Water,
            Material::Lava => Liquid::Lava,
            _ => Liquid::None,
        }
    }
}

fn payload(data: Vec<u8>) -> CustomPayload {
    CustomPayload { channel: JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) }
}

/// The player rig for the humanoid mobs (their model is the player's biped).
fn humanoid(loot: &Loot) -> bool {
    matches!(loot, Loot::Zombie | Loot::Pigman | Loot::Skeleton)
}

/// The speed (blocks per tick) a collapse starts with: what a player can do (a sprint jump is 0.4 across, a fall 3.9 down), nothing else.
pub fn seed_vel(v: [f64; 3]) -> [f64; 3] {
    if !v.iter().all(|c| c.is_finite()) {
        return [0.0; 3];
    }
    let h = (v[0] * v[0] + v[2] * v[2]).sqrt();
    let k = if h > MAX_SEED_H { MAX_SEED_H / h } else { 1.0 };
    [v[0] * k, v[1].clamp(-MAX_SEED_FALL, MAX_SEED_UP), v[2] * k]
}

const MAX_SEED_H: f64 = 1.0;
const MAX_SEED_FALL: f64 = 4.0;
const MAX_SEED_UP: f64 = 1.0;

/// The model's angles of a biped (head, torso, right arm, left arm, right leg, left leg) walking: `ModelBiped.setRotationAngles`. `head_yaw` is
/// relative to the body (degrees), `arms_up` the zombie's raised arms.
pub fn biped_angles(walk: f32, speed: f32, head_yaw: f32, pitch: f32, arms_up: bool) -> [[f32; 3]; 6] {
    let (w, s) = (walk * 0.6662, speed.clamp(0.0, 1.0));
    let arm = |phase: f32| if arms_up { -std::f32::consts::PI / 2.2 } else { (w + phase).cos() * 2.0 * s * 0.5 };
    [
        [pitch.to_radians(), head_yaw.to_radians(), 0.0],
        [0.0; 3],
        [arm(std::f32::consts::PI), 0.0, 0.0],
        [arm(0.0), 0.0, 0.0],
        [w.cos() * 1.4 * s, 0.0, 0.0],
        [(w + std::f32::consts::PI).cos() * 1.4 * s, 0.0, 0.0],
    ]
}

/// A player's seed for the slump: its network id and the tick (no Random draw).
fn seed(nid: i32, tick: i32) -> u64 {
    (nid as u32 as u64) << 32 | tick as u32 as u64
}

impl Ragdoll {
    fn new(body: Body, eid: u64, dim: i32, kind: Kind) -> Ragdoll {
        let last_set = body.feet();
        Ragdoll { body: Box::new(body), eid, dim, kind, last_set, safe: last_set, last_pose: None, sent: Vec::new(), settled_sent: false, sound_gap: 0 }
    }

    fn flags(&self) -> u8 {
        let mut f = 0;
        if self.body.settled() {
            f |= ch::FLAG_SETTLED;
        }
        if matches!(self.kind, Kind::Player { get_up: true, .. }) {
            f |= ch::FLAG_GET_UP_QUEUED;
        }
        f
    }

    /// The pose message when the body moved since the last one (or just settled), else None.
    fn pose_if_moved(&mut self, nid: i32) -> Option<Vec<u8>> {
        let frames: Vec<([f64; 3], [f32; 4])> = (0..self.body.parts()).map(|i| self.body.frame(i)).collect();
        let settled = self.body.settled();
        let moved = self.sent.len() != frames.len()
            || frames.iter().zip(&self.sent).any(|((p, r), (q, s))| {
                (0..3).any(|k| (p[k] - q[k]).abs() > SEND_MOVE) || (0..4).any(|k| (r[k] - s[k]).abs() > SEND_TURN)
            });
        if !moved && (settled == self.settled_sent) {
            return None;
        }
        self.settled_sent = settled;
        let feet = self.body.feet();
        let parts = frames
            .iter()
            .map(|(p, r)| ch::PartPose { pos: [(p[0] - feet[0]) as f32, (p[1] - feet[1]) as f32, (p[2] - feet[2]) as f32], rot: *r })
            .collect();
        self.sent = frames;
        let data = ch::encode_down(&ch::Down::Pose { entity: nid, flags: self.flags(), feet, parts });
        self.last_pose = Some(data.clone());
        Some(data)
    }
}

impl Net {
    /// `MCRS|Ragdoll` from player `idx`.
    pub(crate) fn ragdoll_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if !self.ragdoll_physics {
            return;
        }
        let nid = self.players[idx].network_id;
        let now = self.ticks;
        // (every message counts against the window, an undecodable one too: a flood of garbage must not reach the log or the decoder)
        let rate = self.ragdoll_rate.entry(nid).or_insert((now, 0, false));
        if now.wrapping_sub(rate.0) >= RATE_WINDOW || now < rate.0 {
            *rate = (now, 0, false);
        }
        if rate.1 >= RATE_LIMIT {
            return;
        }
        rate.1 += 1;
        let Some(m) = data.and_then(ch::decode_up) else {
            if !rate.2 {
                rate.2 = true;
                eprintln!("[ragdoll] a message of {} bytes from player {} is not understood", data.map_or(0, <[u8]>::len), nid);
            }
            return;
        };
        let eid = self.players[idx].eid;
        match m {
            ch::Up::Collapse | ch::Up::CollapseFrom(_) => {
                if self.ragdolls.contains_key(&nid) {
                    return;
                }
                if !self.players[idx].teleported {
                    // (the limp client would never confirm the teleport or setback it still owes: the body would end and snap the player back)
                    eprintln!("[ragdoll] collapse of player {nid} refused: its last teleport is not confirmed yet");
                    return;
                }
                let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { return };
                if p.is_spectator() || p.living.health <= 0.0 || p.living.sleeping || p.base.vehicle.is_some() {
                    eprintln!("[ragdoll] collapse of player {nid} refused: spectator, dead, asleep or riding");
                    return;
                }
                let feet = [p.base.x, p.base.y, p.base.z];
                let (vel, yaw, pose) = match m {
                    // (the pose and the speed the client has now: it knows its own walk cycle and what it just did; a limit on what it may claim)
                    ch::Up::CollapseFrom(sd) => (seed_vel(sd.vel.map(f64::from)), f64::from(sd.yaw), Some(sd.angles)),
                    // (a server player's speed: the last tick's move)
                    _ => (seed_vel([p.base.x - p.base.prev_x, p.base.y - p.base.prev_y, p.base.z - p.base.prev_z]), p.living.body_yaw as f64, None),
                };
                let body = Body::new(&Start { rig: &phys::PLAYER, feet, yaw_deg: yaw, vel, seed: seed(nid, now), pose, boxed: false });
                let mut rd = Ragdoll::new(body, eid, world.dimension, Kind::Player { get_up: false, dead: false });
                rd.last_set = feet;
                world.ragdoll_limp.insert(eid);
                self.ragdolls.insert(nid, rd);
            }
            ch::Up::GetUp => {
                let Some(rd) = self.ragdolls.get_mut(&nid) else { return };
                if let Kind::Player { get_up, dead: false } = &mut rd.kind {
                    if rd.body.can_get_up() {
                        self.ragdoll_end_player(world, nid);
                    } else {
                        *get_up = true;
                    }
                }
            }
        }
    }

    /// Player `idx` sent a move: while it is a ragdoll the body places it (the move is not looked at; the player still ticks). True: handled.
    pub(crate) fn ragdoll_holds(&mut self, world: &mut World, idx: usize, eid: u64) -> bool {
        if self.ragdolls.is_empty() {
            return false;
        }
        let nid = self.players[idx].network_id;
        let Some(rd) = self.ragdolls.get(&nid).filter(|r| r.eid == eid) else { return false };
        let [x, y, z] = rd.last_set;
        self.server_tick_player(world, idx);
        if world.entity_map.contains_key(&eid) {
            with_player(world, eid, |_w, p| {
                let (yaw, pitch) = (p.base.yaw, p.living.pitch);
                World::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch);
                // (the player's own tick gave it gravity: the body has its own, a hit's knock-back must be the only velocity left)
                if !p.base.velocity_dirty {
                    (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z) = (0.0, 0.0, 0.0);
                }
            });
            self.player_manager_move(world, eid);
        }
        true
    }

    /// Once a tick per dimension: new corpses, every body of this dimension (its tick, the entity, the damage, the end), the poses.
    pub(crate) fn ragdoll_tick(&mut self, world: &mut World) {
        world.ragdoll_mob_odds = self.ragdoll_mob_odds;
        if !world.ragdoll_corpses_new.is_empty() {
            for eid in std::mem::take(&mut world.ragdoll_corpses_new) {
                self.ragdoll_start_corpse(world, eid);
            }
        }
        if self.ragdolls.is_empty() {
            if !world.ragdoll_limp.is_empty() {
                world.ragdoll_limp.clear();
            }
            return;
        }
        let dim = world.dimension;
        world.ragdoll_limp = self.ragdolls.values().filter(|r| r.dim == dim && matches!(r.kind, Kind::Player { .. })).map(|r| r.eid).collect();
        let nids: Vec<i32> = self.ragdolls.iter().filter(|(_, r)| r.dim == dim).map(|(n, _)| *n).collect();
        for nid in nids {
            let Some(mut rd) = self.ragdolls.remove(&nid) else { continue };
            let keep = match rd.kind {
                Kind::Player { .. } => self.ragdoll_tick_player(world, nid, &mut rd),
                Kind::Corpse { .. } => self.ragdoll_tick_corpse(world, nid, &mut rd),
            };
            if keep {
                if let Some(data) = rd.pose_if_moved(nid) {
                    self.ragdoll_send(rd.eid, nid, data);
                }
                self.ragdolls.insert(nid, rd);
            }
        }
    }

    /// The message to the owner (a player's own body) and to everyone tracking `nid` (only those that listed the channel get it).
    fn ragdoll_send(&mut self, eid: u64, nid: i32, data: Vec<u8>) {
        let tick = self.ticks;
        let pk = payload(data);
        if let Some(idx) = self.players.iter().position(|p| p.eid == eid) {
            self.send(idx, tick, &pk);
        }
        self.tracker_send_others(nid, &pk);
    }

    /// The pushes on a body from a hit's knock-back (the entity's velocity when `velocity_dirty`) and from living entities that walk into it.
    fn ragdoll_pushes(world: &mut World, rd: &mut Ragdoll) {
        if let Some(e) = world.entity_map.get_mut(&rd.eid) {
            let b = match e {
                Entity::Player(p) => &mut p.base,
                Entity::PathMob(m) => &mut m.base,
                _ => return,
            };
            // (only a hit's knock-back: `markDamaged` sets the flag; the server's own tick of the player gives it gravity, which is the body's)
            if b.velocity_dirty {
                // (the velocity is the knock-back alone: it is zeroed after every tick of the player. A damage without knock-back (fire, lava,
                // a cactus, a fall, suffocation) leaves little or none: no kick, so a burning body still settles)
                let dv = [b.velocity_x, b.velocity_y, b.velocity_z];
                if dv.iter().map(|c| c * c).sum::<f64>() > KICK_MIN * KICK_MIN {
                    rd.body.kick(dv);
                }
                b.velocity_dirty = false;
                (b.velocity_x, b.velocity_y, b.velocity_z) = (0.0, 0.0, 0.0);
            }
        }
        let t = rd.body.torso();
        let near = Aabb::new(t[0] - 1.2, t[1] - 1.2, t[2] - 1.2, t[0] + 1.2, t[1] + 1.2, t[2] + 1.2);
        // (the section lists: only the walkers near the body, not every entity of the world)
        let near_ids = world.ragdoll_walkers_in_box(rd.eid, &near);
        let bumps: Vec<([f64; 3], [f64; 3])> = near_ids
            .iter()
            .filter_map(|id| world.entity_map.get(id))
            .filter(|e| matches!(e, Entity::Player(_) | Entity::PathMob(_)))
            .filter_map(|e| {
                let b = e.base();
                let (dx, dz) = (b.x - b.prev_x, b.z - b.prev_z);
                // a walker's step pushes the part it walks into, away from it
                let speed = (dx * dx + dz * dz).sqrt();
                (speed > 0.02).then_some(([b.x, b.y + b.height as f64 * 0.3, b.z], [dx * 0.6, 0.02, dz * 0.6]))
            })
            .collect();
        for (at, dv) in bumps {
            rd.body.bump(at, dv);
        }
    }

    /// One tick of a player's body; false ends it (the message is sent here).
    fn ragdoll_tick_player(&mut self, world: &mut World, nid: i32, rd: &mut Ragdoll) -> bool {
        let eid = rd.eid;
        let Some(Entity::Player(p)) = world.entity_map.get(&eid) else {
            // (the entity is gone: a disconnect, a respawn; the tracker told the viewers)
            world.ragdoll_hold.remove(&eid);
            return false;
        };
        if !self.players.iter().any(|sp| sp.eid == eid) {
            // (the player is gone but its entity is not yet, e.g. kicked for idling this tick: the body ends, nothing is moved)
            let feet = rd.last_set;
            world.ragdoll_hold.remove(&eid);
            self.ragdoll_end_message(eid, nid, feet);
            return false;
        }
        let (pos, spectator, riding, health) = ([p.base.x, p.base.y, p.base.z], p.is_spectator(), p.base.vehicle.is_some(), p.living.health);
        let dead_now = health <= 0.0;
        let Kind::Player { get_up, dead } = &mut rd.kind else { unreachable!() };
        let moved = ((pos[0] - rd.last_set[0]).powi(2) + (pos[1] - rd.last_set[1]).powi(2) + (pos[2] - rd.last_set[2]).powi(2)).sqrt();
        if !*dead && (spectator || riding || moved > TELEPORT_LIMIT) {
            let feet = pos;
            self.ragdoll_end_message(eid, nid, feet);
            return false;
        }
        if dead_now && !*dead {
            // the body stays in the world until the respawn (user 2026-11-23); no more get-up, no more damage
            *dead = true;
            *get_up = false;
            world.ragdoll_hold.insert(eid);
        }
        let dead = *dead;
        if dead && rd.body.torso()[1] < VOID_FREEZE {
            // (a dead body that fell out of the world stops there: no steps, no poses, until the respawn)
            return true;
        }
        Self::ragdoll_pushes(world, rd);
        let out = rd.body.tick(&mut WorldEnv(world));
        let feet = rd.body.feet();
        if out.broken || !feet.iter().all(|c| c.is_finite()) {
            // (a solver blow-up: the player stands where the body was last good)
            let to = rd.last_set;
            if let Some(idx) = self.players.iter().position(|p| p.eid == eid) {
                let (yaw, pitch) = match world.entity_map.get(&eid) {
                    Some(Entity::Player(p)) => (p.base.yaw, p.living.pitch),
                    _ => (0.0, 0.0),
                };
                self.handler_teleport(world, idx, to[0], to[1], to[2], yaw, pitch);
            }
            world.ragdoll_hold.remove(&eid);
            self.ragdoll_end_message(eid, nid, to);
            return false;
        }
        // (the safety net: the player's position never ends up inside a block; the entity stays where the body last put it)
        let feet = if Self::feet_in_block(world, feet) { rd.last_set } else { feet };
        rd.last_set = feet;
        let impact = out.impact;
        with_player(world, eid, |w, p| {
            let (yaw, pitch) = (p.base.yaw, p.living.pitch);
            World::update_position_and_angles(&mut p.base, &mut p.living, feet[0], feet[1], feet[2], yaw, pitch);
            p.base.on_ground = out.supported;
            if !p.base.velocity_dirty {
                (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z) = (0.0, 0.0, 0.0);
            }
            if !dead {
                // vanilla's fall damage from the torso's fall (`Entity.checkFallDamage`): due on every hard stop (whichever part met the block
                // first, a bounce or a tumble down a slope included) and on a slow rest, not only when the torso and legs rest on a block
                if out.fall_eq > 0.0 {
                    p.base.fall_distance = p.base.fall_distance.max(out.fall_eq as f32);
                }
                w.player_check_fall(p, out.dy, out.land);
                if impact > 0.0 {
                    // the modern "flew into a wall": (speed lost * 10 - 3)
                    let d = (impact * 10.0 - 3.0) as f32;
                    if d > 0.0 {
                        w.player_take_damage(p, mc_core::world::mining::PlayerDamage::Fall, d);
                    }
                }
            }
        });
        if let Some(i) = world.player_ids.iter().position(|&e| e == eid) {
            world.players[i] = (feet[0], feet[1], feet[2]);
        }
        let at = rd.body.torso();
        Self::ragdoll_impact_sound(world, rd, out.hit, at);
        self.drain_entity_events(world);
        self.player_manager_move(world, eid);
        if !dead && self.ticks % 10 == 0 && out.supported {
            // (a spot where a standing player fits: for a get-up or a save when the body lies in a slit)
            let at = rd.body.feet();
            if let Some(spot) = phys::stand_spot(at, &mut |b| world.get_block_collisions(b)) {
                rd.safe = spot;
            }
        }
        if !dead && matches!(rd.kind, Kind::Player { get_up: true, .. }) && rd.body.can_get_up() {
            self.ragdoll_stand(world, nid, rd);
            return false;
        }
        true
    }

    /// A subtle sound for a part that hit a block: the block's step sound, quiet, louder with the speed, at most once per [`SOUND_GAP`] ticks.
    fn ragdoll_impact_sound(world: &mut World, rd: &mut Ragdoll, hit: Option<phys::Hit>, at: [f64; 3]) {
        rd.sound_gap = (rd.sound_gap - 1).max(0);
        let Some(h) = hit.filter(|h| rd.sound_gap == 0 && h.speed >= SOUND_MIN_SPEED) else { return };
        let id = world.get_block(h.block[0], h.block[1], h.block[2]);
        if id <= 0 {
            return;
        }
        let s = mc_core::bp_ext::bed::sounds_of(world.backports, id);
        let volume = (s.volume * (0.1 + h.speed as f32 * 0.35)).min(SOUND_MAX_VOLUME);
        rd.sound_gap = SOUND_GAP;
        world.entity_notify(mc_core::world::EntityEvent::Sound { name: s.step_sound, x: at[0], y: at[1], z: at[2], volume, pitch: s.pitch * 0.8, except: None });
    }

    /// The point just above `feet` (the player's feet at the body's lowest point) is inside a block's collision box.
    fn feet_in_block(world: &mut World, feet: [f64; 3]) -> bool {
        let (x, y, z) = (feet[0], feet[1] + 0.1, feet[2]);
        !world.get_block_collisions(&Aabb::new(x - 0.01, y, z - 0.01, x + 0.01, y + 0.01, z + 0.01)).is_empty()
    }

    /// One tick of a mob corpse; false ends it (released: the entity goes with vanilla's puffs at its next death tick).
    fn ragdoll_tick_corpse(&mut self, world: &mut World, nid: i32, rd: &mut Ragdoll) -> bool {
        let eid = rd.eid;
        if !world.entity_map.contains_key(&eid) {
            world.ragdoll_hold.remove(&eid);
            return false;
        }
        Self::ragdoll_pushes(world, rd);
        let out = rd.body.tick(&mut WorldEnv(world));
        let at = rd.body.torso();
        Self::ragdoll_impact_sound(world, rd, out.hit, at);
        let broken = out.broken || !rd.body.feet().iter().all(|c| c.is_finite()) || rd.body.torso()[1] < VOID_FREEZE;
        let feet = if broken { rd.last_set } else { rd.body.feet() };
        rd.last_set = feet;
        let settled = rd.body.settled() || broken;
        let Kind::Corpse { age, rested } = &mut rd.kind else { unreachable!() };
        *age += 1;
        if settled {
            *rested += 1;
        }
        let done = *rested >= CORPSE_REST || *age >= CORPSE_MAX || broken;
        if let Some(Entity::PathMob(m)) = world.entity_map.get_mut(&eid) {
            m.base.set_position(feet[0], feet[1], feet[2]);
            if done {
                // released: the next death tick is the 20th (the experience came at the real one: none again), the body goes with the puffs
                m.living.death_ticks = 19;
                m.living.player_hit_timer = 0;
            }
        }
        if done {
            world.ragdoll_hold.remove(&eid);
            self.ragdoll_end_message(eid, nid, feet);
            return false;
        }
        true
    }

    /// A mob that just died as a ragdoll (`living_die`'s dice): its corpse.
    fn ragdoll_start_corpse(&mut self, world: &mut World, eid: u64) {
        let Some(Entity::PathMob(m)) = world.entity_map.get(&eid) else {
            world.ragdoll_hold.remove(&eid);
            return;
        };
        let nid = m.base.network_id;
        let feet = [m.base.x, m.base.y, m.base.z];
        let vel = [m.base.velocity_x, m.base.velocity_y.max(0.0), m.base.velocity_z];
        let yaw = m.living.body_yaw as f64;
        let s = seed(nid, self.ticks);
        let body = if humanoid(&m.living.loot) {
            // (the mob dies mid-stride: its limbs start in the walk the model shows)
            let l = &m.living;
            let pose = Some(biped_angles(l.walk_animation_progress, l.walk_animation_speed, l.head_yaw - l.body_yaw, l.pitch, matches!(l.loot, Loot::Zombie | Loot::Pigman)));
            Body::new(&Start { rig: &phys::PLAYER, feet, yaw_deg: yaw, vel, seed: s, pose, boxed: false })
        } else {
            let (w, h) = (m.base.width as f64 * 0.5, m.base.height as f64 * 0.5);
            let rig = [phys::PartSpec { min: [-w, -h, -w], max: [w, h, w], pivot: [0.0; 3], mass: 5.0, parent: None, limits: [[0.0; 2]; 3] }];
            Body::new(&Start { rig: &rig, feet, yaw_deg: yaw, vel, seed: s, pose: None, boxed: true })
        };
        self.ragdolls.insert(nid, Ragdoll::new(body, eid, world.dimension, Kind::Corpse { age: 0, rested: 0 }));
    }

    /// The get-up of player `nid` now (the rule held, or the press found the body at rest).
    pub(crate) fn ragdoll_end_player(&mut self, world: &mut World, nid: i32) {
        if let Some(mut rd) = self.ragdolls.remove(&nid) {
            self.ragdoll_stand(world, nid, &mut rd);
        }
    }

    /// The player stands up where the body lies: the first spot from the body's feet up (quarter blocks, 2 blocks at most) where the player's
    /// box is free; the client is sent the position (as a teleport) and the end.
    fn ragdoll_stand(&mut self, world: &mut World, nid: i32, rd: &mut Ragdoll) {
        let feet = if rd.body.feet().iter().all(|c| c.is_finite()) { rd.body.feet() } else { rd.last_set };
        // (no spot where a standing player fits, e.g. the body slid through a slab slit: back to the last spot that fitted, never into the gap)
        let feet = phys::stand_spot(feet, &mut |b| world.get_block_collisions(b)).unwrap_or(rd.safe);
        let eid = rd.eid;
        if let Some(idx) = self.players.iter().position(|p| p.eid == eid) {
            let (yaw, pitch) = match world.entity_map.get(&eid) {
                Some(Entity::Player(p)) => (p.base.yaw, p.living.pitch),
                _ => (0.0, 0.0),
            };
            with_player(world, eid, |_w, p| {
                p.base.fall_distance = 0.0;
                (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z) = (0.0, 0.0, 0.0);
            });
            self.handler_teleport(world, idx, feet[0], feet[1], feet[2], yaw, pitch);
        }
        self.ragdoll_end_message(eid, nid, feet);
    }

    fn ragdoll_end_message(&mut self, eid: u64, nid: i32, feet: [f64; 3]) {
        self.ragdoll_send(eid, nid, ch::encode_down(&ch::Down::End { entity: nid, feet }));
    }

    /// The player entity of limp player `eid` as it is saved (a quit, the autosave, a stop): standing at the last spot that fitted, not at the body's
    /// lowest point (a slit, a wall), with no fall in progress. None: not limp.
    pub(crate) fn ragdoll_saved(&self, p: &mc_core::entity::PlayerEntity) -> Option<mc_core::entity::PlayerEntity> {
        if self.ragdolls.is_empty() {
            return None;
        }
        let rd = self.ragdolls.values().find(|r| r.eid == p.base.id && matches!(r.kind, Kind::Player { .. }))?;
        let mut q = p.clone();
        let [x, y, z] = rd.safe;
        q.base.set_position(x, y, z);
        q.base.fall_distance = 0.0;
        (q.base.velocity_x, q.base.velocity_y, q.base.velocity_z) = (0.0, 0.0, 0.0);
        Some(q)
    }

    /// Player `idx` is teleported (a command, a correction): a living player's body ends where the teleport puts it.
    pub(crate) fn ragdoll_teleported(&mut self, idx: usize, to: [f64; 3]) {
        let nid = self.players[idx].network_id;
        if matches!(self.ragdolls.get(&nid), Some(Ragdoll { kind: Kind::Player { dead: false, .. }, .. })) {
            if let Some(rd) = self.ragdolls.remove(&nid) {
                self.ragdoll_end_message(rd.eid, nid, to);
            }
        }
    }

    /// Player `pidx` now tracks `nid` (or just listed the channel): a ragdoll's last pose.
    pub(crate) fn ragdoll_state_to(&mut self, pidx: usize, nid: i32) {
        let Some(data) = self.ragdolls.get(&nid).and_then(|r| r.last_pose.clone()) else { return };
        let tick = self.ticks;
        self.send(pidx, tick, &payload(data));
    }

    /// The entity `nid` is gone (the viewers are told that by the tracker); the owner is told its body ended.
    pub(crate) fn ragdoll_forget(&mut self, nid: i32) {
        self.ragdoll_rate.remove(&nid);
        if let Some(rd) = self.ragdolls.remove(&nid) {
            if matches!(rd.kind, Kind::Player { .. }) {
                if let Some(idx) = self.players.iter().position(|p| p.eid == rd.eid) {
                    let tick = self.ticks;
                    self.send(idx, tick, &payload(ch::encode_down(&ch::Down::End { entity: nid, feet: rd.last_set })));
                }
            }
        }
    }
}
