//! The models of D159 from `client/render/model/entity`: `VillagerModel`, `ZombieVillagerModel`, `IronGolemModel`,
//! `SnowGolemModel`, `GhastModel`, `MagmaCubeModel` and `BlazeModel`, with their `prepare` / `setupAnimation` /
//! `render`. The state they read of the entity comes in through `Anim` (`golem`, `stretch`).

// (the Java literals are kept as written)
#![allow(clippy::approx_constant, clippy::manual_clamp)]

use crate::entity_model::{Anim, Humanoid, HumanoidKind, Part, PartDraw, DEG};
use mc_core::math_helper::{cos, sin};
use mc_jvm::JavaRandom;
use crate::entity_sink::mx;

const PI: f32 = std::f32::consts::PI;
const T64X32: (i32, i32) = (64, 32);
const T64X64: (i32, i32) = (64, 64);

/// What `IronGolemModel.prepare` reads of the golem: `getAttackTicksLeft`, `getLookingAtVillagerTicks` and the frame's
/// `tickDelta`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GolemAnim {
    pub attack_ticks: i32,
    pub looking_ticks: i32,
    pub partial: f32,
}

// ---------------------------------------------------------------------------------------------------------------
// VillagerModel

pub struct Villager {
    pub head: Part,
    pub body: Part,
    pub arms: Part,
    pub right_leg: Part,
    pub left_leg: Part,
    /// A5-2, a geared guard: the body without the robe (so the chestplate and leggings show), and the two separate arms (the biped's pivots; 0.7.16 item 11: 12 pixels
    /// long like a player's arm: the sleeve patch of the folded arms (4 x 8 x 4) and a 4 x 4 x 4 forearm of the same patch under it).
    pub tunic: Part,
    pub guard_right: Part,
    pub guard_left: Part,
    /// VOX A5-8: the three look layers the user draws (hat, face, level badge) and where the head and the body were at the last render.
    pub looks: VillagerLooks,
}

/// The look layers of a villager (`vox_looks`): boxes of their own over the head and the robe, textured by the user's files ([`LookLayer`]).
pub struct VillagerLooks {
    /// The head box inflated 0.5, read at 32,0 of the hat file.
    hat: Part,
    /// The head box (and the nose) inflated 0.02, read at 0,0 / 24,0 of the face file.
    face: Part,
    /// The robe box inflated 0.55, read at 0,38 of the badge file.
    badge: Part,
    /// `(head y, head x rotation, head y rotation, body y)` as the last `render` drew them (the pose included).
    pose: [f32; 4],
}

/// Which of the look layers [`Villager::render_look`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookLayer {
    Hat,
    Face,
    Badge,
}

impl VillagerLooks {
    fn new(pivot: f32, t: (i32, i32)) -> Self {
        let mut hat = Part::new(t, 0, 0);
        hat.set_pos(0.0, pivot, 0.0);
        hat.tex(32, 0).add_box(-4.0, -10.0, -4.0, 8, 10, 8, 0.5);
        let mut face = Part::new(t, 0, 0);
        face.set_pos(0.0, pivot, 0.0);
        face.tex(0, 0).add_box(-4.0, -10.0, -4.0, 8, 10, 8, 0.02);
        let mut nose = Part::new(t, 0, 0);
        nose.set_pos(0.0, pivot - 2.0, 0.0);
        nose.tex(24, 0).add_box(-1.0, -1.0, -6.0, 2, 4, 2, 0.02);
        face.children.push(nose);
        let mut badge = Part::new(t, 0, 0);
        badge.set_pos(0.0, pivot, 0.0);
        badge.tex(0, 38).add_box(-4.0, 0.0, -3.0, 8, 18, 6, 0.55);
        Self { hat, face, badge, pose: [pivot, 0.0, 0.0, pivot] }
    }
}

impl Villager {
    /// `VillagerModel(reduction)`: `(reduction, 0.0F, 64, 64)`.
    pub fn new(r: f32) -> Self {
        Self::with(r, 0.0, T64X64)
    }

    /// `VillagerModel(reduction, pivotPoint, textureWidth, textureHeight)`.
    pub fn with(r: f32, pivot: f32, t: (i32, i32)) -> Self {
        let [head, body, arms, right_leg, left_leg] = mc_model::defs::villager(r, pivot, t);
        let mut tunic = Part::new(t, 0, 0);
        tunic.set_pos(0.0, 0.0 + pivot, 0.0);
        tunic.tex(16, 20).add_box(-4.0, 0.0, -3.0, 8, 12, 6, r);
        let mut guard_right = Part::new(t, 44, 22);
        guard_right.add_box(-3.0, -2.0, -2.0, 4, 8, 4, r);
        guard_right.tex(44, 26).add_box(-3.0, 6.0, -2.0, 4, 4, 4, r);
        guard_right.set_pos(-5.0, 2.0 + pivot, 0.0);
        let mut guard_left = Part::new(t, 44, 22);
        guard_left.flipped = true;
        guard_left.add_box(-1.0, -2.0, -2.0, 4, 8, 4, r);
        guard_left.tex(44, 26).add_box(-1.0, 6.0, -2.0, 4, 4, 4, r);
        guard_left.set_pos(5.0, 2.0 + pivot, 0.0);
        Self { head, body, arms, right_leg, left_leg, tunic, guard_right, guard_left, looks: VillagerLooks::new(pivot, t) }
    }

    /// VOX A5-8: draws one look layer in the pose of the last `render` / `render_posed` (the caller has bound the layer's texture).
    pub fn render_look(&mut self, layer: LookLayer, scale: f32) {
        let _region = mx::region();
        let [head_y, rx, ry, body_y] = self.looks.pose;
        match layer {
            LookLayer::Hat | LookLayer::Face => {
                let part = if layer == LookLayer::Hat { &mut self.looks.hat } else { &mut self.looks.face };
                part.y = head_y;
                part.rotation_x = rx;
                part.rotation_y = ry;
                part.render(scale);
            }
            LookLayer::Badge => {
                self.looks.badge.y = body_y;
                self.looks.badge.render(scale);
            }
        }
    }

    /// `VillagerModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        self.arms.y = 3.0;
        self.arms.z = -1.0;
        self.arms.rotation_x = -0.75;
        (self.right_leg.rotation_x, self.left_leg.rotation_x) = crate::entity_model::guard_leg_swing(a.walk, a.speed);
        self.right_leg.rotation_y = 0.0;
        self.left_leg.rotation_y = 0.0;
        // (A5-2: a guard's swing turns the body; every other pose starts from a straight one)
        self.body.rotation_y = 0.0;
    }

    /// A5-2: `VillagerModel.render` of a geared guard: the head, the body (the tunic without the robe when `tunic`), the legs and two separate arms instead of the
    /// folded ones. The arms are the biped's (`HumanoidModel.setupAnimation`: walk swing, the held-item pose of the right arm with a weapon, the attack swing of
    /// the swing packet, the idle sway), so the armour layers (biped models of the same animation) follow them exactly. The activity pose `p` moves the body
    /// (sitting, mourning) but not the arms. No allocation: parts are posed in place and restored.
    pub fn render_guard(&mut self, a: &Anim, scale: f32, p: &crate::vox_show::VoxPose, mode: crate::vox_show::ArmsMode, tunic: bool) {
        let _region = mx::region();
        let ys = self.pose_guard(a, p, mode);
        let (hy, by, ay, ly) = ys;
        self.head.render(scale);
        if tunic {
            self.tunic.render(scale);
        } else {
            self.body.render(scale);
        }
        self.right_leg.render(scale);
        self.left_leg.render(scale);
        self.guard_right.render(scale);
        self.guard_left.render(scale);
        self.head.y = hy;
        self.body.y = by;
        self.tunic.y = by;
        self.guard_right.y = ay;
        self.guard_left.y = ay;
        self.right_leg.y = ly;
        self.left_leg.y = ly;
    }

    /// The posing half of [`Self::render_guard`] (no drawing, so the armour test can compare the parts): returns the heights to put back `(head, body, arm, leg)`.
    pub(crate) fn pose_guard(&mut self, a: &Anim, p: &crate::vox_show::VoxPose, mode: crate::vox_show::ArmsMode) -> (f32, f32, f32, f32) {
        use crate::vox_show::ArmsMode;

        self.setup(a);
        let (walk, speed, bob) = (a.walk, a.speed, a.bob);
        let mut right_x = cos(walk * 0.6662 + PI) * 2.0 * speed * 0.5;
        let left_x = cos(walk * 0.6662) * 2.0 * speed * 0.5;
        if mode == ArmsMode::Weapon {
            right_x = right_x * 0.5 - PI / 10.0;
        }
        let (r, l) = (&mut self.guard_right, &mut self.guard_left);
        (r.x, r.z, l.x, l.z) = (-5.0, 0.0, 5.0, 0.0);
        (r.rotation_x, r.rotation_y, r.rotation_z) = (right_x, 0.0, 0.0);
        (l.rotation_x, l.rotation_y, l.rotation_z) = (left_x, 0.0, 0.0);
        if a.attack > 0.0 {
            let by = sin(a.attack.sqrt() * PI * 2.0) * 0.2;
            self.body.rotation_y = by;
            r.z = sin(by) * 5.0;
            r.x = -cos(by) * 5.0;
            l.z = -sin(by) * 5.0;
            l.x = cos(by) * 5.0;
            r.rotation_y += by;
            l.rotation_y += by;
            l.rotation_x += by;
            let mut q = 1.0 - a.attack;
            q *= q;
            q *= q;
            q = 1.0 - q;
            let var9 = sin(q * PI);
            let var10 = sin(a.attack * PI) * -(self.head.rotation_x - 0.7) * 0.75;
            r.rotation_x -= var9 * 1.2 + var10;
            r.rotation_y += by * 2.0;
            r.rotation_z = sin(a.attack * PI) * -0.4;
        }
        r.rotation_z += cos(bob * 0.09) * 0.05 + 0.05;
        l.rotation_z -= cos(bob * 0.09) * 0.05 + 0.05;
        r.rotation_x += sin(bob * 0.067) * 0.05;
        l.rotation_x -= sin(bob * 0.067) * 0.05;
        // H3: a guard with the bow in hand aims like a skeleton (the biped's `aimedBow` pose, the same function; the armour layers get it from `a.aiming_bow`)
        if a.aiming_bow {
            crate::entity_model::aimed_bow_arms(r, l, self.head.rotation_y, self.head.rotation_x, bob);
        }
        self.tunic.rotation_y = self.body.rotation_y;
        let (hy, by, ay, ly) = (self.head.y, self.body.y, self.guard_right.y, self.right_leg.y);
        self.head.y += p.drop;
        self.body.y += p.drop;
        self.tunic.y = by + p.drop;
        self.guard_right.y += p.drop;
        self.guard_left.y += p.drop;
        self.right_leg.y += p.drop;
        self.left_leg.y += p.drop;
        self.head.rotation_x += p.head_x;
        if let Some(x) = p.legs_x {
            self.right_leg.rotation_x = x;
            self.left_leg.rotation_x = x;
            self.right_leg.rotation_y = 0.2;
            self.left_leg.rotation_y = -0.2;
        }
        (hy, by, ay, ly)
    }

    /// `VillagerModel.render` with an alpha 2 activity pose (`vox_show::pose`) on top of the walking pose: the whole body sits lower, the head hangs,
    /// the arms and legs take the pose's pitch. The parts' own heights are put back afterwards (`setup` does not reset them).
    pub fn render_posed(&mut self, a: &Anim, scale: f32, p: &crate::vox_show::VoxPose) {
        let _region = mx::region();
        self.setup(a);
        let (hy, by, ay, ly) = (self.head.y, self.body.y, self.arms.y, self.right_leg.y);
        self.head.y += p.drop;
        self.body.y += p.drop;
        self.arms.y += p.drop;
        self.right_leg.y += p.drop;
        self.left_leg.y += p.drop;
        self.head.rotation_x += p.head_x;
        if let Some(x) = p.arms_x {
            // (playtest 0.7.16 item 12: a pose never turns the arms up into the head, whatever way the head is turned)
            self.arms.rotation_x = crate::vox_show::clamp_arms_x(x, self.head.rotation_x);
        }
        if let Some(x) = p.legs_x {
            self.right_leg.rotation_x = x;
            self.left_leg.rotation_x = x;
            self.right_leg.rotation_y = 0.2;
            self.left_leg.rotation_y = -0.2;
        }
        self.looks.pose = [self.head.y, self.head.rotation_x, self.head.rotation_y, self.body.y];
        self.head.render(scale);
        self.body.render(scale);
        self.right_leg.render(scale);
        self.left_leg.render(scale);
        self.arms.render(scale);
        self.head.y = hy;
        self.body.y = by;
        self.arms.y = ay;
        self.right_leg.y = ly;
        self.left_leg.y = ly;
    }

    /// `VillagerModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        self.looks.pose = [self.head.y, self.head.rotation_x, self.head.rotation_y, self.body.y];
        self.head.render(scale);
        self.body.render(scale);
        self.right_leg.render(scale);
        self.left_leg.render(scale);
        self.arms.render(scale);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ZombieVillagerModel

/// A5-2: the armour model of a geared guard on the villager model: the zombie villager's armour (its 6-tall helmet fits the 10-tall head) but with the biped's
/// arm pose (the zombie's raised arms would not match the guard's) and the biped's 12-pixel arms (0.7.16 item 11: the guard's arms are as long as a player's).
/// `r` is the inflation (the chestplate must stand clear of the tunic's 6-deep body: pass 1.2 for the 1.0 pair).
pub fn guard_armor(r: f32) -> Humanoid {
    let mut m = zombie_villager(r, 0.0, true);
    m.kind = HumanoidKind::Biped;
    let t = T64X32;
    m.right_arm = Part::new(t, 40, 16);
    m.right_arm.add_box(-3.0, -2.0, -2.0, 4, 12, 4, r);
    m.right_arm.set_pos(-5.0, 2.0, 0.0);
    m.left_arm = Part::new(t, 40, 16);
    m.left_arm.flipped = true;
    m.left_arm.add_box(-1.0, -2.0, -2.0, 4, 12, 4, r);
    m.left_arm.set_pos(5.0, 2.0, 0.0);
    m
}

/// `ZombieVillagerModel(reduction, rotationAngle, texture)` (`new ZombieVillagerModel()` is `(0, 0, false)`): a
/// `HumanoidModel` of 64 x 32 (the armour models, `texture`) or 64 x 64 whose head is replaced. The arms are raised by
/// `Humanoid`'s zombie `setupAnimation` (the same code).
pub fn zombie_villager(r: f32, rotation_angle: f32, texture: bool) -> Humanoid {
    let t = if texture { T64X32 } else { T64X64 };
    let mut m = Humanoid::base(HumanoidKind::Zombie, r, 0.0, t.0, t.1);
    if texture {
        m.head = Part::new(t, 0, 0);
        m.head.add_box(-4.0, -10.0, -4.0, 8, 6, 8, r);
        m.head.set_pos(0.0, 0.0 + rotation_angle, 0.0);
    } else {
        m.head = Part::new(t, 0, 0);
        m.head.set_pos(0.0, 0.0 + rotation_angle, 0.0);
        m.head.tex(0, 32).add_box(-4.0, -10.0, -4.0, 8, 10, 8, r);
        m.head.tex(24, 32).add_box(-1.0, -3.0, -6.0, 2, 4, 2, r);
    }
    m
}

// ---------------------------------------------------------------------------------------------------------------
// IronGolemModel

pub struct IronGolem {
    pub head: Part,
    pub body: Part,
    pub right_arm: Part,
    pub left_arm: Part,
    pub right_leg: Part,
    pub left_leg: Part,
}

/// `IronGolemModel.getRotation(rotation, tickDelta)` (its second parameter is the period).
pub fn golem_rotation(rotation: f32, period: f32) -> f32 {
    ((rotation % period - period * 0.5).abs() - period * 0.25) / (period * 0.25)
}

impl IronGolem {
    /// `IronGolemModel()` = `(0.0F, -7.0F)`: the first parameter (named `pivotPoint` in these mappings) is the box
    /// inflation, the second (`reduction`) the vertical offset.
    pub fn new() -> Self {
        let (r, off) = (0.0f32, -7.0f32);
        let t = (128, 128);
        let mut head = Part::new(t, 0, 0);
        head.set_pos(0.0, 0.0 + off, -2.0);
        head.tex(0, 0).add_box(-4.0, -12.0, -5.5, 8, 10, 8, r);
        head.tex(24, 0).add_box(-1.0, -5.0, -7.5, 2, 4, 2, r);
        let mut body = Part::new(t, 0, 0);
        body.set_pos(0.0, 0.0 + off, 0.0);
        body.tex(0, 40).add_box(-9.0, -2.0, -6.0, 18, 12, 11, r);
        body.tex(0, 70).add_box(-4.5, 10.0, -3.0, 9, 5, 6, r + 0.5);
        let mut right_arm = Part::new(t, 0, 0);
        right_arm.set_pos(0.0, -7.0, 0.0);
        right_arm.tex(60, 21).add_box(-13.0, -2.5, -3.0, 4, 30, 6, r);
        let mut left_arm = Part::new(t, 0, 0);
        left_arm.set_pos(0.0, -7.0, 0.0);
        left_arm.tex(60, 58).add_box(9.0, -2.5, -3.0, 4, 30, 6, r);
        let mut right_leg = Part::new(t, 0, 22);
        right_leg.set_pos(-4.0, 18.0 + off, 0.0);
        right_leg.tex(37, 0).add_box(-3.5, -3.0, -3.0, 6, 16, 5, r);
        let mut left_leg = Part::new(t, 0, 22);
        left_leg.flipped = true;
        left_leg.tex(60, 0).set_pos(5.0, 18.0 + off, 0.0);
        left_leg.add_box(-3.5, -3.0, -3.0, 6, 16, 5, r);
        Self { head, body, right_arm, left_arm, right_leg, left_leg }
    }

    /// `IronGolemModel.prepare`: the arms (attacking, holding the rose, walking).
    pub fn prepare(&mut self, a: &Anim) {
        let g = a.golem;
        let attack = g.attack_ticks;
        if attack > 0 {
            self.right_arm.rotation_x = -2.0 + 1.5 * golem_rotation(attack as f32 - g.partial, 10.0);
            self.left_arm.rotation_x = -2.0 + 1.5 * golem_rotation(attack as f32 - g.partial, 10.0);
        } else {
            let looking = g.looking_ticks;
            if looking > 0 {
                self.right_arm.rotation_x = -0.8 + 0.025 * golem_rotation(looking as f32, 70.0);
                self.left_arm.rotation_x = 0.0;
            } else {
                self.right_arm.rotation_x = (-0.2 + 1.5 * golem_rotation(a.walk, 13.0)) * a.speed;
                self.left_arm.rotation_x = (-0.2 - 1.5 * golem_rotation(a.walk, 13.0)) * a.speed;
            }
        }
    }

    /// `IronGolemModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        self.right_leg.rotation_x = -1.5 * golem_rotation(a.walk, 13.0) * a.speed;
        self.left_leg.rotation_x = 1.5 * golem_rotation(a.walk, 13.0) * a.speed;
        self.right_leg.rotation_y = 0.0;
        self.left_leg.rotation_y = 0.0;
    }

    /// `IronGolemModel.render` (`prepare` has run).
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.prepare(a);
        self.setup(a);
        self.head.render(scale);
        self.body.render(scale);
        self.right_leg.render(scale);
        self.left_leg.render(scale);
        self.right_arm.render(scale);
        self.left_arm.render(scale);
    }
}

impl Default for IronGolem {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// SnowGolemModel

pub struct SnowGolem {
    pub top: Part,
    pub bottom: Part,
    pub head: Part,
    pub right_arm: Part,
    pub left_arm: Part,
}

impl SnowGolem {
    pub fn new() -> Self {
        let var1 = 4.0f32;
        let var2 = 0.0f32;
        let mut head = Part::new(T64X64, 0, 0);
        head.add_box(-4.0, -8.0, -4.0, 8, 8, 8, var2 - 0.5);
        head.set_pos(0.0, 0.0 + var1, 0.0);
        let mut right_arm = Part::new(T64X64, 32, 0);
        right_arm.add_box(-1.0, 0.0, -1.0, 12, 2, 2, var2 - 0.5);
        right_arm.set_pos(0.0, 0.0 + var1 + 9.0 - 7.0, 0.0);
        let mut left_arm = Part::new(T64X64, 32, 0);
        left_arm.add_box(-1.0, 0.0, -1.0, 12, 2, 2, var2 - 0.5);
        left_arm.set_pos(0.0, 0.0 + var1 + 9.0 - 7.0, 0.0);
        let mut top = Part::new(T64X64, 0, 16);
        top.add_box(-5.0, -10.0, -5.0, 10, 10, 10, var2 - 0.5);
        top.set_pos(0.0, 0.0 + var1 + 9.0, 0.0);
        let mut bottom = Part::new(T64X64, 0, 36);
        bottom.add_box(-6.0, -12.0, -6.0, 12, 12, 12, var2 - 0.5);
        bottom.set_pos(0.0, 0.0 + var1 + 20.0, 0.0);
        Self { top, bottom, head, right_arm, left_arm }
    }

    /// `SnowGolemModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        self.top.rotation_y = a.yaw / DEG * 0.25;
        let var8 = sin(self.top.rotation_y);
        let var9 = cos(self.top.rotation_y);
        self.right_arm.rotation_z = 1.0;
        self.left_arm.rotation_z = -1.0;
        self.right_arm.rotation_y = 0.0 + self.top.rotation_y;
        self.left_arm.rotation_y = PI + self.top.rotation_y;
        self.right_arm.x = var9 * 5.0;
        self.right_arm.z = -var8 * 5.0;
        self.left_arm.x = -var9 * 5.0;
        self.left_arm.z = var8 * 5.0;
    }

    /// `SnowGolemModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        self.top.render(scale);
        self.bottom.render(scale);
        self.head.render(scale);
        self.right_arm.render(scale);
        self.left_arm.render(scale);
    }
}

impl Default for SnowGolem {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// GhastModel

pub struct Ghast {
    pub body: Part,
    pub tentacles: [Part; 9],
}

impl Ghast {
    pub fn new() -> Self {
        let var1 = -16i32;
        let mut body = Part::new(T64X32, 0, 0);
        body.add_box(-8.0, -8.0, -8.0, 16, 16, 16, 0.0);
        body.y += (24 + var1) as f32;
        let random = JavaRandom::new(1660);
        let tentacles = std::array::from_fn(|i| {
            let i = i as i32;
            let mut t = Part::new(T64X32, 0, 0);
            let var4 = (((i % 3) as f32 - (i / 3 % 2) as f32 * 0.5 + 0.25) / 2.0 * 2.0 - 1.0) * 5.0;
            let var5 = ((i / 3) as f32 / 2.0 * 2.0 - 1.0) * 5.0;
            let var6 = random.next_int_bounded(7) + 8;
            t.add_box(-1.0, 0.0, -1.0, 2, var6, 2, 0.0);
            t.x = var4;
            t.z = var5;
            t.y = (31 + var1) as f32;
            t
        });
        Self { body, tentacles }
    }

    /// `GhastModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        for (i, t) in self.tentacles.iter_mut().enumerate() {
            t.rotation_x = 0.2 * sin(a.bob * 0.3 + i as f32) + 0.4;
        }
    }

    /// `GhastModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        let _region = mx::region();
        self.setup(a);
        mx::push();
        mx::translate(0.0, 0.6, 0.0);
        self.body.render(scale);
        for t in &self.tentacles {
            t.render(scale);
        }
        mx::pop();
    }
}

impl Default for Ghast {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MagmaCubeModel

pub struct MagmaCube {
    pub slices: [Part; 8],
    pub body: Part,
}

impl MagmaCube {
    pub fn new() -> Self {
        let slices = std::array::from_fn(|i| {
            let i = i as i32;
            let (mut u, mut v) = (0, i);
            if i == 2 {
                u = 24;
                v = 10;
            } else if i == 3 {
                u = 24;
                v = 19;
            }
            let mut s = Part::new(T64X32, u, v);
            s.add_box(-4.0, (16 + i) as f32, -4.0, 8, 1, 8, 0.0);
            s
        });
        let mut body = Part::new(T64X32, 0, 16);
        body.add_box(-2.0, 18.0, -2.0, 4, 4, 4, 0.0);
        Self { slices, body }
    }

    /// `MagmaCubeModel.prepare`: the slices spread with the interpolated stretch.
    pub fn prepare(&mut self, a: &Anim) {
        let mut var6 = a.stretch;
        if var6 < 0.0 {
            var6 = 0.0;
        }
        for (i, s) in self.slices.iter_mut().enumerate() {
            s.y = -((4 - i as i32) as f32) * var6 * 1.7;
        }
    }

    /// `MagmaCubeModel.render` (`prepare` first, as `LivingEntityRenderer` calls it).
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.prepare(a);
        self.body.render(scale);
        for s in &self.slices {
            s.render(scale);
        }
    }
}

impl Default for MagmaCube {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// WitherModel

/// `WitherModel`: three skulls (the middle one turns with the head, the side ones with `prepare`), the shoulders, the spine and the tail.
pub struct Wither {
    body: [Part; 3],
    skulls: [Part; 3],
}

impl Wither {
    pub fn new() -> Self {
        let t = T64X64;
        let mut b0 = Part::new(t, 0, 16);
        b0.add_box(-10.0, 3.9, -0.5, 20, 3, 3, 0.0);
        let mut b1 = Part::new(t, 0, 0);
        b1.set_pos(-2.0, 6.9, -0.5);
        b1.tex(0, 22).add_box(0.0, 0.0, 0.0, 3, 10, 3, 0.0);
        b1.tex(24, 22).add_box(-4.0, 1.5, 0.5, 11, 2, 2, 0.0);
        b1.tex(24, 22).add_box(-4.0, 4.0, 0.5, 11, 2, 2, 0.0);
        b1.tex(24, 22).add_box(-4.0, 6.5, 0.5, 11, 2, 2, 0.0);
        let mut b2 = Part::new(t, 12, 22);
        b2.add_box(0.0, 0.0, 0.0, 3, 6, 3, 0.0);
        let mut s0 = Part::new(t, 0, 0);
        s0.add_box(-4.0, -4.0, -4.0, 8, 8, 8, 0.0);
        let mut s1 = Part::new(t, 32, 0);
        s1.add_box(-4.0, -4.0, -4.0, 6, 6, 6, 0.0);
        s1.x = -8.0;
        s1.y = 4.0;
        let mut s2 = Part::new(t, 32, 0);
        s2.add_box(-4.0, -4.0, -4.0, 6, 6, 6, 0.0);
        s2.x = 10.0;
        s2.y = 4.0;
        Self { body: [b0, b1, b2], skulls: [s0, s1, s2] }
    }

    /// `WitherModel.setupAnimation`: the spine and the tail sway with the bob, the middle skull follows the head.
    fn setup(&mut self, a: &Anim) {
        let var8 = cos(a.bob * 0.1);
        self.body[1].rotation_x = (0.065f32 + 0.05f32 * var8) * PI;
        let (rx, y) = (self.body[1].rotation_x, 6.9f32 + cos(self.body[1].rotation_x) * 10.0f32);
        self.body[2].set_pos(-2.0, y, -0.5f32 + sin(rx) * 10.0f32);
        self.body[2].rotation_x = (0.265f32 + 0.1f32 * var8) * PI;
        self.skulls[0].rotation_y = a.yaw / DEG;
        self.skulls[0].rotation_x = a.pitch / DEG;
    }

    /// `WitherModel.prepare`: the side skulls' angles (`getHeadYaw(i) - bodyYaw`, `getHeadPitch(i)`).
    pub fn prepare(&mut self, heads: [(f32, f32); 2]) {
        for i in 1..3 {
            self.skulls[i].rotation_y = heads[i - 1].0 / DEG;
            self.skulls[i].rotation_x = heads[i - 1].1 / DEG;
        }
    }

    /// `WitherModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.prepare(a.wither_heads);
        self.setup(a);
        for s in &self.skulls {
            s.render(scale);
        }
        for b in &self.body {
            b.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// BlazeModel

pub struct Blaze {
    pub rods: [Part; 12],
    pub head: Part,
}

impl Blaze {
    pub fn new() -> Self {
        let rods = std::array::from_fn(|_| {
            let mut r = Part::new(T64X32, 0, 16);
            r.add_box(0.0, 0.0, 0.0, 2, 8, 2, 0.0);
            r
        });
        let mut head = Part::new(T64X32, 0, 0);
        head.add_box(-4.0, -4.0, -4.0, 8, 8, 8, 0.0);
        Self { rods, head }
    }

    /// `BlazeModel.setupAnimation`: three rings of rods turning at different speeds, and the head.
    pub fn setup(&mut self, a: &Anim) {
        let bob = a.bob;
        let mut var8 = bob * PI * -0.1;
        for i in 0..4 {
            self.rods[i].y = -2.0 + cos((i as f32 * 2.0 + bob) * 0.25);
            self.rods[i].x = cos(var8) * 9.0;
            self.rods[i].z = sin(var8) * 9.0;
            var8 += (std::f64::consts::PI / 2.0) as f32;
        }
        let mut var10 = (std::f64::consts::PI / 4.0) as f32 + bob * PI * 0.03;
        for i in 4..8 {
            self.rods[i].y = 2.0 + cos((i as f32 * 2.0 + bob) * 0.25);
            self.rods[i].x = cos(var10) * 7.0;
            self.rods[i].z = sin(var10) * 7.0;
            var10 += (std::f64::consts::PI / 2.0) as f32;
        }
        let mut var11 = 0.47123894f32 + bob * PI * -0.05;
        for i in 8..12 {
            self.rods[i].y = 11.0 + cos((i as f32 * 1.5 + bob) * 0.5);
            self.rods[i].x = cos(var11) * 5.0;
            self.rods[i].z = sin(var11) * 5.0;
            var11 += (std::f64::consts::PI / 2.0) as f32;
        }
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
    }

    /// `BlazeModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        self.head.render(scale);
        for r in &self.rods {
            r.render(scale);
        }
    }
}

impl Default for Blaze {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// WitchModel

/// `WitchModel(reduction)`: a `VillagerModel(reduction, 0, 64, 128)` with a mole on the nose and the hat (a brim and three
/// leaning, narrowing cones) on the head.
pub struct Witch {
    pub villager: Villager,
}

impl Witch {
    pub fn new(r: f32) -> Self {
        let t = (64, 128);
        let mut v = Villager::with(r, 0.0, t);
        let mut mole = Part::new(t, 0, 0);
        mole.set_pos(0.0, -2.0, 0.0);
        mole.tex(0, 0).add_box(0.0, 3.0, -6.75, 1, 1, 1, -0.25);
        v.head.children[0].children.push(mole);
        let mut hat = Part::new(t, 0, 0);
        hat.set_pos(-5.0, -10.03125, -5.0);
        hat.tex(0, 64).add_box(0.0, 0.0, 0.0, 10, 2, 10, 0.0);
        let mut var2 = Part::new(t, 0, 0);
        var2.set_pos(1.75, -4.0, 2.0);
        var2.tex(0, 76).add_box(0.0, 0.0, 0.0, 7, 4, 7, 0.0);
        var2.rotation_x = -0.05235988;
        var2.rotation_z = 0.02617994;
        let mut var3 = Part::new(t, 0, 0);
        var3.set_pos(1.75, -4.0, 2.0);
        var3.tex(0, 87).add_box(0.0, 0.0, 0.0, 4, 4, 4, 0.0);
        var3.rotation_x = -0.10471976;
        var3.rotation_z = 0.05235988;
        let mut var4 = Part::new(t, 0, 0);
        var4.set_pos(1.75, -2.0, 2.0);
        var4.tex(0, 95).add_box(0.0, 0.0, 0.0, 1, 2, 1, 0.25);
        var4.rotation_x = (-std::f64::consts::PI / 15.0) as f32;
        var4.rotation_z = 0.10471976;
        var3.children.push(var4);
        var2.children.push(var3);
        hat.children.push(var2);
        v.head.children.push(hat);
        Self { villager: v }
    }

    /// `VillagerModel.nose` (the held item hangs from it).
    pub fn nose(&self) -> &Part {
        &self.villager.head.children[0]
    }

    /// `WitchModel.setupAnimation`; `item_in_hand`: `WitchRenderer.render` set `itemInHand` from `getDisplayItemInHand`.
    pub fn setup(&mut self, a: &Anim, item_in_hand: bool) {
        self.villager.setup(a);
        let nose = &mut self.villager.head.children[0];
        nose.translate = [0.0; 3];
        let var8 = 0.01f32 * (a.network_id % 10) as f32;
        nose.rotation_x = sin(a.entity_ticks as f32 * var8) * 4.5 * PI / 180.0;
        nose.rotation_y = 0.0;
        nose.rotation_z = cos(a.entity_ticks as f32 * var8) * 2.5 * PI / 180.0;
        if item_in_hand {
            nose.rotation_x = -0.9;
            nose.translate[2] = -0.09375;
            nose.translate[1] = 0.1875;
        }
    }

    /// `VillagerModel.render` (through `WitchModel.setupAnimation`).
    pub fn render(&mut self, a: &Anim, item_in_hand: bool, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a, item_in_hand);
        let v = &self.villager;
        v.head.render(scale);
        v.body.render(scale);
        v.right_leg.render(scale);
        v.left_leg.render(scale);
        v.arms.render(scale);
    }
}

impl Default for Witch {
    fn default() -> Self {
        Self::new(0.0)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// SilverfishModel

const SEGMENT_LOCATIONS: [[i32; 3]; 7] = [[3, 2, 2], [4, 3, 2], [6, 4, 3], [3, 3, 3], [2, 2, 3], [2, 1, 2], [1, 1, 2]];
const SEGMENT_SIZES: [[i32; 2]; 7] = [[0, 0], [0, 4], [0, 9], [0, 16], [0, 22], [11, 0], [13, 4]];

/// `SilverfishModel`: seven body segments that wriggle and three scale plates over the 3rd, 5th and 2nd.
pub struct Silverfish {
    pub body: [Part; 7],
    pub scales: [Part; 3],
}

impl Silverfish {
    pub fn new() -> Self {
        let mut radii = [0.0f32; 7];
        let mut var1 = -3.5f32;
        let body: [Part; 7] = std::array::from_fn(|i| {
            let loc = SEGMENT_LOCATIONS[i];
            let mut p = Part::new(T64X32, SEGMENT_SIZES[i][0], SEGMENT_SIZES[i][1]);
            p.add_box(loc[0] as f32 * -0.5, 0.0, loc[2] as f32 * -0.5, loc[0], loc[1], loc[2], 0.0);
            p.set_pos(0.0, (24 - loc[1]) as f32, var1);
            radii[i] = var1;
            if i < 6 {
                var1 += (loc[2] + SEGMENT_LOCATIONS[i + 1][2]) as f32 * 0.5;
            }
            p
        });
        let l = SEGMENT_LOCATIONS;
        let mut s0 = Part::new(T64X32, 20, 0);
        s0.add_box(-5.0, 0.0, l[2][2] as f32 * -0.5, 10, 8, l[2][2], 0.0);
        s0.set_pos(0.0, 16.0, radii[2]);
        let mut s1 = Part::new(T64X32, 20, 11);
        s1.add_box(-3.0, 0.0, l[4][2] as f32 * -0.5, 6, 4, l[4][2], 0.0);
        s1.set_pos(0.0, 20.0, radii[4]);
        let mut s2 = Part::new(T64X32, 20, 18);
        s2.add_box(-3.0, 0.0, l[4][2] as f32 * -0.5, 6, 5, l[1][2], 0.0);
        s2.set_pos(0.0, 19.0, radii[1]);
        Self { body, scales: [s0, s1, s2] }
    }

    /// `SilverfishModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        for i in 0..7 {
            let d = (i as i32 - 2).abs();
            self.body[i].rotation_y = cos(a.bob * 0.9 + i as f32 * 0.15 * PI) * PI * 0.05 * (1 + d) as f32;
            self.body[i].x = sin(a.bob * 0.9 + i as f32 * 0.15 * PI) * PI * 0.2 * d as f32;
        }
        self.scales[0].rotation_y = self.body[2].rotation_y;
        self.scales[1].rotation_y = self.body[4].rotation_y;
        self.scales[1].x = self.body[4].x;
        self.scales[2].rotation_y = self.body[1].rotation_y;
        self.scales[2].x = self.body[1].x;
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        for b in &self.body {
            b.render(scale);
        }
        for s in &self.scales {
            s.render(scale);
        }
    }
}

impl Default for Silverfish {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// OcelotModel

/// `OcelotModel`: the pose (`state`: 0 sneaking, 1 standing, 2 sprinting, 3 sitting) is set by `prepare` from the
/// ocelot's flags and read by `setupAnimation`.
pub struct Ocelot {
    pub back_left_leg: Part,
    pub back_right_leg: Part,
    pub front_left_leg: Part,
    pub front_right_leg: Part,
    pub upper_tail: Part,
    pub lower_tail: Part,
    pub head: Part,
    pub body: Part,
    pub state: i32,
}

impl Ocelot {
    pub fn new() -> Self {
        let mut head = Part::new(T64X32, 0, 0);
        head.tex(0, 0).add_box(-2.5, -2.0, -3.0, 5, 4, 5, 0.0);
        head.tex(0, 24).add_box(-1.5, 0.0, -4.0, 3, 2, 2, 0.0);
        head.tex(0, 10).add_box(-2.0, -3.0, 0.0, 1, 1, 2, 0.0);
        head.tex(6, 10).add_box(1.0, -3.0, 0.0, 1, 1, 2, 0.0);
        head.set_pos(0.0, 15.0, -9.0);
        let mut body = Part::new(T64X32, 20, 0);
        body.add_box(-2.0, 3.0, -8.0, 4, 16, 6, 0.0);
        body.set_pos(0.0, 12.0, -10.0);
        let mut upper_tail = Part::new(T64X32, 0, 15);
        upper_tail.add_box(-0.5, 0.0, 0.0, 1, 8, 1, 0.0);
        upper_tail.rotation_x = 0.9;
        upper_tail.set_pos(0.0, 15.0, 8.0);
        let mut lower_tail = Part::new(T64X32, 4, 15);
        lower_tail.add_box(-0.5, 0.0, 0.0, 1, 8, 1, 0.0);
        lower_tail.set_pos(0.0, 20.0, 14.0);
        let mut back_left_leg = Part::new(T64X32, 8, 13);
        back_left_leg.add_box(-1.0, 0.0, 1.0, 2, 6, 2, 0.0);
        back_left_leg.set_pos(1.1, 18.0, 5.0);
        let mut back_right_leg = Part::new(T64X32, 8, 13);
        back_right_leg.add_box(-1.0, 0.0, 1.0, 2, 6, 2, 0.0);
        back_right_leg.set_pos(-1.1, 18.0, 5.0);
        let mut front_left_leg = Part::new(T64X32, 40, 0);
        front_left_leg.add_box(-1.0, 0.0, 0.0, 2, 10, 2, 0.0);
        front_left_leg.set_pos(1.2, 13.8, -5.0);
        let mut front_right_leg = Part::new(T64X32, 40, 0);
        front_right_leg.add_box(-1.0, 0.0, 0.0, 2, 10, 2, 0.0);
        front_right_leg.set_pos(-1.2, 13.8, -5.0);
        Self { back_left_leg, back_right_leg, front_left_leg, front_right_leg, upper_tail, lower_tail, head, body, state: 1 }
    }

    /// `OcelotModel.prepare` (sneaking, sprinting, sitting: `isSneaking`, `isSprinting`, `isSitting`).
    pub fn prepare(&mut self, sneaking: bool, sprinting: bool, sitting: bool) {
        self.body.y = 12.0;
        self.body.z = -10.0;
        self.head.y = 15.0;
        self.head.z = -9.0;
        self.upper_tail.y = 15.0;
        self.upper_tail.z = 8.0;
        self.lower_tail.y = 20.0;
        self.lower_tail.z = 14.0;
        self.front_left_leg.y = 13.8;
        self.front_right_leg.y = 13.8;
        self.front_left_leg.z = -5.0;
        self.front_right_leg.z = -5.0;
        self.back_left_leg.y = 18.0;
        self.back_right_leg.y = 18.0;
        self.back_left_leg.z = 5.0;
        self.back_right_leg.z = 5.0;
        self.upper_tail.rotation_x = 0.9;
        let half_pi = (std::f64::consts::PI / 2.0) as f32;
        if sneaking {
            self.body.y += 1.0;
            self.head.y += 2.0;
            self.upper_tail.y += 1.0;
            self.lower_tail.y += -4.0;
            self.lower_tail.z += 2.0;
            self.upper_tail.rotation_x = half_pi;
            self.lower_tail.rotation_x = half_pi;
            self.state = 0;
        } else if sprinting {
            self.lower_tail.y = self.upper_tail.y;
            self.lower_tail.z += 2.0;
            self.upper_tail.rotation_x = half_pi;
            self.lower_tail.rotation_x = half_pi;
            self.state = 2;
        } else if sitting {
            self.body.rotation_x = (std::f64::consts::PI / 4.0) as f32;
            self.body.y += -4.0;
            self.body.z += 5.0;
            self.head.y += -3.3;
            self.head.z += 1.0;
            self.upper_tail.y += 8.0;
            self.upper_tail.z += -2.0;
            self.lower_tail.y += 2.0;
            self.lower_tail.z += -0.8;
            self.upper_tail.rotation_x = 1.7278761;
            self.lower_tail.rotation_x = 2.670354;
            let r = (-std::f64::consts::PI / 20.0) as f32;
            self.front_left_leg.rotation_x = r;
            self.front_right_leg.rotation_x = r;
            self.front_left_leg.y = 15.8;
            self.front_right_leg.y = 15.8;
            self.front_left_leg.z = -7.0;
            self.front_right_leg.z = -7.0;
            let r = (-std::f64::consts::PI / 2.0) as f32;
            self.back_left_leg.rotation_x = r;
            self.back_right_leg.rotation_x = r;
            self.back_left_leg.y = 21.0;
            self.back_right_leg.y = 21.0;
            self.back_left_leg.z = 1.0;
            self.back_right_leg.z = 1.0;
            self.state = 3;
        } else {
            self.state = 1;
        }
    }

    /// `OcelotModel.setupAnimation`.
    pub fn setup(&mut self, a: &Anim) {
        self.head.rotation_x = a.pitch / DEG;
        self.head.rotation_y = a.yaw / DEG;
        if self.state != 3 {
            self.body.rotation_x = (std::f64::consts::PI / 2.0) as f32;
            let (w, s) = (a.walk, a.speed);
            if self.state == 2 {
                self.back_left_leg.rotation_x = cos(w * 0.6662) * 1.0 * s;
                self.back_right_leg.rotation_x = cos(w * 0.6662 + 0.3) * 1.0 * s;
                self.front_left_leg.rotation_x = cos(w * 0.6662 + PI + 0.3) * 1.0 * s;
                self.front_right_leg.rotation_x = cos(w * 0.6662 + PI) * 1.0 * s;
                self.lower_tail.rotation_x = 1.7278761 + (std::f64::consts::PI / 10.0) as f32 * cos(w) * s;
            } else {
                self.back_left_leg.rotation_x = cos(w * 0.6662) * 1.0 * s;
                self.back_right_leg.rotation_x = cos(w * 0.6662 + PI) * 1.0 * s;
                self.front_left_leg.rotation_x = cos(w * 0.6662 + PI) * 1.0 * s;
                self.front_right_leg.rotation_x = cos(w * 0.6662) * 1.0 * s;
                if self.state == 1 {
                    self.lower_tail.rotation_x = 1.7278761 + (std::f64::consts::PI / 4.0) as f32 * cos(w) * s;
                } else {
                    self.lower_tail.rotation_x = 1.7278761 + 0.47123894 * cos(w) * s;
                }
            }
        }
    }

    /// `OcelotModel.render` (a kitten draws a smaller head and body).
    pub fn render(&mut self, a: &Anim, scale: f32) {
        let _region = mx::region();
        self.prepare(a.sneaking, a.sprinting, a.sitting);
        self.setup(a);
        if a.baby {
            let var8 = 2.0f32;
            mx::push();
            mx::scale(1.5 / var8, 1.5 / var8, 1.5 / var8);
            mx::translate(0.0, 10.0 * scale, 4.0 * scale);
            self.head.render(scale);
            mx::pop();
            mx::push();
            mx::scale(1.0 / var8, 1.0 / var8, 1.0 / var8);
            mx::translate(0.0, 24.0 * scale, 0.0);
            self.body.render(scale);
            self.back_left_leg.render(scale);
            self.back_right_leg.render(scale);
            self.front_left_leg.render(scale);
            self.front_right_leg.render(scale);
            self.upper_tail.render(scale);
            self.lower_tail.render(scale);
            mx::pop();
        } else {
            self.head.render(scale);
            self.body.render(scale);
            self.upper_tail.render(scale);
            self.lower_tail.render(scale);
            self.back_left_leg.render(scale);
            self.back_right_leg.render(scale);
            self.front_left_leg.render(scale);
            self.front_right_leg.render(scale);
        }
    }
}

impl Default for Ocelot {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// A5-2: a geared guard's parts: separate arms at the biped's pivots (0.7.16 item 11: 12 pixels long, a player's arm: the 4 x 8 x 4 sleeve and a 4 x 4 x 4 forearm
    /// under it), a tunic without the robe (the body has the robe as its second box), and armour of the biped's pose with the biped's 12-pixel arms.
    #[test]
    fn guard_parts() {
        let v = Villager::new(0.0);
        assert_eq!((v.body.boxes.len(), v.tunic.boxes.len()), (2, 1));
        assert_eq!(v.tunic.boxes[0].min, v.body.boxes[0].min);
        assert_eq!(v.tunic.boxes[0].max, v.body.boxes[0].max);
        for (arm, x) in [(&v.guard_right, -5.0), (&v.guard_left, 5.0)] {
            assert_eq!((arm.x, arm.y, arm.z), (x, 2.0, 0.0));
            assert_eq!(arm.boxes.len(), 2);
            let (lo, hi) = (arm.boxes[0].min, arm.boxes[0].max);
            assert_eq!([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]], [4.0, 8.0, 4.0]);
            // the forearm continues the sleeve down to 12 pixels in all, from the shoulder (-2) to the hand (10)
            let (lo2, hi2) = (arm.boxes[1].min, arm.boxes[1].max);
            assert_eq!([hi2[0] - lo2[0], hi2[1] - lo2[1], hi2[2] - lo2[2]], [4.0, 4.0, 4.0]);
            assert!(near(lo2[1], hi[1]) && near(hi2[1] - lo[1], 12.0));
        }
        let armor = guard_armor(1.2);
        assert_eq!(armor.kind, HumanoidKind::Biped);
        let (lo, hi) = (armor.right_arm.boxes[0].min, armor.right_arm.boxes[0].max);
        assert!(near(hi[1] - lo[1], 12.0), "the armour's arms are a player's");
        assert!(near(armor.left_arm.boxes[0].max[1] - armor.left_arm.boxes[0].min[1], 12.0));
        // the helmet is the zombie villager's 6-tall one over the 10-tall head
        assert!(near(armor.head.boxes[0].max[1] - armor.head.boxes[0].min[1], 6.0));
    }

    /// P19-V6 (playtest 0.7.19): the guard's armour layers carry exactly the guard's limbs: for a set of walk / run swings, poses and arm modes, every
    /// armour part (head, legs, arms, body angle) has the pivot height, angles and (legs, arms) pivots of the guard's own part. Before, the armour legs used the
    /// biped's full swing (1.4 instead of 0.7) and pivots, so they ran out of step with the guard's legs.
    #[test]
    fn guard_armour_follows_the_guard_limbs() {
        use crate::vox_show::{ArmsMode, VoxPose};
        let poses = [
            VoxPose::default(),
            VoxPose { drop: 6.0, head_x: 0.4, arms_x: None, legs_x: Some(-1.4) },
            VoxPose { drop: -2.0, head_x: 0.0, arms_x: Some(-1.0), legs_x: None },
        ];
        let mut guard = Villager::new(0.0);
        let mut armour = [guard_armor(1.2), guard_armor(0.5)];
        for (walk, speed) in [(0.0, 0.0), (1.3, 0.4), (7.7, 1.0), (-3.1, 0.9), (25.0, 1.0)] {
            for pose in &poses {
                for mode in [ArmsMode::Hang, ArmsMode::Weapon] {
                    for (attack, bob, yaw, pitch) in [(0.0, 3.0, 0.0, 0.0), (0.4, 11.0, 20.0, -15.0)] {
                        let a = Anim {
                            walk,
                            speed,
                            bob,
                            yaw,
                            pitch,
                            attack,
                            item_right: i32::from(mode == ArmsMode::Weapon),
                            guard: Some(crate::entity_model::GuardPose { drop: pose.drop, head_x: pose.head_x, legs_x: pose.legs_x }),
                            ..Default::default()
                        };
                        let (hy, by, ay, ly) = guard.pose_guard(&a, pose, mode);
                        for m in &mut armour {
                            m.setup(&a);
                            let g = &guard;
                            for (arm, leg, gl, gr) in [(&m.right_leg, &m.left_leg, &g.right_leg, &g.left_leg)] {
                                for (am, gm) in [(arm, gl), (leg, gr)] {
                                    let ctx = format!("leg walk {walk} speed {speed} pose {pose:?} mode {mode:?}");
                                    assert_eq!((am.x, am.y, am.z), (gm.x, gm.y, gm.z), "{ctx}");
                                    assert_eq!((am.rotation_x, am.rotation_y), (gm.rotation_x, gm.rotation_y), "{ctx}");
                                }
                            }
                            for (am, gm, what) in [(&m.right_arm, &g.guard_right, "right arm"), (&m.left_arm, &g.guard_left, "left arm")] {
                                let ctx = format!("{what} walk {walk} speed {speed} pose {pose:?} mode {mode:?} attack {attack}");
                                assert_eq!((am.x, am.y, am.z), (gm.x, gm.y, gm.z), "{ctx}");
                                assert!(near(am.rotation_x, gm.rotation_x) && near(am.rotation_y, gm.rotation_y) && near(am.rotation_z, gm.rotation_z), "{ctx}");
                            }
                            let ctx = format!("head/body walk {walk} pose {pose:?} attack {attack}");
                            assert_eq!((m.head.y, m.head.rotation_x, m.head.rotation_y), (g.head.y, g.head.rotation_x, g.head.rotation_y), "{ctx}");
                            assert_eq!((m.body.y, m.body.rotation_y), (g.body.y, g.body.rotation_y), "{ctx}");
                        }
                        // (what `render_guard` does after drawing: the heights go back, so the next pose starts from the model's own)
                        guard.head.y = hy;
                        guard.body.y = by;
                        guard.guard_right.y = ay;
                        guard.guard_left.y = ay;
                        guard.right_leg.y = ly;
                        guard.left_leg.y = ly;
                    }
                }
            }
        }
    }

    /// The witch: the villager's parts on a 64 x 128 sheet, the mole under the nose and the hat (brim, then three cones)
    /// as children of the head after the nose.
    #[test]
    fn witch_parts() {
        let w = Witch::new(0.0);
        assert_eq!(w.villager.head.children.len(), 2);
        assert_eq!(w.nose().children.len(), 1);
        assert_eq!(w.nose().children[0].boxes[0].min, [0.0, 3.0, -6.75]);
        let hat = &w.villager.head.children[1];
        assert_eq!((hat.x, hat.y, hat.z), (-5.0, -10.03125, -5.0));
        assert_eq!(hat.tex_h, 128.0);
        assert_eq!(hat.children[0].children[0].children[0].boxes[0].max, [1.0, 2.0, 1.0]);
    }

    /// The silverfish: seven segments along z, the scale plates on the third, fifth and second.
    #[test]
    fn silverfish_segments() {
        let s = Silverfish::new();
        assert!(near(s.body[0].z, -3.5));
        assert!(near(s.body[1].z, -1.5));
        assert!(near(s.body[2].z, 1.0));
        assert!(near(s.scales[0].z, s.body[2].z));
        assert!(near(s.scales[1].z, s.body[4].z));
        assert!(near(s.scales[2].z, s.body[1].z));
        assert_eq!((s.body[6].y, s.scales[0].y), (23.0, 16.0));
    }

    /// The ocelot's `prepare`: sneaking lowers the body one unit and the head two, sitting tilts the body by 45 degrees and
    /// sets state 3 (which `setupAnimation` leaves alone).
    #[test]
    fn ocelot_poses() {
        let mut o = Ocelot::new();
        o.prepare(true, false, false);
        assert_eq!((o.state, o.body.y, o.head.y), (0, 13.0, 17.0));
        o.prepare(false, true, false);
        assert_eq!((o.state, o.lower_tail.y), (2, 15.0));
        o.prepare(false, false, true);
        assert_eq!(o.state, 3);
        assert!(near(o.body.rotation_x, std::f32::consts::FRAC_PI_4));
        assert!(near(o.back_left_leg.y, 21.0));
        o.prepare(false, false, false);
        assert_eq!((o.state, o.head.y), (1, 15.0));
    }

    /// The villager: the head (0,0) -4..4 x -10..0, the nose child at (0,-2,0) with `addBox(-1, -1, -6, 2, 4, 2)`, the
    /// body's second (coat) box inflated by 0.5, the arms' three boxes and the mirrored left leg.
    #[test]
    fn villager_boxes() {
        let v = Villager::new(0.0);
        assert_eq!(v.head.boxes[0].min, [-4.0, -10.0, -4.0]);
        assert_eq!(v.head.boxes[0].max, [4.0, 0.0, 4.0]);
        let nose = &v.head.children[0];
        assert_eq!((nose.x, nose.y, nose.z), (0.0, -2.0, 0.0));
        assert_eq!(nose.boxes[0].min, [-1.0, -1.0, -6.0]);
        assert_eq!(nose.boxes[0].max, [1.0, 3.0, -4.0]);
        // the nose's texture offset (24, 0): its front face (z min) is u 26..28, v 2..6 of the 64 x 64 sheet
        assert_eq!(nose.boxes[0].quads[4].uv[1], [26.0 / 64.0, 2.0 / 64.0]);
        assert_eq!(v.body.boxes.len(), 2);
        assert_eq!(v.body.boxes[0].max, [4.0, 12.0, 3.0]);
        // the coat: 8 x 18 x 6 inflated by 0.5
        assert_eq!(v.body.boxes[1].quads[4].pos[0], [4.5, -0.5, -3.5]);
        assert_eq!(v.body.boxes[1].quads[4].uv[1], [6.0 / 64.0, 44.0 / 64.0]);
        assert_eq!(v.arms.boxes.len(), 3);
        assert_eq!(v.arms.boxes[0].min, [-8.0, -2.0, -2.0]);
        assert_eq!(v.arms.boxes[1].min, [4.0, -2.0, -2.0]);
        assert_eq!(v.arms.boxes[2].min, [-4.0, 2.0, -2.0]);
        assert_eq!((v.arms.x, v.arms.y), (0.0, 2.0));
        assert_eq!((v.right_leg.x, v.right_leg.y, v.left_leg.x), (-2.0, 12.0, 2.0));
        // a flipped left leg swaps its x extent
        assert_eq!(v.left_leg.boxes[0].quads[4].pos[0], [-2.0, 12.0, -2.0]);
        assert_eq!(v.right_leg.boxes[0].quads[4].pos[0], [2.0, 0.0, -2.0]);
    }

    /// `setupAnimation`: the folded arms are fixed at (y 3, z -1, -0.75 rad); the legs swing at half the biped's amplitude.
    #[test]
    fn villager_animation() {
        let mut v = Villager::new(0.0);
        v.setup(&Anim { walk: 1.0, speed: 1.0, yaw: 90.0, pitch: 45.0, ..Default::default() });
        assert_eq!((v.arms.y, v.arms.z, v.arms.rotation_x), (3.0, -1.0, -0.75));
        assert!(near(v.head.rotation_y, std::f32::consts::FRAC_PI_2) && near(v.head.rotation_x, std::f32::consts::FRAC_PI_4));
        assert!(near(v.right_leg.rotation_x, cos(0.6662) * 0.7));
        assert!(near(v.left_leg.rotation_x, cos(0.6662 + PI) * 0.7));
    }

    /// The zombie villager's head: two boxes on the 64 x 64 sheet at (0,32) and (24,32); the armour variant one 8 x 6 x 8
    /// box on 64 x 32.
    #[test]
    fn zombie_villager_heads() {
        let z = zombie_villager(0.0, 0.0, false);
        assert_eq!(z.head.boxes.len(), 2);
        assert_eq!(z.head.boxes[0].min, [-4.0, -10.0, -4.0]);
        assert_eq!(z.head.boxes[1].min, [-1.0, -3.0, -6.0]);
        assert_eq!(z.head.boxes[1].quads[4].uv[1], [26.0 / 64.0, 34.0 / 64.0]);
        let a = zombie_villager(1.0, 0.0, true);
        assert_eq!(a.head.boxes.len(), 1);
        assert_eq!(a.head.boxes[0].max, [4.0, -4.0, 4.0]);
        assert_eq!(a.head.boxes[0].quads[4].pos[0], [5.0, -11.0, -5.0]);
        assert_eq!(a.head.tex_h, 32.0);
    }

    #[test]
    fn iron_golem_boxes() {
        let g = IronGolem::new();
        assert_eq!((g.head.x, g.head.y, g.head.z), (0.0, -7.0, -2.0));
        assert_eq!(g.head.boxes[0].min, [-4.0, -12.0, -5.5]);
        assert_eq!(g.head.boxes[1].min, [-1.0, -5.0, -7.5]);
        assert_eq!(g.body.boxes[0].max, [9.0, 10.0, 5.0]);
        assert_eq!(g.body.boxes[1].quads[4].pos[0], [5.0, 9.5, -3.5]);
        assert_eq!((g.right_arm.y, g.left_arm.y), (-7.0, -7.0));
        assert_eq!(g.right_arm.boxes[0].min, [-13.0, -2.5, -3.0]);
        assert_eq!(g.right_arm.boxes[0].max, [-9.0, 27.5, 3.0]);
        assert_eq!(g.left_arm.boxes[0].min, [9.0, -2.5, -3.0]);
        assert_eq!((g.right_leg.x, g.right_leg.y, g.left_leg.x, g.left_leg.y), (-4.0, 11.0, 5.0, 11.0));
        assert_eq!(g.right_leg.boxes[0].max, [2.5, 13.0, 2.0]);
        assert_eq!(g.right_leg.tex_w, 128.0);
        // the leg texture offsets: 37,0 and 60,0 -> the front face starts at u + 5
        assert_eq!(g.right_leg.boxes[0].quads[4].uv[1], [42.0 / 128.0, 5.0 / 128.0]);
        assert_eq!(g.left_leg.boxes[0].quads[4].uv[3], [(60.0 + 5.0 + 6.0) / 128.0, 5.0 / 128.0]);
    }

    /// The rotation helper is a triangle wave of period 13 (10 for the attack) between -1 and 1.
    #[test]
    fn iron_golem_arm_states() {
        assert!(near(golem_rotation(13.0 * 0.5, 13.0), -1.0 + 0.0) || near(golem_rotation(6.5, 13.0), -1.0));
        assert!(near(golem_rotation(0.0, 13.0), 1.0));
        let mut g = IronGolem::new();
        // walking at rest: both arms hang (speed 0)
        g.prepare(&Anim::default());
        assert_eq!((g.right_arm.rotation_x, g.left_arm.rotation_x), (0.0, 0.0));
        // attacking: both arms up, -2 + 1.5 * wave(ticks - tickDelta, 10)
        g.prepare(&Anim { golem: GolemAnim { attack_ticks: 10, looking_ticks: 0, partial: 0.5 }, ..Default::default() });
        assert!(near(g.right_arm.rotation_x, -2.0 + 1.5 * golem_rotation(9.5, 10.0)));
        assert_eq!(g.right_arm.rotation_x, g.left_arm.rotation_x);
        // holding the rose: the right arm raised by -0.8 + 0.025 * wave(ticks, 70), the left at 0
        g.prepare(&Anim { golem: GolemAnim { attack_ticks: 0, looking_ticks: 70, partial: 0.0 }, ..Default::default() });
        assert!(near(g.right_arm.rotation_x, -0.8 + 0.025 * golem_rotation(70.0, 70.0)));
        assert_eq!(g.left_arm.rotation_x, 0.0);
    }

    #[test]
    fn snow_golem_boxes() {
        let s = SnowGolem::new();
        // every box is 0.5 smaller on each side
        assert_eq!(s.head.boxes[0].quads[4].pos[0], [3.5, -7.5, -3.5]);
        assert_eq!((s.head.y, s.top.y, s.bottom.y, s.right_arm.y), (4.0, 13.0, 24.0, 6.0));
        assert_eq!(s.right_arm.boxes[0].max, [11.0, 2.0, 1.0]);
        assert_eq!(s.top.boxes[0].min, [-5.0, -10.0, -5.0]);
        assert_eq!(s.bottom.boxes[0].max, [6.0, 0.0, 6.0]);
        let mut s = s;
        s.setup(&Anim { yaw: 40.0, ..Default::default() });
        assert!(near(s.top.rotation_y, 40.0 / DEG * 0.25));
        assert_eq!((s.right_arm.rotation_z, s.left_arm.rotation_z), (1.0, -1.0));
        assert!(near(s.right_arm.x, cos(s.top.rotation_y) * 5.0) && near(s.left_arm.x, -cos(s.top.rotation_y) * 5.0));
    }

    /// The ghast: a 16 cube lifted 8, nine tentacles on a 3 x 3 grid at y 15 whose lengths come from `Random(1660)`.
    #[test]
    fn ghast_layout() {
        let g = Ghast::new();
        assert_eq!(g.body.y, 8.0);
        assert_eq!(g.body.boxes[0].min, [-8.0, -8.0, -8.0]);
        assert_eq!(g.tentacles[0].y, 15.0);
        // i = 0: x = ((0 - 0 + 0.25) / 2 * 2 - 1) * 5 = -3.75, z = -5; i = 4: x = (1 - 0.5 + 0.25) - 1 -> -1.25, z = 0
        assert_eq!((g.tentacles[0].x, g.tentacles[0].z), (-3.75, -5.0));
        assert_eq!((g.tentacles[4].x, g.tentacles[4].z), (-1.25, 0.0));
        assert_eq!((g.tentacles[8].x, g.tentacles[8].z), (6.25, 5.0));
        let r = JavaRandom::new(1660);
        for t in &g.tentacles {
            let len = r.next_int_bounded(7) + 8;
            assert_eq!(t.boxes[0].max, [1.0, len as f32, 1.0]);
            assert!((8..=14).contains(&len));
        }
        let mut g = g;
        g.setup(&Anim { bob: 0.0, ..Default::default() });
        assert!(near(g.tentacles[0].rotation_x, 0.4));
        assert!(near(g.tentacles[3].rotation_x, 0.2 * (3.0f32).sin() + 0.4));
    }

    /// The magma cube: eight 1-high slices (the third and fourth at other texture offsets) and a 4 cube core; the
    /// slices spread by the stretch.
    #[test]
    fn magma_cube_layout() {
        let mut m = MagmaCube::new();
        assert_eq!(m.slices[0].boxes[0].min, [-4.0, 16.0, -4.0]);
        assert_eq!(m.slices[7].boxes[0].min, [-4.0, 23.0, -4.0]);
        assert_eq!(m.slices[7].boxes[0].max, [4.0, 24.0, 4.0]);
        assert_eq!(m.body.boxes[0].min, [-2.0, 18.0, -2.0]);
        // slice 2 reads (24, 10), slice 3 (24, 19), the others (0, i): the top face starts at u + depth
        assert_eq!(m.slices[2].boxes[0].quads[2].uv[1], [(24.0 + 8.0) / 64.0, 10.0 / 32.0]);
        assert_eq!(m.slices[3].boxes[0].quads[2].uv[1], [(24.0 + 8.0) / 64.0, 19.0 / 32.0]);
        assert_eq!(m.slices[5].boxes[0].quads[2].uv[1], [8.0 / 64.0, 5.0 / 32.0]);
        m.prepare(&Anim { stretch: 1.0, ..Default::default() });
        assert!(near(m.slices[0].y, -4.0 * 1.7) && near(m.slices[4].y, 0.0) && near(m.slices[7].y, 3.0 * 1.7));
        // a negative stretch is clamped to 0
        m.prepare(&Anim { stretch: -0.5, ..Default::default() });
        assert!(m.slices.iter().all(|s| s.y == 0.0));
    }

    /// The blaze's rods: ring 0 (rods 0-3) at radius 9, y around -2; ring 1 at 7, y around 2; ring 2 at 5, y around 11.
    #[test]
    fn blaze_rods() {
        let mut b = Blaze::new();
        assert_eq!(b.rods[0].boxes[0].max, [2.0, 8.0, 2.0]);
        assert_eq!(b.head.boxes[0].min, [-4.0, -4.0, -4.0]);
        b.setup(&Anim { bob: 0.0, ..Default::default() });
        assert!(near(b.rods[0].x, 9.0) && near(b.rods[0].z, 0.0) && near(b.rods[0].y, -1.0));
        // the next rod of the ring is a quarter turn on
        assert!(near(b.rods[1].x, 0.0) && near(b.rods[1].z, 9.0));
        assert!(near(b.rods[4].x, cos(std::f32::consts::FRAC_PI_4) * 7.0) && near(b.rods[4].y, 2.0 + cos(2.0)));
        assert!(near(b.rods[8].x, cos(0.47123894) * 5.0) && near(b.rods[8].y, 11.0 + cos(8.0 * 1.5 * 0.5)));
        b.setup(&Anim { bob: 10.0, yaw: 20.0, pitch: -10.0, ..Default::default() });
        assert!(near(b.rods[0].x, cos(10.0 * PI * -0.1) * 9.0));
        assert!(near(b.head.rotation_y, 20.0 / DEG) && near(b.head.rotation_x, -10.0 / DEG));
    }
}
