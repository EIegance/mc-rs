//! RAGDOLL (docs/extensions/ragdoll/PLAN.md, slice RD-1): a key makes the own player collapse into a physics ragdoll, client side only.
//!
//! Not a setting: the key binding (`key.ragdoll`, unbound by default) is the control. The player entity never moves because of it and the
//! server sees a player standing still; only the drawn model changes. `sim` is the physics, `pose` the model-space conversion, this file
//! the life of a body (limp, getting up, the end conditions) and the frames the renderer reads.

pub mod math;
pub mod pose;
pub mod sim;
pub mod stream;

#[cfg(test)]
mod tests;

use math::*;
use mc_core::entity::Aabb;
use pose::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// `key.ragdoll`: the twenty-third binding, after Inventory Sorting's Deposit key. No default (code 0, shown as "None").
pub const KEY_INDEX: usize = 22;
pub const KEY_NAME: &str = "key.ragdoll";
pub const NO_KEY: i32 = 0;

/// The get-up blend: ticks from the ragdoll back to the standing pose (0.3 s).
pub const GET_UP_TICKS: u32 = 6;
/// A move of the player entity longer than this in one tick is a teleport: the body ends.
pub const TELEPORT_LIMIT: f64 = 8.0;
/// A change of the entity's horizontal velocity over this in one tick is a hit: the limp body is knocked along (D8).
const KNOCK_THRESHOLD: f64 = 0.1;

/// Whether Escape unbinds this key in Controls (it has no default).
pub fn unbindable(name: &str) -> bool {
    name == KEY_NAME
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Limp,
    /// Getting up, this many ticks into the blend.
    GettingUp(u32),
}

/// Why a body ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// The get-up blend finished.
    Done,
    Died,
    /// Another body of the player (a respawn).
    Respawn,
    Dimension,
    Teleport,
    Spectator,
    Sleeping,
    Mounted,
}

/// What the game tells a body once a tick.
#[derive(Clone, Copy, Debug)]
pub struct Status {
    /// The entity's feet.
    pub feet: V3,
    pub dimension: i32,
    pub entity: u64,
    pub dead: bool,
    pub spectator: bool,
    pub sleeping: bool,
    pub riding: bool,
    /// A movement or jump key is held.
    pub move_down: bool,
}

pub struct Limp {
    pub body: sim::Body,
    pub phase: Phase,
    /// The model's yaw while limp (the yaw at the collapse): the model's root does not turn with the player.
    pub yaw0: f32,
    entity: u64,
    dimension: i32,
    last_feet: V3,
    last_vel: V3,
    /// Movement keys count as "get up" only after all were released once since the collapse (the key that ran you in does not get you up).
    armed: bool,
}

impl Limp {
    #[allow(clippy::too_many_arguments)]
    pub fn start(rig: &Rig, frames: [Frame; PARTS], st: &Status, vel: V3, seed: u32, yaw0: f32) -> Limp {
        Limp {
            body: sim::Body::new(rig, frames, vel, seed, yaw0 as f64),
            phase: Phase::Limp,
            yaw0,
            entity: st.entity,
            dimension: st.dimension,
            last_feet: st.feet,
            last_vel: vel,
            armed: !st.move_down,
        }
    }

    pub fn is_limp(&self) -> bool {
        self.phase == Phase::Limp
    }

    /// The key again (or a movement key): the blend begins. Nothing while it already runs.
    pub fn get_up(&mut self) {
        if self.phase == Phase::Limp {
            self.phase = Phase::GettingUp(0);
        }
    }

    /// One game tick after the entity's. `Some(end)` removes the body.
    pub fn tick(&mut self, st: &Status, blocks: &mut dyn FnMut(&Aabb) -> Vec<Aabb>) -> Option<End> {
        if st.entity != self.entity {
            return Some(End::Respawn);
        }
        if st.dead {
            return Some(End::Died);
        }
        if st.dimension != self.dimension {
            return Some(End::Dimension);
        }
        if st.spectator {
            return Some(End::Spectator);
        }
        if st.sleeping {
            return Some(End::Sleeping);
        }
        if st.riding {
            return Some(End::Mounted);
        }
        if len(sub(st.feet, self.last_feet)) > TELEPORT_LIMIT {
            return Some(End::Teleport);
        }
        let vel = sub(st.feet, self.last_feet);
        let dv = sub(vel, self.last_vel);
        self.last_feet = st.feet;
        self.last_vel = vel;
        match self.phase {
            Phase::Limp => {
                if !st.move_down {
                    self.armed = true;
                } else if self.armed {
                    self.phase = Phase::GettingUp(0);
                }
            }
            Phase::GettingUp(_) => {}
        }
        match self.phase {
            Phase::Limp => {
                // a hit (knock-back of the entity) throws the body along; a landing's stop does not bounce it
                if dv[0].hypot(dv[2]) > KNOCK_THRESHOLD {
                    self.body.kick([dv[0], if dv[1] > 0.2 { dv[1] } else { 0.0 }, dv[2]]);
                }
                self.body.tick(blocks, &sim::Anchor { feet: st.feet });
                None
            }
            Phase::GettingUp(n) => {
                // (the ragdoll's frames are frozen: the blend starts from where the body lay)
                self.body.freeze();
                if n + 1 >= GET_UP_TICKS {
                    Some(End::Done)
                } else {
                    self.phase = Phase::GettingUp(n + 1);
                    None
                }
            }
        }
    }

    /// What the renderer reads, `partial` of the way through the tick.
    pub fn published(&self, partial: f32) -> Published {
        let (blend, limp) = match self.phase {
            Phase::Limp => (0.0, true),
            Phase::GettingUp(n) => (((n as f32 + partial) / GET_UP_TICKS as f32).min(1.0), false),
        };
        Published { frames: self.body.frames_lerp(partial as f64), blend, limp, yaw0: self.yaw0, whole: None }
    }
}

/// One body's frame for the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Published {
    pub frames: [Frame; PARTS],
    pub blend: f32,
    /// Limp: the model turns by `yaw0`; getting up: by the entity's body yaw.
    pub limp: bool,
    pub yaw0: f32,
    /// RAGDOLL V2: a mob corpse of one box: its frame (the box centre and turn) and the model's half height: the whole model turns with it.
    pub whole: Option<(Frame, f64)>,
}

/// The bodies by entity id (the own player's included).
#[derive(Default)]
pub struct Bodies {
    pub map: HashMap<u64, Limp>,
    /// RAGDOLL V2: the bodies the server simulates, by entity id.
    pub streamed: HashMap<u64, stream::Streamed>,
}

static ANY: AtomicBool = AtomicBool::new(false);
static PUBLISHED: RwLock<Option<Arc<HashMap<u64, Published>>>> = RwLock::new(None);

impl Bodies {
    /// Publishes the frames of every body for this frame's draw (the entity threads read them).
    pub fn publish(&self, partial: f32) {
        let mut m: HashMap<u64, Published> = self.map.iter().map(|(id, l)| (*id, l.published(partial))).collect();
        m.extend(self.streamed.iter().map(|(id, s)| (*id, s.published(partial))));
        set_published(m);
    }

    /// Ends every body (disconnect, leaving the world).
    pub fn clear(&mut self) {
        self.map.clear();
        self.streamed.clear();
        set_published(HashMap::new());
    }
}

impl Drop for Bodies {
    fn drop(&mut self) {
        if !self.map.is_empty() || !self.streamed.is_empty() {
            set_published(HashMap::new());
        }
    }
}

fn set_published(m: HashMap<u64, Published>) {
    ANY.store(!m.is_empty(), Ordering::Release);
    *PUBLISHED.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(m));
}

/// The published frame of the entity with this id, if it is a ragdoll now.
pub fn published(id: u64) -> Option<Published> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    PUBLISHED.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&id).copied())
}

/// The model poses of a posed humanoid (head, hat, body, right arm, left arm, right leg, left leg).
pub fn poses_of(h: &crate::entity_model::Humanoid) -> [PartPose; 7] {
    let one = |p: &mc_model::Part| PartPose { pivot: [p.x, p.y, p.z], rot: [p.rotation_x, p.rotation_y, p.rotation_z] };
    [one(&h.head), one(&h.hat), one(&h.body), one(&h.right_arm), one(&h.left_arm), one(&h.right_leg), one(&h.left_leg)]
}

/// The world frames of the player model in the pose `anim` gives it, for a model drawn from `root`.
pub fn start_frames(anim: &crate::entity_model::Anim, root: &Root) -> [Frame; PARTS] {
    let mut h = crate::entity_model::Humanoid::biped(0.0);
    h.setup(anim);
    frames_of(root, &poses_of(&h))
}
