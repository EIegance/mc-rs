//! The ragdoll's physics: position-based rigid parts, pure maths (no GL, no world). Block boxes come in through a closure so the tests run
//! without a world.
//!
//! Each part is a set of particles on its box's surface. Per substep: Verlet integration, then four rounds of shape matching (the best-fit
//! rigid transform of the particles, warm-started), joints (the child's pivot pulled onto its place on the parent), limits (cone / hip swing
//! and twist), a soft anchor of the torso to the player entity, and the blocks (a particle inside a collision box is pushed out through the
//! face it came in by). Everything is in blocks and ticks; three substeps per tick.

use super::math::*;
use super::pose::*;
use mc_core::entity::Aabb;

pub const SUBSTEPS: usize = 3;
const ITERATIONS: usize = 6;
/// Extra rounds of fit and blocks at the end of a substep, so the drawn (fitted) boxes do not sink into a block the particles stop at.
const FINISH_ROUNDS: usize = 2;
/// Vanilla living gravity, blocks per tick squared.
const GRAVITY: f64 = 0.08;
/// Air drag per tick.
const DRAG: f64 = 0.98;
/// A correction of one constraint is cut to this many blocks.
const MAX_CORRECTION: f64 = 0.2;
/// The speed of a particle is cut to this many blocks per tick.
const MAX_SPEED: f64 = 1.0;
/// Friction of the ground (most blocks).
const FRICTION: f64 = 0.6;
/// A body whose particles moved less than this over a tick is resting.
const REST_MOVE: f64 = 0.006;
/// Drag per tick of a body lying on the ground (a quarter of its particles touching a block): the slow rocking and creeping of a body at
/// rest dies out. Between this and `DRAG` by the share of particles in contact.
const LYING_DRAG: f64 = 0.65;
/// Resting ticks before the body sleeps.
const SLEEP_TICKS: u32 = 8;
/// A body this far from the player is rebuilt.
const LOST_DISTANCE: f64 = 6.0;

/// Where the player entity is: the torso is held within a zone around it (so the body follows when the entity is pushed or falls, but can
/// flop around it).
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    /// The entity's feet.
    pub feet: V3,
}

impl Anchor {
    const RADIUS: f64 = 0.6;
    const BELOW: f64 = 0.5;
    const ABOVE: f64 = 1.5;
    const STIFFNESS: f64 = 0.25;

    fn zone_excess(&self, c: V3) -> V3 {
        let ex = |v: f64, lo: f64, hi: f64| if v < lo { v - lo } else if v > hi { v - hi } else { 0.0 };
        [
            ex(c[0], self.feet[0] - Self::RADIUS, self.feet[0] + Self::RADIUS),
            ex(c[1], self.feet[1] - Self::BELOW, self.feet[1] + Self::ABOVE),
            ex(c[2], self.feet[2] - Self::RADIUS, self.feet[2] + Self::RADIUS),
        ]
    }
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    pos: V3,
    prev: V3,
    /// Rest position relative to the part's centre, world scale, in the part's frame.
    rest: V3,
    contact: Option<(V3, f64)>,
}

#[derive(Clone, Copy, Debug)]
struct PartState {
    first: usize,
    count: usize,
    /// The particles' centre in the part's frame relative to the pivot (world scale).
    com_local: V3,
    inv_mass: f64,
    /// The fitted centre and rotation (warm start of the next fit).
    c: V3,
    q: Q,
}

#[derive(Clone, Debug)]
pub struct Body {
    rig: Rig,
    particles: Vec<Particle>,
    parts: [PartState; PARTS],
    prev_frames: [Frame; PARTS],
    yaw0: f64,
    sleep_ticks: u32,
    pub asleep: bool,
    sleep_feet: V3,
    sleep_boxes: Vec<Aabb>,
    /// How often the body was rebuilt lying flat (NaN, flung away).
    pub rebuilds: u32,
    /// The largest move of a particle over the last tick that ran, blocks.
    pub last_move: f64,
}

fn surface_points(min: V3, max: V3) -> Vec<V3> {
    let n = |a: usize| if max[a] - min[a] > 8.0 { 3 } else { 2 };
    let (nx, ny, nz) = (n(0), n(1), n(2));
    let at = |a: usize, i: usize, cnt: usize| min[a] + (max[a] - min[a]) * i as f64 / (cnt - 1) as f64;
    let mut out = Vec::new();
    for i in 0..nx {
        for j in 0..ny {
            for k in 0..nz {
                if i == 0 || i == nx - 1 || j == 0 || j == ny - 1 || k == 0 || k == nz - 1 {
                    out.push([at(0, i, nx), at(1, j, ny), at(2, k, nz)]);
                }
            }
        }
    }
    out
}

/// The eight corners of a rig part's box in its own frame, world scale.
fn corner_offsets(p: &RigPart) -> [V3; 8] {
    std::array::from_fn(|i| {
        let c = |a: usize, bit: usize| if (i >> bit) & 1 == 1 { p.max[a] } else { p.min[a] };
        mul([c(0, 0), c(1, 1), c(2, 2)], PIXEL * K)
    })
}

impl Body {
    /// A body posed at `frames` (the six parts' world frames), moving with `vel` (blocks per tick). `seed` gives the small spin and tip that
    /// make a standing body fall over; `yaw0` is the model's yaw (used to lay the body flat again if it has to be rebuilt).
    pub fn new(rig: &Rig, frames: [Frame; PARTS], vel: V3, seed: u32, yaw0: f64) -> Body {
        let mut particles = Vec::new();
        let mut parts = [PartState { first: 0, count: 0, com_local: ZERO, inv_mass: 1.0, c: ZERO, q: Q_ID }; PARTS];
        for (i, rp) in rig.parts.iter().enumerate() {
            let pts: Vec<V3> = surface_points(rp.min, rp.max).into_iter().map(|p| mul(p, PIXEL * K)).collect();
            let com = mul(pts.iter().fold(ZERO, |a, p| add(a, *p)), 1.0 / pts.len() as f64);
            let first = particles.len();
            for p in &pts {
                let pos = add(frames[i].pos, frames[i].rot.rotate(*p));
                particles.push(Particle { pos, prev: pos, rest: sub(*p, com), contact: None });
            }
            parts[i] = PartState { first, count: pts.len(), com_local: com, inv_mass: 1.0 / rp.mass, c: add(frames[i].pos, frames[i].rot.rotate(com)), q: frames[i].rot };
        }
        let mut b = Body { rig: rig.clone(), particles, parts, prev_frames: frames, yaw0, sleep_ticks: 0, asleep: false, sleep_feet: ZERO, sleep_boxes: Vec::new(), rebuilds: 0, last_move: 0.0 };
        b.launch(vel, seed);
        b
    }

    /// The initial velocity: the entity's motion, a small random spin, and a lean in a random direction proportional to the height (so a body
    /// that stands upright topples).
    fn launch(&mut self, vel: V3, seed: u32) {
        let mut rng = Rng(seed as u64 ^ 0x5DEE_CE66_D1CE_4E5B);
        let spin = [rng.signed() * 0.03, rng.signed() * 0.03, rng.signed() * 0.03];
        let ang = rng.signed() * std::f64::consts::PI;
        let lean = [ang.cos(), 0.0, ang.sin()];
        let centre = self.centre();
        let low = self.particles.iter().map(|p| p.pos[1]).fold(f64::MAX, f64::min);
        let h = 1.0 / SUBSTEPS as f64;
        for p in &mut self.particles {
            let v = add(add(vel, cross(spin, sub(p.pos, centre))), mul(lean, 0.06 * (p.pos[1] - low)));
            p.prev = sub(p.pos, mul(v, h));
        }
    }

    /// An impulse: every particle's velocity changes by `dv` (blocks per tick). Wakes the body.
    pub fn kick(&mut self, dv: V3) {
        let h = 1.0 / SUBSTEPS as f64;
        for p in &mut self.particles {
            p.prev = sub(p.prev, mul(dv, h));
        }
        self.asleep = false;
        self.sleep_ticks = 0;
    }

    /// The mean of all particles.
    pub fn centre(&self) -> V3 {
        mul(self.particles.iter().fold(ZERO, |a, p| add(a, p.pos)), 1.0 / self.particles.len() as f64)
    }

    /// The torso's centre.
    #[cfg(test)]
    pub fn torso(&self) -> V3 {
        self.part_centre(BODY)
    }

    fn part_centre(&self, i: usize) -> V3 {
        let s = &self.parts[i];
        mul(self.particles[s.first..s.first + s.count].iter().fold(ZERO, |a, p| add(a, p.pos)), 1.0 / s.count as f64)
    }

    /// The fitted world frames of the six parts now.
    pub fn frames(&self) -> [Frame; PARTS] {
        std::array::from_fn(|i| {
            let s = &self.parts[i];
            Frame { pos: sub(s.c, s.q.rotate(s.com_local)), rot: s.q }
        })
    }

    /// The frames `t` of the way from the last tick's to this tick's.
    pub fn frames_lerp(&self, t: f64) -> [Frame; PARTS] {
        let now = self.frames();
        std::array::from_fn(|i| self.prev_frames[i].lerp(&now[i], t))
    }

    /// Stops the interpolation: the frames drawn are the current ones.
    pub fn freeze(&mut self) {
        self.prev_frames = self.frames();
    }

    /// The eight corners of a part's box in the fitted frame.
    #[cfg(test)]
    pub fn corners(&self, i: usize) -> [V3; 8] {
        let f = self.frames()[i];
        corner_offsets(&self.rig.parts[i]).map(|o| add(f.pos, f.rot.rotate(o)))
    }

    /// The lowest point of the fitted boxes.
    #[cfg(test)]
    pub fn lowest(&self) -> f64 {
        (0..PARTS).flat_map(|i| self.corners(i)).map(|c| c[1]).fold(f64::MAX, f64::min)
    }

    /// How far the particles are from their parts' rigid fit, the largest, in blocks (the parts' boxes keep their size when this is small).
    #[cfg(test)]
    pub fn max_deviation(&self) -> f64 {
        let mut worst: f64 = 0.0;
        for s in &self.parts {
            let r = s.q.to_m3();
            for p in &self.particles[s.first..s.first + s.count] {
                worst = worst.max(len(sub(p.pos, add(s.c, m_vec(&r, p.rest)))));
            }
        }
        worst
    }

    /// How far each child's pivot is from its place on the parent, in blocks (0 for the torso).
    #[cfg(test)]
    pub fn joint_gaps(&self) -> [f64; PARTS] {
        let f = self.frames();
        std::array::from_fn(|i| match self.rig.parts[i].parent {
            None => 0.0,
            Some(p) => {
                let attach = mul(sub(self.rig.parts[i].pivot, self.rig.parts[p].pivot), PIXEL * K);
                len(sub(f[i].pos, add(f[p].pos, f[p].rot.rotate(attach))))
            }
        })
    }

    /// The angle between a child's limit axis and its parent's, radians.
    #[cfg(test)]
    pub fn swing(&self, i: usize) -> f64 {
        let Some(p) = self.rig.parts[i].parent else { return 0.0 };
        let f = self.frames();
        let a = self.rig.parts[i].axis;
        dot(f[i].rot.rotate(a), f[p].rot.rotate(a)).clamp(-1.0, 1.0).acos()
    }

    fn finite(&self) -> bool {
        self.particles.iter().all(|p| finite(p.pos) && finite(p.prev))
    }

    // ---- fitting ----

    /// The best-fit rotation of part `i` and its centre; updates the part's `c` and `q`. With `snap` the particles are moved onto the fit.
    fn fit(&mut self, i: usize, snap: bool) {
        let s = self.parts[i];
        let ps = &mut self.particles[s.first..s.first + s.count];
        let c = mul(ps.iter().fold(ZERO, |a, p| add(a, p.pos)), 1.0 / s.count as f64);
        let mut a = [[0.0; 3]; 3];
        for p in ps.iter() {
            let d = sub(p.pos, c);
            for (r, row) in a.iter_mut().enumerate() {
                for (k, v) in row.iter_mut().enumerate() {
                    *v += d[r] * p.rest[k];
                }
            }
        }
        let mut q = s.q;
        for _ in 0..6 {
            let r = q.to_m3();
            let col = |m: &M3, k: usize| [m[0][k], m[1][k], m[2][k]];
            let mut num = ZERO;
            let mut den = 0.0;
            for k in 0..3 {
                num = add(num, cross(col(&r, k), col(&a, k)));
                den += dot(col(&r, k), col(&a, k));
            }
            let omega = mul(num, 1.0 / (den.abs() + 1e-9));
            let w = len(omega);
            if w < 1e-9 {
                break;
            }
            q = Q::from_axis_angle(omega, w).mul(q).normalized();
        }
        if snap {
            let r = q.to_m3();
            for p in ps.iter_mut() {
                p.pos = add(c, m_vec(&r, p.rest));
            }
        }
        self.parts[i].c = c;
        self.parts[i].q = q;
    }

    fn translate_part(&mut self, i: usize, d: V3) {
        let s = self.parts[i];
        for p in &mut self.particles[s.first..s.first + s.count] {
            p.pos = add(p.pos, d);
        }
        self.parts[i].c = add(s.c, d);
    }

    /// Turns part `i` by `dq` about the world point `at`.
    fn rotate_part(&mut self, i: usize, at: V3, dq: Q) {
        let s = self.parts[i];
        for p in &mut self.particles[s.first..s.first + s.count] {
            p.pos = add(at, dq.rotate(sub(p.pos, at)));
        }
        self.parts[i].c = add(at, dq.rotate(sub(s.c, at)));
        self.parts[i].q = dq.mul(s.q).normalized();
    }

    fn pivot_of(&self, i: usize) -> V3 {
        let s = &self.parts[i];
        sub(s.c, s.q.rotate(s.com_local))
    }

    // ---- constraints ----

    fn joints(&mut self) {
        for i in 0..PARTS {
            let Some(p) = self.rig.parts[i].parent else { continue };
            let attach = mul(sub(self.rig.parts[i].pivot, self.rig.parts[p].pivot), PIXEL * K);
            let on_parent = add(self.pivot_of(p), self.parts[p].q.rotate(attach));
            let on_child = self.pivot_of(i);
            let err = clamp_len(sub(on_parent, on_child), MAX_CORRECTION);
            let (wc, wp) = (self.parts[i].inv_mass, self.parts[p].inv_mass);
            self.translate_part(i, mul(err, wc / (wc + wp)));
            self.translate_part(p, mul(err, -wp / (wc + wp)));
        }
    }

    fn limits(&mut self) {
        for i in 0..PARTS {
            let Some(p) = self.rig.parts[i].parent else { continue };
            let rig = self.rig.parts[i].clone();
            let (wc, wp) = (self.parts[i].inv_mass, self.parts[p].inv_mass);
            let fc = wc / (wc + wp);
            // swing
            let vc = self.parts[i].q.rotate(rig.axis);
            let vp = self.parts[p].q.rotate(rig.axis);
            let target = match rig.limit {
                Limit::Cone(max) => {
                    let ang = dot(vc, vp).clamp(-1.0, 1.0).acos();
                    if ang > max {
                        let side = norm(sub(vc, mul(vp, dot(vc, vp))));
                        Some(add(mul(vp, max.cos()), mul(side, max.sin())))
                    } else {
                        None
                    }
                }
                Limit::Hip { forward, back, side } => {
                    let u = m_vec(&m_t(&self.parts[p].q.to_m3()), vc);
                    let psi = u[0].clamp(-1.0, 1.0).asin();
                    let phi = u[2].atan2(u[1]);
                    let (psi2, phi2) = (psi.clamp(-side, side), phi.clamp(-forward, back));
                    if psi2 != psi || phi2 != phi {
                        let u2 = [psi2.sin(), psi2.cos() * phi2.cos(), psi2.cos() * phi2.sin()];
                        Some(self.parts[p].q.rotate(u2))
                    } else {
                        None
                    }
                }
            };
            if let Some(t) = target {
                let dq = Q::arc(vc, norm(t));
                let at = self.pivot_of(i);
                self.rotate_part(i, at, dq.scaled(fc));
                self.rotate_part(p, at, dq.conj().scaled(1.0 - fc));
            }
            // twist about the limb's own axis
            let mut rel = self.parts[p].q.conj().mul(self.parts[i].q);
            if rel.w < 0.0 {
                rel = Q { w: -rel.w, x: -rel.x, y: -rel.y, z: -rel.z };
            }
            let twist = 2.0 * rel.y.atan2(rel.w);
            if twist.abs() > rig.twist {
                let excess = twist - twist.signum() * rig.twist;
                let axis = self.parts[i].q.rotate([0.0, 1.0, 0.0]);
                let at = self.pivot_of(i);
                self.rotate_part(i, at, Q::from_axis_angle(axis, -excess * fc));
                self.rotate_part(p, at, Q::from_axis_angle(axis, excess * (1.0 - fc)));
            }
        }
    }

    fn anchor(&mut self, a: &Anchor) {
        let e = a.zone_excess(self.part_centre(BODY));
        if e != ZERO {
            self.translate_part(BODY, clamp_len(mul(e, -Anchor::STIFFNESS), MAX_CORRECTION));
        }
    }

    fn collide(&mut self, boxes: &[Aabb]) {
        for p in &mut self.particles {
            for b in boxes {
                let (lo, hi) = ([b.min_x, b.min_y, b.min_z], [b.max_x, b.max_y, b.max_z]);
                if !(0..3).all(|a| p.pos[a] > lo[a] && p.pos[a] < hi[a]) {
                    continue;
                }
                // the faces the particle came in by (it was outside of them a substep ago); else the nearest face
                let mut best: Option<(f64, usize, bool)> = None;
                fn consider(pen: f64, axis: usize, upper: bool, best: &mut Option<(f64, usize, bool)>) {
                    if !best.is_some_and(|b| b.0 <= pen) {
                        *best = Some((pen, axis, upper));
                    }
                }
                for a in 0..3 {
                    if p.prev[a] <= lo[a] {
                        consider(p.pos[a] - lo[a], a, false, &mut best);
                    }
                    if p.prev[a] >= hi[a] {
                        consider(hi[a] - p.pos[a], a, true, &mut best);
                    }
                }
                if best.is_none() {
                    for a in 0..3 {
                        consider(p.pos[a] - lo[a], a, false, &mut best);
                        consider(hi[a] - p.pos[a], a, true, &mut best);
                    }
                }
                let Some((_, axis, upper)) = best else { continue };
                p.pos[axis] = if upper { hi[axis] + 1e-6 } else { lo[axis] - 1e-6 };
                let mut n = ZERO;
                n[axis] = if upper { 1.0 } else { -1.0 };
                p.contact = Some((n, FRICTION));
            }
        }
    }

    fn substep(&mut self, boxes: &[Aabb], anchor: &Anchor) {
        let h = 1.0 / SUBSTEPS as f64;
        let drag = DRAG.powf(h);
        let touching = self.particles.iter().filter(|p| p.contact.is_some()).count() as f64 / self.particles.len() as f64;
        // (only a body that is down: a standing one keeps its lean and falls)
        let low = self.particles.iter().map(|p| p.pos[1]).fold(f64::MAX, f64::min);
        let down = ((0.9 - (self.part_centre(BODY)[1] - low)) / 0.5).clamp(0.0, 1.0);
        let drag = drag + (LYING_DRAG.powf(h) - drag) * (touching / 0.25).min(1.0) * down;
        let g = GRAVITY * h * h;
        for p in &mut self.particles {
            let v = mul(clamp_len(sub(p.pos, p.prev), MAX_SPEED * h), drag);
            p.prev = p.pos;
            p.pos = add(add(p.pos, v), [0.0, -g, 0.0]);
            p.contact = None;
        }
        for _ in 0..ITERATIONS {
            for i in 0..PARTS {
                self.fit(i, true);
            }
            self.joints();
            self.limits();
            self.anchor(anchor);
            self.collide(boxes);
        }
        for _ in 0..FINISH_ROUNDS {
            for i in 0..PARTS {
                self.fit(i, true);
            }
            self.joints();
            self.collide(boxes);
        }
        // friction of the particles that touch a block: the sliding of this substep is reduced
        for p in &mut self.particles {
            if let Some((n, mu)) = p.contact {
                let d = sub(p.pos, p.prev);
                let tangent = sub(d, mul(n, dot(d, n)));
                p.pos = sub(p.pos, mul(tangent, mu));
            }
        }
    }

    /// One game tick (three substeps). `blocks` returns the collision boxes in a region.
    pub fn tick(&mut self, blocks: &mut dyn FnMut(&Aabb) -> Vec<Aabb>, anchor: &Anchor) {
        self.prev_frames = self.frames();
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in &self.particles {
            for a in 0..3 {
                lo[a] = lo[a].min(p.pos[a]);
                hi[a] = hi[a].max(p.pos[a]);
            }
        }
        if !(finite(lo) && finite(hi)) {
            self.rebuild(anchor);
            return;
        }
        let m = MAX_SPEED + 0.5;
        let boxes = blocks(&Aabb::new(lo[0] - m, lo[1] - m, lo[2] - m, hi[0] + m, hi[1] + m, hi[2] + m));
        if self.asleep {
            if boxes == self.sleep_boxes && len(sub(anchor.feet, self.sleep_feet)) < 0.02 {
                return;
            }
            self.asleep = false;
            self.sleep_ticks = 0;
        }
        let start: Vec<V3> = self.particles.iter().map(|p| p.pos).collect();
        for _ in 0..SUBSTEPS {
            self.substep(&boxes, anchor);
        }
        for i in 0..PARTS {
            self.fit(i, false);
        }
        if !self.finite() || len(sub(self.centre(), anchor.feet)) > LOST_DISTANCE {
            self.rebuild(anchor);
            return;
        }
        let moved = self.particles.iter().zip(&start).map(|(p, s)| len(sub(p.pos, *s))).fold(0.0, f64::max);
        self.last_move = moved;
        if moved < REST_MOVE {
            self.sleep_ticks += 1;
            if self.sleep_ticks >= SLEEP_TICKS {
                self.asleep = true;
                self.sleep_feet = anchor.feet;
                self.sleep_boxes = boxes;
            }
        } else {
            self.sleep_ticks = 0;
        }
    }

    /// Back to the standing pose lying flat at the player's feet (a body that went NaN or was flung away).
    fn rebuild(&mut self, anchor: &Anchor) {
        let frames = lying_frames(&self.rig, anchor.feet, self.yaw0);
        let seed = self.rebuilds;
        let rebuilds = self.rebuilds + 1;
        *self = Body::new(&self.rig.clone(), frames, ZERO, seed, self.yaw0);
        self.rebuilds = rebuilds;
        // (no spin or lean: it lies flat)
        for p in &mut self.particles {
            p.prev = p.pos;
        }
    }
}

/// The standing rig lying on its back at `feet`, its lowest point 1 mm above the feet's height.
pub fn lying_frames(rig: &Rig, feet: V3, yaw0: f64) -> [Frame; PARTS] {
    let root = Root { origin: feet, yaw_deg: yaw0 };
    let standing = standing_frames(rig, &root);
    // rotate about the horizontal axis across the body (the model's x in world axes) through the torso, then drop it to the floor
    let across = standing[BODY].rot.rotate([1.0, 0.0, 0.0]);
    let turn = Q::from_axis_angle(across, std::f64::consts::FRAC_PI_2);
    let c0 = add(standing[BODY].pos, [0.0, -0.4, 0.0]);
    let mut frames: [Frame; PARTS] = std::array::from_fn(|i| Frame { pos: add(c0, turn.rotate(sub(standing[i].pos, c0))), rot: turn.mul(standing[i].rot).normalized() });
    let low = (0..PARTS)
        .flat_map(|i| corner_offsets(&rig.parts[i]).map(|o| add(frames[i].pos, frames[i].rot.rotate(o))[1]))
        .fold(f64::MAX, f64::min);
    let lift = feet[1] + 0.001 - low;
    for f in &mut frames {
        f.pos[1] += lift;
    }
    frames
}

/// The standing pose's frames for a root (the animated rest pose of the rig).
pub fn standing_frames(rig: &Rig, root: &Root) -> [Frame; PARTS] {
    let poses: [PartPose; 7] = std::array::from_fn(|i| {
        let rp = &rig.parts[match i {
            0 | 1 => HEAD,
            2 => BODY,
            3 => R_ARM,
            4 => L_ARM,
            5 => R_LEG,
            _ => L_LEG,
        }];
        PartPose { pivot: [rp.pivot[0] as f32, rp.pivot[1] as f32, rp.pivot[2] as f32], rot: [0.0; 3] }
    });
    frames_of(root, &poses)
}
