//! RAGDOLL V2: the bodies the server simulates (`MCRS|Ragdoll` poses), drawn between the last two poses; at the end the limbs blend back to the
//! standing pose like RD-1's get-up. A mob corpse of one box turns the whole model (`Published::whole`).

use super::math::*;
use super::pose::{Frame, PARTS};
use super::{Published, GET_UP_TICKS};
use mc_net::ragdoll_channel as ch;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Limp,
    /// The server ended the body this many ticks ago: the blend to the standing pose (a corpse just stops being drawn).
    Ending(u32),
}

pub struct Streamed {
    prev: Vec<Frame>,
    cur: Vec<Frame>,
    /// A pose came this tick (else the drawing holds the last one).
    fresh: bool,
    pub feet: V3,
    pub flags: u8,
    pub phase: Phase,
    /// The model's yaw while limp (any: the frames are absolute); the entity's body yaw at the start.
    pub yaw0: f32,
    /// A corpse of one box: the model's feet below the box centre at the start (blocks).
    pub half_height: Option<f64>,
}

fn frames_of(feet: [f64; 3], parts: &[ch::PartPose]) -> Vec<Frame> {
    parts
        .iter()
        .map(|p| Frame {
            pos: [feet[0] + p.pos[0] as f64, feet[1] + p.pos[1] as f64, feet[2] + p.pos[2] as f64],
            rot: Q { x: p.rot[0] as f64, y: p.rot[1] as f64, z: p.rot[2] as f64, w: p.rot[3] as f64 },
        })
        .collect()
}

impl Streamed {
    /// The first pose of a body. `half_height`: the entity's half height when the body is one box.
    pub fn new(feet: [f64; 3], flags: u8, parts: &[ch::PartPose], yaw0: f32, half_height: f64) -> Streamed {
        let f = frames_of(feet, parts);
        Streamed { prev: f.clone(), cur: f, fresh: true, feet, flags, phase: Phase::Limp, yaw0, half_height: (parts.len() == 1).then_some(half_height) }
    }

    pub fn is_limp(&self) -> bool {
        self.phase == Phase::Limp
    }

    /// A new pose (a body that was ending starts again: a new collapse).
    pub fn pose(&mut self, feet: [f64; 3], flags: u8, parts: &[ch::PartPose]) {
        let f = frames_of(feet, parts);
        if f.len() != self.cur.len() || self.phase != Phase::Limp {
            self.prev = f.clone();
        } else if !self.fresh {
            self.prev = std::mem::replace(&mut self.cur, f.clone());
        }
        self.cur = f;
        self.fresh = true;
        self.feet = feet;
        self.flags = flags;
        self.phase = Phase::Limp;
    }

    /// The server ended the body: the player stands at `feet`.
    pub fn end(&mut self, feet: [f64; 3]) {
        self.prev = self.cur.clone();
        self.feet = feet;
        if self.phase == Phase::Limp {
            self.phase = Phase::Ending(0);
        }
    }

    /// Once a client tick (after the packets): the interpolation moves on; true when the body is over.
    pub fn tick(&mut self) -> bool {
        if !self.fresh {
            self.prev = self.cur.clone();
        }
        self.fresh = false;
        if let Phase::Ending(n) = self.phase {
            if n + 1 >= GET_UP_TICKS || self.half_height.is_some() {
                return true;
            }
            self.phase = Phase::Ending(n + 1);
        }
        false
    }

    /// The frames `partial` of the way from the last tick's pose to this one's.
    fn frames(&self, partial: f64) -> Vec<Frame> {
        self.prev.iter().zip(&self.cur).map(|(a, b)| a.lerp(b, partial)).collect()
    }

    pub fn published(&self, partial: f32) -> Published {
        let f = self.frames(partial as f64);
        let (blend, limp) = match self.phase {
            Phase::Limp => (0.0, true),
            Phase::Ending(n) => (((n as f32 + partial) / GET_UP_TICKS as f32).min(1.0), false),
        };
        if let Some(h) = self.half_height {
            let whole = f[0];
            return Published { frames: [whole; PARTS], blend, limp, yaw0: self.yaw0, whole: Some((whole, h)) };
        }
        let frames: [Frame; PARTS] = std::array::from_fn(|i| f.get(i).copied().unwrap_or(f[0]));
        Published { frames, blend, limp, yaw0: self.yaw0, whole: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(dx: f32) -> Vec<ch::PartPose> {
        (0..PARTS).map(|k| ch::PartPose { pos: [dx + k as f32 * 0.1, 0.5, 0.0], rot: [0.0, 0.0, 0.0, 1.0] }).collect()
    }

    #[test]
    fn the_drawing_goes_between_the_last_two_poses_and_holds_when_they_stop() {
        let mut s = Streamed::new([10.0, 64.0, 0.0], 0, &parts(0.0), 0.0, 0.9);
        s.tick();
        s.pose([10.0, 64.0, 0.0], 0, &parts(1.0));
        let mid = s.published(0.5).frames[0].pos[0];
        assert!((mid - 10.5).abs() < 1e-6, "{mid}");
        s.tick();
        // no pose this tick: the body holds where it is (no swinging between the two)
        s.tick();
        assert!((s.published(0.0).frames[0].pos[0] - 11.0).abs() < 1e-6);
        assert!((s.published(0.9).frames[0].pos[0] - 11.0).abs() < 1e-6);
    }

    #[test]
    fn the_end_blends_back_over_the_get_up_ticks() {
        let mut s = Streamed::new([0.0, 64.0, 0.0], 0, &parts(0.0), 0.0, 0.9);
        s.end([0.0, 64.0, 0.0]);
        assert!(!s.is_limp());
        let mut n = 0;
        while !s.tick() {
            n += 1;
            assert!(n < 20);
        }
        assert_eq!(n + 1, GET_UP_TICKS as usize);
        // a corpse of one box just goes
        let one = vec![ch::PartPose { pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0] }];
        let mut c = Streamed::new([0.0, 64.0, 0.0], 0, &one, 0.0, 0.9);
        assert!(c.published(0.0).whole.is_some());
        c.end([0.0; 3]);
        assert!(c.tick());
    }

    /// R1: the server starts a body from the model's angles the client sends: the frames are the ones the client draws.
    #[test]
    fn the_angles_the_client_sends_start_the_server_body_in_the_drawn_pose() {
        use crate::ragdoll::pose::MODEL_INDEX;
        let anim = crate::entity_model::Anim { walk: 2.0, speed: 0.8, yaw: 20.0, pitch: -10.0, item_right: 1, ..Default::default() };
        let root = crate::ragdoll::pose::Root { origin: [1.0, 64.0, 2.0], yaw_deg: 37.0 };
        let frames = crate::ragdoll::start_frames(&anim, &root);
        let mut h = crate::entity_model::Humanoid::biped(0.0);
        h.setup(&anim);
        let poses = crate::ragdoll::poses_of(&h);
        for (i, p) in mc_server::ragdoll::phys::PLAYER.iter().enumerate() {
            let angles = poses[MODEL_INDEX[i]].rot;
            let (pos, rot) = mc_server::ragdoll::phys::posed_frame(p, 37.0, angles);
            let (f, q) = (frames[i], Q { x: rot.x as f64, y: rot.y as f64, z: rot.z as f64, w: rot.w as f64 });
            // (the model's legs sit 0.1 pixel further back than the rig's rest pivot: `ModelBiped` z-fighting offset, 6 mm)
            assert!((f.pos[0] - 1.0 - pos.x as f64).abs() < 0.01 && (f.pos[1] - 64.0 - pos.y as f64).abs() < 0.01 && (f.pos[2] - 2.0 - pos.z as f64).abs() < 0.01, "part {i}");
            for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                assert!(len(sub(f.rot.rotate(axis), q.rotate(axis))) < 1e-4, "part {i}: {axis:?}");
            }
        }
    }

    #[test]
    fn the_server_rig_and_rest_frames_are_the_client_models() {
        let rig = crate::ragdoll::pose::player_rig();
        let root = crate::ragdoll::pose::Root { origin: [0.0; 3], yaw_deg: 37.0 };
        for (i, p) in mc_server::ragdoll::phys::PLAYER.iter().enumerate() {
            for (a, b) in [(rig.parts[i].min, p.min), (rig.parts[i].max, p.max), (rig.parts[i].pivot, p.pivot)] {
                assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-5), "part {i}: {a:?} {b:?}");
            }
            let (pos, rot) = mc_server::ragdoll::phys::rest_frame(p, 37.0);
            let f = root.world_frame([p.pivot[0] as f32, p.pivot[1] as f32, p.pivot[2] as f32], [0.0; 3]);
            assert!((f.pos[0] - pos.x as f64).abs() < 1e-5 && (f.pos[1] - pos.y as f64).abs() < 1e-5 && (f.pos[2] - pos.z as f64).abs() < 1e-5, "part {i}");
            let q = Q { x: rot.x as f64, y: rot.y as f64, z: rot.z as f64, w: rot.w as f64 };
            for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                let (a, b) = (f.rot.rotate(axis), q.rotate(axis));
                assert!(len(sub(a, b)) < 1e-5, "part {i}: {a:?} {b:?}");
            }
        }
    }
}
