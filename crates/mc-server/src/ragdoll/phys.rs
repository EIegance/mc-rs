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
/// (a little over vanilla's 0.08 blocks/tick^2 = 32: a body that feels a bit heavier; the fall distance, and so the fall damage, is geometry)
pub const GRAVITY: f32 = 34.0;
/// The masses of the rig times this (a little more weight, R7 of the 0.7.22 playtest).
const WEIGHT: f32 = 1.25;
/// The get-up rule (user 2026-11-23): the torso slower than this (blocks per tick) ...
pub const GET_UP_SPEED: f64 = 0.15;
/// ... turning slower than this (radians per tick) ...
pub const GET_UP_SPIN: f64 = 0.25;
/// ... and a part resting on a block (its bottom within this of the block's top).
pub const SUPPORT_GAP: f64 = 0.08;
/// Floating in water, the torso slower than this (blocks per tick) and turning slower than this (radians per tick) can get up.
pub const FLOAT_GET_UP_SPEED: f64 = 0.3;
pub const FLOAT_GET_UP_SPIN: f64 = 0.6;
/// A torso that loses more horizontal speed than this in a tick (blocks per tick) slammed into something: `(lost * 10 - 3)` damage (the modern
/// "flew into a wall").
pub const IMPACT_SPEED: f64 = 0.35;
/// The fastest a part may move (blocks per second), against an explosion of the solver.
const MAX_SPEED: f32 = 80.0;
/// The downward speed (blocks per tick) a torso must shed in one tick to count as a hard landing / a hard bounce (a fall of 3 blocks ends at 0.7).
pub const HARD_LAND: f64 = 0.3;
/// A collapse from a walk tips the torso forward by this many radians per second per block per second of the walk, at most `TIP_MAX`.
const TIP_PER_SPEED: f32 = 0.5;
const TIP_MAX: f32 = 2.0;
/// A part that changes its speed by more than this (blocks per tick) against a block makes a sound (see [`Hit`]).
const HIT_MIN: f64 = 0.12;
/// Blocks: a block box this near a part's box is what it hit.
const HIT_REACH: f64 = 0.06;
/// The falling speed's equivalent fall distance (`v^2 / 2g`, blocks per tick and per tick squared).
const G_TICK: f64 = GRAVITY as f64 / 400.0;
/// Points over a part's height that are looked up for a liquid.
const LIQUID_SAMPLES: usize = 5;
/// How far under the top of its cell the surface of a liquid is drawn (`BlockFluid.getFluidHeightPercent(0)`, 1/9).
const LIQUID_DIP: f64 = 1.0 / 9.0;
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
    /// The body lands: a hard stop of the fall (any part, whatever it hit first) or a slow rest on a block. The fall distance's damage is due
    /// (`Entity.checkFallDamage` with this as "on ground"), plus [`TickOut::fall_eq`].
    pub land: bool,
    /// On a hard stop: the fall distance (blocks) the downward speed shed in this tick is worth (`v^2 / 2g`): a high bounce or a tumble down a
    /// steep slope hurts like the fall it equals even when little height was gained since the last contact. 0 without a hard stop.
    pub fall_eq: f64,
    /// The hardest touch of a block this tick (a sound), if any.
    pub hit: Option<Hit>,
    /// The solver gave a value that is not finite: the body must end (its frames are not to be used).
    pub broken: bool,
}

/// A part's touch of a block: the block (the cell of its box) and the speed the part changed by (blocks per tick).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub block: [i32; 3],
    pub speed: f64,
}

/// How the body begins: the rig, the feet, the yaw of the model, the speed (blocks per tick) and a seed for the slump.
#[derive(Clone, Copy, Debug)]
pub struct Start<'a> {
    pub rig: &'a [PartSpec],
    pub feet: [f64; 3],
    pub yaw_deg: f64,
    pub vel: [f64; 3],
    pub seed: u64,
    /// The model's angles (x, y, z, radians) of the six parts as they are drawn now (head, torso, right arm, left arm, right leg, left leg): the
    /// body starts in this pose, not the standing one. None: the standing pose.
    pub pose: Option<[[f32; 3]; 6]>,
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
    /// The torso's vertical speed at the end of the last tick (blocks per tick).
    last_vy: f64,
    /// The parts' speeds at the end of the last tick (blocks per tick): a sudden change against a block is a hit.
    last_lv: Vec<[f32; 3]>,
    in_liquid: Vec<Liquid>,
    /// The solver blew up once: nothing is stepped any more.
    broken: bool,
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

/// The rotation of a model part with these angles: `Rz * Ry * Rx` (`ModelPart.render`).
fn euler_zyx(a: [f32; 3]) -> Rotation {
    Rotation::from_rotation_z(a[2]) * Rotation::from_rotation_y(a[1]) * Rotation::from_rotation_x(a[0])
}

/// The frame of a part drawn with these model angles (x, y, z, radians) for a model turned by `yaw_deg`: the rest pivot, the rest turn then the
/// part's own (the client's `Root::world_frame`).
pub fn posed_frame(p: &PartSpec, yaw_deg: f64, angles: [f32; 3]) -> (Vector, Rotation) {
    let (pos, rot) = rest_frame(p, yaw_deg);
    (pos, rot * euler_zyx(angles))
}

impl Body {
    pub fn new(s: &Start) -> Body {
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
                match s.pose.filter(|_| s.rig.len() == PLAYER.len()) {
                    // (the pivots are the model's, only the angles are the drawn ones: the joints' anchors still meet)
                    Some(a) if a[i].iter().all(|c| c.is_finite() && c.abs() < 7.0) => posed_frame(p, s.yaw_deg, a[i]),
                    _ => rest_frame(p, s.yaw_deg),
                }
            };
            let scale = if s.boxed { 1.0 } else { PIXEL * K };
            let half: [f32; 3] = std::array::from_fn(|k| (((p.max[k] - p.min[k]) * 0.5 * scale) - SHRINK).max(0.02) as f32);
            let centre: [f32; 3] = std::array::from_fn(|k| ((p.max[k] + p.min[k]) * 0.5 * scale) as f32);
            // a slump: the torso turns a little, forward-ish, from the seed (no world Random)
            // (a body that starts in the pose it was drawn in has no slump to make up: the fall over comes from its speed and the floor)
            let slump = if s.pose.is_some() { 0.4 } else { 1.0 };
            let mut spin = if p.parent.is_none() { Vector::new(unit(s.seed, 1) * 1.5, unit(s.seed, 2) * 0.8, unit(s.seed, 3) * 1.5) * slump } else { Vector::ZERO };
            if p.parent.is_none() && s.pose.is_some() {
                // (a walker whose feet stop on the floor tips over its feet, the head going the way the walk went: the slump is then a wobble on it)
                let h = Vector::new(vel.x, 0.0, vel.z);
                if h.length() > 0.4 {
                    spin += Vector::Y.cross(h.normalize()) * (h.length() * TIP_PER_SPEED).min(TIP_MAX);
                }
            }
            let rb = RigidBodyBuilder::dynamic()
                .pose(Pose::from_parts(pos, rot))
                .linvel(vel)
                .angvel(spin)
                .linear_damping(0.4)
                .angular_damping(0.8)
                .ccd_enabled(true)
                .user_data(i as u128)
                .build();
            let h = world.insert_body(rb);
            let col = ColliderBuilder::cuboid(half[0], half[1], half[2])
                .translation(Vector::new(centre[0], centre[1], centre[2]))
                .mass(p.mass * WEIGHT)
                .friction(0.6)
                .restitution(0.02)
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
                    // (the shoulders keep the arms out of the torso; the neck and the hips overlap their parent's box by design)
                    .contacts_enabled(p.parent == Some(TORSO) && (i == 2 || i == 3))
                    .limits(JointAxis::AngX, p.limits[0])
                    .limits(JointAxis::AngY, p.limits[1])
                    .limits(JointAxis::AngZ, p.limits[2]);
                world.insert_impulse_joint(parts[parent], parts[i], j);
            }
        }
        let n = parts.len();
        let mut b = Body { world, origin: s.feet, parts, shapes, blocks: Vec::new(), block_key: Vec::new(), last_torso: [0.0; 3], last_vel_h: 0.0, last_vy: 0.0, last_lv: vec![[0.0; 3]; n], in_liquid: vec![Liquid::None; n], broken: false };
        b.last_torso = b.torso();
        b.last_vel_h = (s.vel[0] * s.vel[0] + s.vel[2] * s.vel[2]).sqrt();
        b.sync_last();
        b
    }

    /// The speeds now are the ones the next tick's changes are measured against (a kick, a bump, a start).
    fn sync_last(&mut self) {
        self.last_vy = self.world.bodies[self.parts[self.root()]].linvel().y as f64 / 20.0;
        self.last_lv = self.parts.iter().map(|h| (self.world.bodies[*h].linvel() / 20.0).to_array()).collect();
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
        (v < GET_UP_SPEED && w < GET_UP_SPIN && self.supported()) || self.settled() || self.afloat()
    }

    /// The body floats in water, slowly: there is no block to rest on in deep water, and it never falls asleep there, but it can stand up
    /// (swim) all the same.
    pub fn afloat(&self) -> bool {
        let (v, w) = self.torso_motion();
        self.in_liquid.contains(&Liquid::Water) && v < FLOAT_GET_UP_SPEED && w < FLOAT_GET_UP_SPIN
    }

    /// Some part (any of them, not only the carriers of [`Self::supported`]) touches the top of a block.
    pub fn touching(&self) -> bool {
        (0..self.parts.len()).any(|i| {
            let p = self.part_box(i);
            self.block_key.iter().any(|bb| {
                let b = &bb.b;
                p[0] < b[3] && p[3] > b[0] && p[2] < b[5] && p[5] > b[2] && p[1] >= b[4] - 0.3 && p[1] <= b[4] + SUPPORT_GAP
            })
        })
    }

    /// The hardest touch of a block since the last tick: a part whose speed changed by more than [`HIT_MIN`] with a block box at its side.
    fn hit(&self) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for (i, h) in self.parts.iter().enumerate() {
            let v = (self.world.bodies[*h].linvel() / 20.0).to_array();
            let l = self.last_lv[i];
            let dv = (0..3).map(|k| ((v[k] - l[k]) as f64).powi(2)).sum::<f64>().sqrt();
            if dv < HIT_MIN || best.is_some_and(|b| b.speed >= dv) {
                continue;
            }
            let p = self.part_box(i);
            let near = self.block_key.iter().find(|bb| {
                let b = &bb.b;
                p[0] < b[3] + HIT_REACH && p[3] > b[0] - HIT_REACH && p[1] < b[4] + HIT_REACH && p[4] > b[1] - HIT_REACH && p[2] < b[5] + HIT_REACH && p[5] > b[2] - HIT_REACH
            });
            if let Some(bb) = near {
                let b = &bb.b;
                best = Some(Hit {
                    block: [((b[0] + b[3]) * 0.5).floor() as i32, (b[4] - 0.01).floor() as i32, ((b[2] + b[5]) * 0.5).floor() as i32],
                    speed: dv,
                });
            }
        }
        best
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
        self.sync_last();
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
        self.sync_last();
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

    /// The liquids around the parts: buoyancy and drag by how much of a part is under (water floats a body, lava lets it sink slowly). A part's
    /// height is sampled at a few points, so a part at the surface is lifted and slowed by its submerged share and does not flicker between "in" and
    /// "out" (that flop was the water's limit cycle).
    fn liquids(&mut self, env: &mut dyn Env) -> bool {
        let mut wet = false;
        for i in 0..self.parts.len() {
            let b = self.part_box(i);
            let c = [(b[0] + b[3]) * 0.5, (b[2] + b[5]) * 0.5];
            let (mut water, mut lava) = (0usize, 0usize);
            for k in 0..LIQUID_SAMPLES {
                let y = b[1] + (b[4] - b[1]) * (k as f64 + 0.5) / LIQUID_SAMPLES as f64;
                let (cx, cy, cz) = (c[0].floor() as i32, y.floor() as i32, c[1].floor() as i32);
                let mut here = env.liquid(cx, cy, cz);
                // (the drawn surface of a liquid is a ninth of a block under the top of its cell: a part above it is out of the water)
                if here != Liquid::None && y - f64::from(cy) > 1.0 - LIQUID_DIP && env.liquid(cx, cy + 1, cz) == Liquid::None {
                    here = Liquid::None;
                }
                match here {
                    Liquid::Water => water += 1,
                    Liquid::Lava => lava += 1,
                    Liquid::None => {}
                }
            }
            let l = if lava > 0 { Liquid::Lava } else if water > 0 { Liquid::Water } else { Liquid::None };
            wet |= l == Liquid::Water;
            let changed = l != self.in_liquid[i];
            self.in_liquid[i] = l;
            let rb = self.world.bodies.get_mut(self.parts[i]).expect("a part");
            let (n, lift, lin, ang) = match l {
                Liquid::None => (0, 0.0, 0.4, 0.8),
                // (heavy angular damping: a floating body drifts and rolls slowly, its limbs do not flop about)
                Liquid::Water => (water, 1.25, 3.5, 5.5),
                Liquid::Lava => (lava, 0.85, 7.0, 4.0),
            };
            let f = n as f32 / LIQUID_SAMPLES as f32;
            rb.reset_forces(false);
            if lift > 0.0 {
                let m = rb.mass();
                rb.add_force(Vector::new(0.0, GRAVITY * m * lift * f, 0.0), false);
            }
            if l == Liquid::None {
                if changed {
                    rb.set_linear_damping(lin);
                    rb.set_angular_damping(ang);
                    rb.wake_up(true);
                }
            } else {
                // (the drag of a part that is half out is half of the liquid's over the air's)
                rb.set_linear_damping(0.4 + (lin - 0.4) * f);
                rb.set_angular_damping(0.8 + (ang - 0.8) * f);
                if changed {
                    rb.wake_up(true);
                }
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
        let before: Vec<Pose> = self.parts.iter().map(|h| *self.world.bodies[*h].position()).collect();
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
        // the downward speed the torso shed: a hard stop of a fall or a bounce, whichever part met the block first
        let vy = self.world.bodies[self.parts[self.root()]].linvel().y as f64 / 20.0;
        let shed = (-self.last_vy).max(0.0) - (-vy).max(0.0);
        let hard = !in_liquid && (shed > HARD_LAND || impact > 0.0);
        let supported = self.supported();
        let (speed, _) = self.torso_motion();
        let land = hard || (self.touching() && speed < GET_UP_SPEED);
        let fall_eq = if hard && shed > 0.0 { shed * shed / (2.0 * G_TICK) } else { 0.0 };
        let hit = if in_liquid { None } else { self.hit() };
        let out = TickOut { dy: t[1] - self.last_torso[1], supported, in_water, impact, settled: self.settled(), land, fall_eq, hit, broken: false };
        self.last_torso = t;
        self.last_vel_h = vel_h;
        self.last_vy = vy;
        self.last_lv = self.parts.iter().map(|h| (self.world.bodies[*h].linvel() / 20.0).to_array()).collect();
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


/// A body that lies in a floor by this much or less (blocks) stands this much higher: a player whose feet are a hair inside a block cannot move
/// sideways (its box is in the block's), so the stand spot is never at a hair's penetration.
pub const STAND_LIFT: f64 = 0.03;

/// Where a player stands up from a body whose lowest point is `feet`: the first spot from the feet up (quarter blocks, 2 blocks at most) where the
/// player's box is free (feet a hair in the block below stand `STAND_LIFT` higher), climbing only while nothing starts above the feet in the
/// column (a ceiling stops it: never onto a roof); else the same half a block aside (the four sides, then the corners), then a block aside; else
/// None (the torso fits gaps a standing player cannot use: the caller puts the player at a spot it knew was free).
pub fn stand_spot(feet: [f64; 3], boxes: &mut dyn FnMut(&Aabb) -> Vec<Aabb>) -> Option<[f64; 3]> {
    const AROUND: [(f64, f64); 13] = [
        (0.0, 0.0),
        (0.5, 0.0),
        (-0.5, 0.0),
        (0.0, 0.5),
        (0.0, -0.5),
        (0.5, 0.5),
        (-0.5, 0.5),
        (0.5, -0.5),
        (-0.5, -0.5),
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
    ];
    for (dx, dz) in AROUND {
        let col = |y0: f64, y1: f64| Aabb::new(feet[0] + dx - 0.3, y0, feet[2] + dz - 0.3, feet[0] + dx + 0.3, y1, feet[2] + dz + 0.3);
        for k in 0..=8 {
            let y = feet[1] + k as f64 * 0.25;
            if boxes(&col(feet[1] + 0.01, y + 1.8)).iter().any(|b| b.min_y > feet[1] + 0.05) {
                break;
            }
            for lift in [0.0, STAND_LIFT] {
                if boxes(&col(y + lift, y + lift + 1.8)).is_empty() {
                    return Some([feet[0] + dx, y + lift, feet[2] + dz]);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
