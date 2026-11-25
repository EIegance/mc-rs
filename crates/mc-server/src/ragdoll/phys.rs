//! One ragdoll's rigid-body simulation (RAGDOLL V2, docs/extensions/ragdoll/PLAN.md section 9.2): Rapier bodies for the parts, spherical joints
//! with limits, the block collision boxes around the body as fixed colliders, liquids, the get-up rule. No `World` here: the blocks come through
//! [`Env`], so the tests run on a fake floor.
//!
//! Units: blocks and seconds (gravity 32 blocks/s^2 = vanilla's 0.08 blocks/tick^2). The simulation runs in a local frame around `origin` (f32 near
//! 0, the world position in f64). A part's rigid body pose IS its frame of the client's `ragdoll::pose` (the pivot in the world and the rotation of
//! the model's axes), so the poses go to the renderer unchanged.

use mc_core::entity::Aabb;
use rapier3d::prelude::*;

/// `1/16`: the model's pixel.
pub const PIXEL: f64 = 0.0625;
/// `PlayerRenderer.applyScale`.
pub const K: f64 = 0.9375;
/// `LivingEntityRenderer`'s lift (`24 * 0.0625 + 0.0078125`).
pub const LIFT: f64 = 24.0 * PIXEL + 0.0078125;
/// Steps of 1/60 s per server tick.
pub const SUBSTEPS: usize = 3;
pub const GRAVITY: f32 = 32.0;
/// The get-up rule (user 2026-11-23): the torso slower than this (blocks per tick) ...
pub const GET_UP_SPEED: f64 = 0.15;
/// ... turning slower than this (radians per tick) ...
pub const GET_UP_SPIN: f64 = 0.25;
/// ... and a part resting on a block (its bottom within this of the block's top).
pub const SUPPORT_GAP: f64 = 0.08;
/// A torso that loses more horizontal speed than this in a tick (blocks per tick) slammed into something: `(lost * 10 - 3)` damage (the modern
/// "flew into a wall").
pub const IMPACT_SPEED: f64 = 0.35;
/// The most parts a rig has ([`PLAYER`]; a boxed mob has one).
const MAX_PARTS: usize = 6;
/// The fastest a part may move (blocks per second), against an explosion of the solver.
const MAX_SPEED: f32 = 80.0;
/// The liquid is looked for this far above a part's centre (blocks): a floating part rides with its upper half out.
const FLOAT_LINE: f64 = 0.12;
/// Blocks around the body whose boxes are colliders.
const REACH: f64 = 1.5;
/// Seconds a server tick simulates ([`SUBSTEPS`] steps of 1/60 s): the colliders cover the body's sweep over this time.
const TICK_DT: f64 = SUBSTEPS as f64 / 60.0;
/// Extra blocks added to the swept path (the speed may grow during the tick).
const SWEEP_MARGIN: f64 = 0.5;
/// Shrink of every part's half extents (blocks): the model's legs overlap by 0.2 pixel and the arms touch the body.
const SHRINK: f64 = 0.012;

/// One part of a rig, in model pixels (the model's y points down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartSpec {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub pivot: [f64; 3],
    pub mass: f32,
    /// The part it hangs from (None: the torso / root).
    pub parent: Option<usize>,
    /// The joint's limits about the parent's x, y, z axes (radians, min and max).
    pub limits: [[f32; 2]; 3],
}

const fn part(min: [f64; 3], max: [f64; 3], pivot: [f64; 3], mass: f32, parent: Option<usize>, limits: [[f32; 2]; 3]) -> PartSpec {
    PartSpec { min, max, pivot, mass, parent, limits }
}

pub const HEAD: usize = 0;
pub const TORSO: usize = 1;

/// The player model (`HumanoidModel`: head, body, right arm, left arm, right leg, left leg; the client's `ragdoll::pose` order). Forward is the
/// model's -x rotation; a right limb swings outward by +z.
pub const PLAYER: [PartSpec; 6] = [
    part([-4.0, -8.0, -4.0], [4.0, 0.0, 4.0], [0.0, 0.0, 0.0], 1.0, Some(TORSO), [[-0.9, 0.9], [-1.2, 1.2], [-0.6, 0.6]]),
    part([-4.0, 0.0, -2.0], [4.0, 12.0, 2.0], [0.0, 0.0, 0.0], 3.0, None, [[0.0, 0.0]; 3]),
    part([-3.0, -2.0, -2.0], [1.0, 10.0, 2.0], [-5.0, 2.0, 0.0], 1.0, Some(TORSO), [[-2.6, 1.0], [-0.8, 0.8], [-0.3, 2.6]]),
    part([-1.0, -2.0, -2.0], [3.0, 10.0, 2.0], [5.0, 2.0, 0.0], 1.0, Some(TORSO), [[-2.6, 1.0], [-0.8, 0.8], [-2.6, 0.3]]),
    part([-2.0, 0.0, -2.0], [2.0, 12.0, 2.0], [-1.9, 12.0, 0.0], 1.5, Some(TORSO), [[-1.9, 0.7], [-0.5, 0.5], [-0.15, 0.5]]),
    part([-2.0, 0.0, -2.0], [2.0, 12.0, 2.0], [1.9, 12.0, 0.0], 1.5, Some(TORSO), [[-1.9, 0.7], [-0.5, 0.5], [-0.5, 0.15]]),
];

/// A block's collision box with its friction (ice is slippery).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockBox {
    pub b: [f64; 6],
    pub friction: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liquid {
    None,
    Water,
    Lava,
}

/// What the body needs of the world.
pub trait Env {
    /// The collision boxes of the blocks in this box (`World::get_block_collisions`).
    fn boxes(&mut self, area: &Aabb) -> Vec<BlockBox>;
    fn liquid(&mut self, x: i32, y: i32, z: i32) -> Liquid;
}

/// What one tick did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TickOut {
    /// The torso's move in y (blocks): the fall distance grows by it.
    pub dy: f64,
    /// A part rests on a block.
    pub supported: bool,
    /// Some part is in water (no fall damage there).
    pub in_water: bool,
    /// The horizontal speed the torso lost in a slam (blocks per tick), 0 without one.
    pub impact: f64,
    /// Every part sleeps.
    pub settled: bool,
    /// The solver gave a value that is not finite: the body must end (its frames are not to be used).
    pub broken: bool,
}

/// How the body begins: the rig, the feet, the yaw of the model, the speed (blocks per tick) and a seed for the slump.
#[derive(Clone, Copy, Debug)]
pub struct Start<'a> {
    pub rig: &'a [PartSpec],
    pub feet: [f64; 3],
    pub yaw_deg: f64,
    pub vel: [f64; 3],
    pub seed: u64,
    /// A single-box rig (a mob that is no humanoid): the box is centred on the pivot, the frame starts unturned.
    pub boxed: bool,
}

pub struct Body {
    world: PhysicsWorld,
    origin: [f64; 3],
    parts: Vec<RigidBodyHandle>,
    /// The half extents and the centre offset (part frame, blocks) of each part's box.
    shapes: Vec<([f32; 3], [f32; 3])>,
    blocks: Vec<ColliderHandle>,
    block_key: Vec<BlockBox>,
    last_torso: [f64; 3],
    last_vel_h: f64,
    in_liquid: Vec<Liquid>,
    /// The solver blew up once: nothing is stepped any more.
    broken: bool,
    /// Tests: step a sleeping body too (the reference of the rest skip).
    #[cfg(test)]
    pub force_step: bool,
}

fn v3(a: [f64; 3]) -> Vector {
    Vector::new(a[0] as f32, a[1] as f32, a[2] as f32)
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A number in -1..1 from the seed.
fn unit(seed: u64, k: u64) -> f32 {
    (splitmix(seed ^ k.wrapping_mul(0xA24B_AED4_963E_E407)) >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// The rotation of the model's root: `rotate(180 - yaw, Y)` then the mirror `scale(-1, -1, 1)` (= `rotate(180, Z)`).
pub fn root_rotation(yaw_deg: f64) -> Rotation {
    Rotation::from_rotation_y((180.0 - yaw_deg).to_radians() as f32) * Rotation::from_rotation_z(std::f32::consts::PI)
}

/// The rest frame of a part (the pivot relative to the feet, the rotation) for a model turned by `yaw_deg`.
pub fn rest_frame(p: &PartSpec, yaw_deg: f64) -> (Vector, Rotation) {
    let lin = root_rotation(yaw_deg);
    let m = Vector::new((p.pivot[0] * PIXEL) as f32, (p.pivot[1] * PIXEL - LIFT) as f32, (p.pivot[2] * PIXEL) as f32);
    (lin * m * K as f32, lin)
}

impl Body {
    pub fn new(s: &Start) -> Body {
        assert!(s.rig.len() <= MAX_PARTS, "a rig has at most {MAX_PARTS} parts");
        let mut world = PhysicsWorld::new();
        world.gravity = Vector::new(0.0, -GRAVITY, 0.0);
        world.integration_parameters.dt = 1.0 / 60.0;
        let vel = Vector::new(s.vel[0] as f32, s.vel[1] as f32, s.vel[2] as f32) * 20.0;
        let mut parts = Vec::new();
        let mut shapes = Vec::new();
        for (i, p) in s.rig.iter().enumerate() {
            let (pos, rot) = if s.boxed {
                (Vector::new(0.0, ((p.max[1] - p.min[1]) * 0.5) as f32, 0.0), Rotation::IDENTITY)
            } else {
                rest_frame(p, s.yaw_deg)
            };
            let scale = if s.boxed { 1.0 } else { PIXEL * K };
            let half: [f32; 3] = std::array::from_fn(|k| (((p.max[k] - p.min[k]) * 0.5 * scale) - SHRINK).max(0.02) as f32);
            let centre: [f32; 3] = std::array::from_fn(|k| ((p.max[k] + p.min[k]) * 0.5 * scale) as f32);
            // a slump: the torso turns a little, forward-ish, from the seed (no world Random)
            let spin = if p.parent.is_none() { Vector::new(unit(s.seed, 1) * 1.5, unit(s.seed, 2) * 0.8, unit(s.seed, 3) * 1.5) } else { Vector::ZERO };
            let rb = RigidBodyBuilder::dynamic()
                .pose(Pose::from_parts(pos, rot))
                .linvel(vel)
                .angvel(spin)
                .linear_damping(0.4)
                .angular_damping(0.6)
                .ccd_enabled(true)
                .user_data(i as u128)
                .build();
            let h = world.insert_body(rb);
            let col = ColliderBuilder::cuboid(half[0], half[1], half[2])
                .translation(Vector::new(centre[0], centre[1], centre[2]))
                .mass(p.mass)
                .friction(0.6)
                .restitution(0.05)
                .build();
            world.insert_collider(col, Some(h));
            parts.push(h);
            shapes.push((half, centre));
        }
        if !s.boxed {
            for (i, p) in s.rig.iter().enumerate() {
                let Some(parent) = p.parent else { continue };
                let pp = &s.rig[parent];
                let anchor = Vector::new(
                    ((p.pivot[0] - pp.pivot[0]) * PIXEL * K) as f32,
                    ((p.pivot[1] - pp.pivot[1]) * PIXEL * K) as f32,
                    ((p.pivot[2] - pp.pivot[2]) * PIXEL * K) as f32,
                );
                let j = SphericalJointBuilder::new()
                    .local_anchor1(anchor)
                    .local_anchor2(Vector::ZERO)
                    .contacts_enabled(false)
                    .limits(JointAxis::AngX, p.limits[0])
                    .limits(JointAxis::AngY, p.limits[1])
                    .limits(JointAxis::AngZ, p.limits[2]);
                world.insert_impulse_joint(parts[parent], parts[i], j);
            }
        }
        let n = parts.len();
        let mut b = Body { world, origin: s.feet, parts, shapes, blocks: Vec::new(), block_key: Vec::new(), last_torso: [0.0; 3], last_vel_h: 0.0, in_liquid: vec![Liquid::None; n], broken: false, #[cfg(test)] force_step: false };
        b.last_torso = b.torso();
        b.last_vel_h = (s.vel[0] * s.vel[0] + s.vel[2] * s.vel[2]).sqrt();
        b
    }

    fn root(&self) -> usize {
        if self.parts.len() > TORSO { TORSO } else { 0 }
    }

    /// The pivot of part `i` in the world and its rotation (x, y, z, w).
    pub fn frame(&self, i: usize) -> ([f64; 3], [f32; 4]) {
        let rb = &self.world.bodies[self.parts[i]];
        let t = rb.translation();
        let r = *rb.rotation();
        ([self.origin[0] + t.x as f64, self.origin[1] + t.y as f64, self.origin[2] + t.z as f64], [r.x, r.y, r.z, r.w])
    }

    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// The torso's box centre in the world.
    pub fn torso(&self) -> [f64; 3] {
        let i = self.root();
        let rb = &self.world.bodies[self.parts[i]];
        let c = rb.position().transform_point(v3(self.shapes[i].1.map(f64::from)));
        [self.origin[0] + c.x as f64, self.origin[1] + c.y as f64, self.origin[2] + c.z as f64]
    }

    /// The world box of part `i` (its 8 corners' bounds).
    pub fn part_box(&self, i: usize) -> [f64; 6] {
        let rb = &self.world.bodies[self.parts[i]];
        let (h, c) = self.shapes[i];
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for k in 0..8 {
            let l = Vector::new(
                c[0] + if k & 1 == 0 { -h[0] } else { h[0] },
                c[1] + if k & 2 == 0 { -h[1] } else { h[1] },
                c[2] + if k & 4 == 0 { -h[2] } else { h[2] },
            );
            let w = rb.position().transform_point(l);
            for (a, v) in [w.x, w.y, w.z].into_iter().enumerate() {
                let v = self.origin[a] + v as f64;
                lo[a] = lo[a].min(v);
                hi[a] = hi[a].max(v);
            }
        }
        [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
    }

    fn bounds(&self) -> [f64; 6] {
        let mut b = self.part_box(0);
        for i in 1..self.parts.len() {
            let p = self.part_box(i);
            for (k, v) in p.into_iter().enumerate() {
                b[k] = if k < 3 { b[k].min(v) } else { b[k].max(v) };
            }
        }
        b
    }

    /// Where the player stands for the body: under the torso, at the body's lowest point.
    pub fn feet(&self) -> [f64; 3] {
        let t = self.torso();
        [t[0], self.bounds()[1], t[2]]
    }

    /// The torso's speed (blocks per tick) and spin (radians per tick).
    pub fn torso_motion(&self) -> (f64, f64) {
        let rb = &self.world.bodies[self.parts[self.root()]];
        (rb.linvel().length() as f64 / 20.0, rb.angvel().length() as f64 / 20.0)
    }

    pub fn settled(&self) -> bool {
        self.parts.iter().all(|h| self.world.bodies[*h].is_sleeping())
    }

    /// A part rests on a block: its bottom is within [`SUPPORT_GAP`] above a box's top that it overlaps sideways.
    pub fn supported(&self) -> bool {
        let carriers: &[usize] = if self.parts.len() == PLAYER.len() { &[TORSO, 4, 5] } else { &[0] };
        carriers.iter().any(|&i| {
            let p = self.part_box(i);
            self.block_key.iter().any(|bb| {
                let b = &bb.b;
                p[0] < b[3] && p[3] > b[0] && p[2] < b[5] && p[5] > b[2] && p[1] >= b[4] - 0.3 && p[1] <= b[4] + SUPPORT_GAP
            })
        })
    }

    /// The get-up rule (user 2026-11-23): slow, not spinning, and resting on something. Falling or tumbling: the press waits.
    pub fn can_get_up(&self) -> bool {
        let (v, w) = self.torso_motion();
        (v < GET_UP_SPEED && w < GET_UP_SPIN && self.supported()) || self.settled()
    }

    /// A change of velocity (blocks per tick) of the whole body, with a turn of the torso along it (a hit, knock-back, a bump).
    pub fn kick(&mut self, dv: [f64; 3]) {
        let d = v3(dv) * 20.0;
        if d.length_squared() < 1e-8 {
            return;
        }
        for h in &self.parts {
            let rb = self.world.bodies.get_mut(*h).expect("a part");
            let m = rb.mass();
            rb.apply_impulse(d * m, true);
        }
        let root = self.parts[self.root()];
        let rb = self.world.bodies.get_mut(root).expect("the torso");
        let axis = Vector::Y.cross(d);
        let m = rb.mass();
        rb.apply_torque_impulse(axis * m * 0.02, true);
        // (a hit that reverses a sliding body is a push, not a slam: impact counts speed lost to blocks only)
        self.last_vel_h = self.torso_vel_h();
    }

    /// The torso's horizontal speed (blocks per tick).
    fn torso_vel_h(&self) -> f64 {
        let l = self.world.bodies[self.parts[self.root()]].linvel();
        ((l.x as f64).powi(2) + (l.z as f64).powi(2)).sqrt() / 20.0
    }

    /// A push of the part nearest to `at` (a walking mob or player bumping it), `dv` blocks per tick.
    pub fn bump(&mut self, at: [f64; 3], dv: [f64; 3]) {
        let mut best = (f64::MAX, 0);
        for i in 0..self.parts.len() {
            let b = self.part_box(i);
            let c = [(b[0] + b[3]) * 0.5, (b[1] + b[4]) * 0.5, (b[2] + b[5]) * 0.5];
            let d = (c[0] - at[0]).powi(2) + (c[1] - at[1]).powi(2) + (c[2] - at[2]).powi(2);
            if d < best.0 {
                best = (d, i);
            }
        }
        let rb = self.world.bodies.get_mut(self.parts[best.1]).expect("a part");
        let m = rb.mass();
        rb.apply_impulse(v3(dv) * 20.0 * m, true);
        self.last_vel_h = self.torso_vel_h();
    }

    /// The block colliders around the body, rebuilt when the set of boxes changed (the body moved on, a block changed). True when rebuilt.
    fn refresh_blocks(&mut self, env: &mut dyn Env) -> bool {
        let b = self.bounds();
        // the path of this tick: no part may move through a block that has no collider (a long fall is up to 4 blocks per tick)
        let mut sweep = [0.0f64; 6];
        for h in &self.parts {
            let v = self.world.bodies[*h].linvel();
            for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                let d = c as f64 * TICK_DT;
                if d < 0.0 {
                    sweep[k] = sweep[k].max(-d);
                } else {
                    sweep[k + 3] = sweep[k + 3].max(d);
                }
            }
        }
        let m = |i: usize| if sweep[i] > 0.5 { sweep[i] + SWEEP_MARGIN } else { 0.0 };
        let area = Aabb::new(
            (b[0] - REACH - m(0)).floor(),
            (b[1] - REACH - m(1)).floor(),
            (b[2] - REACH - m(2)).floor(),
            (b[3] + REACH + m(3)).ceil(),
            (b[4] + REACH + m(4)).ceil(),
            (b[5] + REACH + m(5)).ceil(),
        );
        let boxes = env.boxes(&area);
        if boxes == self.block_key {
            return false;
        }
        for h in self.blocks.drain(..) {
            self.world.remove_collider(h);
        }
        let o = self.origin;
        for bb in &boxes {
            let b = &bb.b;
            let half = Vector::new(((b[3] - b[0]) * 0.5) as f32, ((b[4] - b[1]) * 0.5) as f32, ((b[5] - b[2]) * 0.5) as f32);
            if half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
                continue;
            }
            let c = Vector::new(((b[0] + b[3]) * 0.5 - o[0]) as f32, ((b[1] + b[4]) * 0.5 - o[1]) as f32, ((b[2] + b[5]) * 0.5 - o[2]) as f32);
            let col = ColliderBuilder::cuboid(half.x, half.y, half.z).translation(c).friction(bb.friction).restitution(0.05).build();
            self.blocks.push(self.world.insert_collider(col, None));
        }
        self.block_key = boxes;
        // (a block under a sleeping body went: it falls again)
        for h in &self.parts {
            self.world.wake_up(*h, true);
        }
        true
    }

    /// The torso's centre is inside one of the block boxes around the body (it never is for a body that rests on or leans on them).
    fn torso_in_block(&self) -> bool {
        let t = self.torso();
        self.block_key.iter().any(|bb| {
            let b = &bb.b;
            t[0] > b[0] + 0.01 && t[0] < b[3] - 0.01 && t[1] > b[1] + 0.01 && t[1] < b[4] - 0.01 && t[2] > b[2] + 0.01 && t[2] < b[5] - 0.01
        })
    }

    /// The liquids at the parts' centres: buoyancy and drag (water floats a body, lava lets it sink slowly).
    fn liquids(&mut self, env: &mut dyn Env) -> bool {
        let mut wet = false;
        for i in 0..self.parts.len() {
            let b = self.part_box(i);
            // (the point a little above the centre: a floating part shows its upper half above the surface)
            let c = [(b[0] + b[3]) * 0.5, (b[1] + b[4]) * 0.5 + FLOAT_LINE, (b[2] + b[5]) * 0.5];
            let l = env.liquid(c[0].floor() as i32, c[1].floor() as i32, c[2].floor() as i32);
            wet |= l == Liquid::Water;
            let changed = l != self.in_liquid[i];
            self.in_liquid[i] = l;
            let rb = self.world.bodies.get_mut(self.parts[i]).expect("a part");
            let (lift, lin, ang) = match l {
                Liquid::None => (0.0, 0.4, 0.6),
                Liquid::Water => (1.25, 3.0, 2.0),
                Liquid::Lava => (0.85, 7.0, 4.0),
            };
            rb.reset_forces(false);
            if lift > 0.0 {
                let m = rb.mass();
                rb.add_force(Vector::new(0.0, GRAVITY * m * lift, 0.0), false);
            }
            if changed {
                rb.set_linear_damping(lin);
                rb.set_angular_damping(ang);
                rb.wake_up(true);
            }
        }
        wet
    }

    /// One server tick: blocks, liquids, [`SUBSTEPS`] steps, the clamps.
    pub fn tick(&mut self, env: &mut dyn Env) -> TickOut {
        if self.broken {
            return TickOut { broken: true, ..TickOut::default() };
        }
        self.refresh_blocks(env);
        let in_water = self.liquids(env);
        // (liquid drag slows a fast body hard: that is not a slam either)
        let in_liquid = self.in_liquid.iter().any(|l| *l != Liquid::None);
        // (RAGDOLL-REST: a body whose parts all sleep after the block and liquid checks - they wake it when something changed - cannot move: a step
        // would integrate nothing, wake nothing (the only other colliders are static) and leave the pose, so neither the steps nor the pose copy
        // for the safety net are needed; the checks and the outputs below are the same as for a step)
        #[cfg(test)]
        let skip = self.settled() && !self.force_step;
        #[cfg(not(test))]
        let skip = self.settled();
        if !skip {
            let mut before = [Pose::IDENTITY; MAX_PARTS];
            for (slot, h) in before.iter_mut().zip(&self.parts) {
                *slot = *self.world.bodies[*h].position();
            }
            let was_clear = !self.torso_in_block();
            for _ in 0..SUBSTEPS {
                self.world.step();
            }
            if was_clear && self.torso_in_block() {
                // the safety net: the body ended inside a block (a tunnelling the colliders and CCD missed): back to where it was, at rest
                for (h, pose) in self.parts.iter().zip(&before) {
                    let rb = self.world.bodies.get_mut(*h).expect("a part");
                    rb.set_position(*pose, true);
                    rb.set_linvel(Vector::ZERO, true);
                    rb.set_angvel(Vector::ZERO, true);
                }
            }
        }
        let mut bad = false;
        for h in &self.parts {
            let rb = self.world.bodies.get_mut(*h).expect("a part");
            let v = rb.linvel();
            if !v.is_finite() || !rb.translation().is_finite() || !rb.rotation().is_finite() || !rb.angvel().is_finite() {
                bad = true;
            } else if v.length() > MAX_SPEED {
                rb.set_linvel(v * (MAX_SPEED / v.length()), true);
            }
        }
        if bad {
            // (never seen; a solver blow-up: the caller ends the body where it was last good)
            self.broken = true;
            return TickOut { broken: true, ..TickOut::default() };
        }
        let t = self.torso();
        let vel_h = self.torso_vel_h();
        let lost = self.last_vel_h - vel_h;
        let impact = if lost > IMPACT_SPEED && !in_liquid { lost } else { 0.0 };
        let out = TickOut { dy: t[1] - self.last_torso[1], supported: self.supported(), in_water, impact, settled: self.settled(), broken: false };
        self.last_torso = t;
        self.last_vel_h = vel_h;
        out
    }

    /// Tests: a part's rotation becomes NaN (what a solver blow-up gives).
    #[cfg(test)]
    pub fn poison(&mut self) {
        let rb = self.world.bodies.get_mut(self.parts[0]).expect("a part");
        rb.set_rotation(Rotation::from_xyzw(f32::NAN, 0.0, 0.0, 1.0), false);
    }

    /// Wake every part (something changed around a sleeping body).
    pub fn wake(&mut self) {
        for h in &self.parts {
            self.world.wake_up(*h, true);
        }
    }
}


/// Where a player stands up from a body whose lowest point is `feet`: the first spot from the feet up (quarter blocks, 2 blocks at most) where the
/// player's box is free, climbing only while nothing starts above the feet in the column (a ceiling stops it: never onto a roof); else a
/// half-block step aside; else None (the torso fits gaps a standing player cannot use: the caller puts the player at a spot it knew was free).
pub fn stand_spot(feet: [f64; 3], boxes: &mut dyn FnMut(&Aabb) -> Vec<Aabb>) -> Option<[f64; 3]> {
    let col = |dx: f64, dz: f64, y0: f64, y1: f64| Aabb::new(feet[0] + dx - 0.3, y0, feet[2] + dz - 0.3, feet[0] + dx + 0.3, y1, feet[2] + dz + 0.3);
    for k in 0..=8 {
        let y = feet[1] + k as f64 * 0.25;
        if boxes(&col(0.0, 0.0, feet[1] + 0.01, y + 1.8)).iter().any(|b| b.min_y > feet[1] + 0.05) {
            break;
        }
        if boxes(&col(0.0, 0.0, y + 0.01, y + 1.8)).is_empty() {
            return Some([feet[0], y, feet[2]]);
        }
    }
    for (dx, dz) in [(0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5)] {
        if boxes(&col(dx, dz, feet[1] + 0.01, feet[1] + 1.8)).is_empty() {
            return Some([feet[0] + dx, feet[1], feet[2] + dz]);
        }
    }
    None
}

#[cfg(test)]
mod tests;
