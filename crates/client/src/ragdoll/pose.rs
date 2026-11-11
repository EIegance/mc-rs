//! World frame <-> model-space pivot + Euler angles of the player model, and the player rig (the six physical parts).
//!
//! The renderer draws a player as `translate(origin)`, `rotate(180 - yaw, Y)`, `scale(-1, -1, 1)`, `scale(0.9375)`, `translate(0, -LIFT, 0)`,
//! then each part as `translate(pivot * 1/16)`, `rotate Z, Y, X`. A ragdolled part is placed by overwriting its pivot and angles so that
//! this chain puts it where the physics says: `Root::model_pose` inverts the chain, `Root::world_frame` applies it.

use super::math::*;

/// `PlayerRenderer.applyScale`.
pub const K: f64 = 0.9375;
/// `1/16`: the model's pixel.
pub const PIXEL: f64 = 0.0625;
/// `glTranslatef(0, -24 * 0.0625 - 0.0078125, 0)` of `LivingEntityRenderer`.
pub const LIFT: f64 = 24.0 * PIXEL + 0.0078125;

/// The physical parts: head, body, right arm, left arm, right leg, left leg (the hat follows the head).
pub const PARTS: usize = 6;
pub const HEAD: usize = 0;
pub const BODY: usize = 1;
pub const R_ARM: usize = 2;
pub const L_ARM: usize = 3;
pub const R_LEG: usize = 4;
pub const L_LEG: usize = 5;

/// Index of each physical part in the model's seven (head, hat, body, right arm, left arm, right leg, left leg).
pub const MODEL_INDEX: [usize; PARTS] = [0, 2, 3, 4, 5, 6];

/// Where a part sits in the world: its pivot and its rotation (part axes in world axes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub pos: V3,
    pub rot: Q,
}

impl Frame {
    pub fn lerp(&self, o: &Frame, t: f64) -> Frame {
        Frame { pos: add(mul(self.pos, 1.0 - t), mul(o.pos, t)), rot: self.rot.slerp(o.rot, t) }
    }
}

/// What the model part holds: the pivot in pixels and the angles (x, y, z) in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartPose {
    pub pivot: [f32; 3],
    pub rot: [f32; 3],
}

/// The frame of the model: the entity's feet position (the renderer's translate) and the yaw the model is turned by (`rotate(180 - yaw)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Root {
    pub origin: V3,
    pub yaw_deg: f64,
}

impl Root {
    /// The rotation part of the chain without the scale: `rotate(180 - yaw, Y) * rotate(180, Z)` (the mirror of `scale(-1, -1, 1)`).
    fn lin(&self) -> M3 {
        m_mul(&rot_y((180.0 - self.yaw_deg).to_radians()), &rot_z(std::f64::consts::PI))
    }

    /// The world frame of a part with this pivot (pixels) and these angles.
    pub fn world_frame(&self, pivot_px: [f32; 3], rot: [f32; 3]) -> Frame {
        let l = self.lin();
        let m = [pivot_px[0] as f64 * PIXEL, pivot_px[1] as f64 * PIXEL - LIFT, pivot_px[2] as f64 * PIXEL];
        let pos = add(self.origin, mul(m_vec(&l, m), K));
        let r = m_mul(&l, &from_euler_zyx(rot[0] as f64, rot[1] as f64, rot[2] as f64));
        Frame { pos, rot: Q::from_m3(&r) }
    }

    /// The pivot and angles that put the part at `f`.
    pub fn model_pose(&self, f: &Frame) -> PartPose {
        let lt = m_t(&self.lin());
        let m = m_vec(&lt, mul(sub(f.pos, self.origin), 1.0 / K));
        let r = m_mul(&lt, &f.rot.to_m3());
        let e = to_euler_zyx(&r);
        PartPose { pivot: [(m[0] / PIXEL) as f32, ((m[1] + LIFT) / PIXEL) as f32, (m[2] / PIXEL) as f32], rot: [e[0] as f32, e[1] as f32, e[2] as f32] }
    }
}

/// How far a child may swing from its parent.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    /// Cone half-angle (radians) about the rest axis.
    Cone(f64),
    /// Forward / backward swing in the parent's y-z plane and sideways swing (radians). Forward is the model's -z.
    Hip { forward: f64, back: f64, side: f64 },
}

#[derive(Clone, Debug)]
pub struct RigPart {
    /// The box in the part's own frame, pixels.
    pub min: V3,
    pub max: V3,
    /// The pivot in the rest pose, pixels (model space).
    pub pivot: V3,
    pub mass: f64,
    pub parent: Option<usize>,
    /// The limit axis in the part's frame (the way the part points away from its joint at rest).
    pub axis: V3,
    pub limit: Limit,
    /// The twist limit about the axis (radians).
    pub twist: f64,
}

#[derive(Clone, Debug)]
pub struct Rig {
    pub parts: [RigPart; PARTS],
}

fn deg(d: f64) -> f64 {
    d.to_radians()
}

/// The player: the box and pivot of each part from the model definition, the joints and limits of the plan (neck 50 degrees, shoulders 150,
/// hips 110 forward / 30 sideways, twist +-45).
pub fn player_rig() -> Rig {
    let m = mc_model::defs::humanoid(0.0, 0.0, 64, 32);
    let part = |i: usize, mass: f64, parent: Option<usize>, axis: V3, limit: Limit| {
        let p = &m[MODEL_INDEX[i]];
        let b = &p.boxes[0];
        RigPart {
            min: [b.min[0] as f64, b.min[1] as f64, b.min[2] as f64],
            max: [b.max[0] as f64, b.max[1] as f64, b.max[2] as f64],
            pivot: [p.x as f64, p.y as f64, p.z as f64],
            mass,
            parent,
            axis,
            limit,
            twist: deg(45.0),
        }
    };
    let down = [0.0, 1.0, 0.0];
    let hip = Limit::Hip { forward: deg(110.0), back: deg(40.0), side: deg(30.0) };
    Rig {
        parts: [
            part(HEAD, 1.0, Some(BODY), [0.0, -1.0, 0.0], Limit::Cone(deg(50.0))),
            part(BODY, 3.0, None, [0.0, -1.0, 0.0], Limit::Cone(deg(180.0))),
            part(R_ARM, 1.0, Some(BODY), down, Limit::Cone(deg(150.0))),
            part(L_ARM, 1.0, Some(BODY), down, Limit::Cone(deg(150.0))),
            part(R_LEG, 1.5, Some(BODY), down, hip),
            part(L_LEG, 1.5, Some(BODY), down, hip),
        ],
    }
}

/// What the renderer needs to draw a limp player: the world frames of the six parts and how far the get-up blend is (0 = the ragdoll,
/// 1 = the animated standing pose).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimpPose {
    pub frames: [Frame; PARTS],
    pub blend: f32,
    pub root: Root,
}

impl LimpPose {
    /// The pose of the seven model parts (head, hat, body, right arm, left arm, right leg, left leg) given the poses the animation gave
    /// them: the ragdoll's frames, blended toward the animated ones by `blend`.
    pub fn apply(&self, animated: &[PartPose; 7]) -> [PartPose; 7] {
        let mut out = *animated;
        if self.blend >= 1.0 {
            return out;
        }
        let t = smoothstep(self.blend as f64);
        for (i, &mi) in MODEL_INDEX.iter().enumerate() {
            let a = self.root.world_frame(animated[mi].pivot, animated[mi].rot);
            out[mi] = self.root.model_pose(&self.frames[i].lerp(&a, t));
        }
        // the hat is drawn with the head
        out[1] = out[0];
        out
    }
}

pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The world frames of the six parts for the animated poses of the model (`poses`: head, hat, body, arms, legs).
pub fn frames_of(root: &Root, poses: &[PartPose; 7]) -> [Frame; PARTS] {
    std::array::from_fn(|i| root.world_frame(poses[MODEL_INDEX[i]].pivot, poses[MODEL_INDEX[i]].rot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_frame_and_model_pose_are_inverse() {
        let root = Root { origin: [10.5, 64.0, -3.25], yaw_deg: 37.0 };
        for (p, r) in [([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]), ([-5.0, 2.0, 0.0], [0.4, -0.3, 0.2]), ([1.9, 12.0, 0.1], [-1.2, 0.5, 0.05])] {
            let f = root.world_frame(p, r);
            let back = root.model_pose(&f);
            let f2 = root.world_frame(back.pivot, back.rot);
            assert!(len(sub(f.pos, f2.pos)) < 1e-4);
            assert!(len(sub(f.rot.rotate([0.0, 1.0, 0.0]), f2.rot.rotate([0.0, 1.0, 0.0]))) < 1e-4);
            for k in 0..3 {
                assert!((back.pivot[k] - p[k]).abs() < 1e-3, "{:?} {:?}", back.pivot, p);
            }
        }
    }

    #[test]
    fn the_rig_has_the_players_box_sizes_and_joints() {
        let rig = player_rig();
        let size = |i: usize| sub(rig.parts[i].max, rig.parts[i].min);
        assert_eq!(size(HEAD), [8.0, 8.0, 8.0]);
        assert_eq!(size(BODY), [8.0, 12.0, 4.0]);
        assert_eq!(size(R_ARM), [4.0, 12.0, 4.0]);
        assert_eq!(size(L_LEG), [4.0, 12.0, 4.0]);
        assert_eq!(rig.parts[BODY].parent, None);
        assert!(rig.parts.iter().enumerate().all(|(i, p)| i == BODY || p.parent == Some(BODY)));
        assert_eq!(rig.parts[R_ARM].pivot, [-5.0, 2.0, 0.0]);
    }
}
