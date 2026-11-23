//! The entity models of `client/render/model`: `ModelPart` / `Box` / `Polygon` / `Vertex` (the box UV layout, the
//! pivot, the rotation order Z Y X, the mirror) and the models themselves (`QuadrupedModel` and its pig / cow / sheep
//! subclasses, `ChickenModel`, `HumanoidModel` with the zombie / skeleton / enderman subclasses, `CreeperModel`,
//! `SpiderModel`, `SlimeModel`, `SquidModel`, `BatModel`) with their `setupAnimation`.
//!
//! The original compiles each part into a GL display list; here a part draws its quads in immediate mode (same
//! vertices, same normals, same matrix operations in the same order).

use mc_core::math_helper::{cos, sin};
use render_gl::gl;

use crate::entity_sink::mx;

/// `180.0F / (float)Math.PI`.
pub const DEG: f32 = 180.0f32 / std::f32::consts::PI;
const PI: f32 = std::f32::consts::PI;
const HALF_PI: f32 = (std::f64::consts::PI / 2.0) as f32;

/// `ModelBiped.setRotationAngles`, the `aimedBow` block (the skeleton's and the player's bow pose): both arms raised forward along the head's look, with the idle
/// sway on top. One function for the biped (`setup_base`) and the VOX guard's arms (`Villager::render_guard`, H3), so a guard aims exactly like a skeleton.
pub fn aimed_bow_arms(right: &mut Part, left: &mut Part, head_y: f32, head_x: f32, bob: f32) {
    let var15 = 0.0f32;
    let var16 = 0.0f32;
    right.rotation_z = 0.0;
    left.rotation_z = 0.0;
    right.rotation_y = -(0.1 - var15 * 0.6) + head_y;
    left.rotation_y = 0.1 - var15 * 0.6 + head_y + 0.4;
    right.rotation_x = -HALF_PI + head_x;
    left.rotation_x = -HALF_PI + head_x;
    right.rotation_x -= var15 * 1.2 - var16 * 0.4;
    left.rotation_x -= var15 * 1.2 - var16 * 0.4;
    right.rotation_z += cos(bob * 0.09) * 0.05 + 0.05;
    left.rotation_z -= cos(bob * 0.09) * 0.05 + 0.05;
    right.rotation_x += sin(bob * 0.067) * 0.05;
    left.rotation_x -= sin(bob * 0.067) * 0.05;
}

pub use mc_model::Part;

/// The display lists compiled so far, by part geometry and scale (`Part::geometry_key`); never deleted, like the parts' own lists. Bounded by
/// the distinct (model part, scale) pairs ever drawn. (GP-3 C8: one table for every thread: the worker threads of the entity pool find the
/// lists the frame's thread compiled; they never compile one.)
static SHARED_LISTS: std::sync::Mutex<Option<std::collections::HashMap<Vec<u32>, u32>>> = std::sync::Mutex::new(None);

fn shared_list(key: &[u32]) -> Option<u32> {
    SHARED_LISTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(key).copied())
}

fn shared_list_insert(key: Vec<u32>, id: u32) {
    SHARED_LISTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key, id);
}

thread_local! {
    /// The buffer `Part::geometry_key_into` builds its key in (slice VK-A: a vector per part per frame).
    static KEY_BUF: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The occlusion culling's dry mode (`occlusion`): while it is on, a part draws nothing and only leaves the GL state its lists would leave.
    static DRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the parts' geometry switched off: an entity or block entity that is hidden behind terrain still goes through every line of
/// its renderer (the model poses it keeps, the textures it loads, the GL state it sets, the shadow, the name tag, the lead), only the
/// model parts' draw calls are left out. What the part lists do to the GL state (the current normal and texture coordinate) is
/// done instead, so nothing that follows can tell.
pub fn with_dry<R>(f: impl FnOnce() -> R) -> R {
    // (SOD-17: with the Vulkan renderer and `vk_dry_entities_sink` the entity's GL calls are collected, and only the net change goes to the emulator)
    struct Close(bool);
    impl Drop for Close {
        fn drop(&mut self) {
            crate::vk_backend::dry_end();
            DRY.set(self.0);
        }
    }
    let _close = Close(DRY.replace(true));
    crate::vk_backend::dry_begin();
    f()
}

pub(crate) fn is_dry() -> bool {
    DRY.get()
}

/// What the client adds to the shared `mc_model::Part`: the display lists, the matrix calls and the draw (import it to call `render`).
pub trait PartDraw {
    fn call_list(&self, scale: f32);
    fn geometry_key_into(&self, scale_bits: u32, key: &mut Vec<u32>);
    fn draw_boxes(&self, scale: f32);
    fn leave_current_state(&self);
    fn render(&self, scale: f32);
    fn render_in(&self, scale: f32);
    fn render_force_transform(&self, scale: f32);
    fn transform(&self, scale: f32);
}

impl PartDraw for Part {
    /// `glCallList(list)` of the part's boxes, compiled on first use at this scale (`ModelPart.compile`). The list holds
    /// the same commands the immediate-mode draw issued, in the same order, so replaying it draws and leaves the
    /// current normal and texture coordinate exactly as they were (PERF.md, round 3: about 66 GL calls per box became 1).
    fn call_list(&self, scale: f32) {
        if self.boxes.is_empty() {
            return;
        }
        let bits = scale.to_bits();
        let kind = crate::entity_sink::kind();
        let found = self.lists.borrow().iter().find(|e| e.0 == bits && e.1 == kind).map(|e| e.2);
        let id = match found {
            Some(id) => id,
            None => {
                // A part built afresh every frame (the block entity renderers, the chest item, the cape) has no lists
                // yet: the list of a part with exactly the same boxes at the same scale holds the same commands, so it
                // is reused instead of compiling (and leaking) a new list per part per frame. Vanilla keeps one model
                // per renderer and compiles each part once.
                // (the key is built in a kept buffer and looked up as a slice; only a part seen for the first time keeps a copy)
                let mut key = KEY_BUF.with(|k| std::mem::take(&mut *k.borrow_mut()));
                self.geometry_key_into(bits, &mut key);
                key.push(kind);
                let shared = shared_list(key.as_slice());
                let id = match shared {
                    Some(id) => {
                        // (each of these was a new list compiled, and never deleted, before)
                        crate::frame_log::count("#lists_shared", 1);
                        id
                    }
                    None => {
                        // (N1: the sink compiles the part - a GL display list, or a mesh for the Vulkan renderer's instanced draw)
                        let id = crate::entity_sink::sink().compile(self, scale);
                        crate::frame_log::count("#lists", 1);
                        shared_list_insert(key.clone(), id);
                        id
                    }
                };
                KEY_BUF.with(|k| *k.borrow_mut() = key);
                self.lists.borrow_mut().push((bits, kind, id));
                id
            }
        };
        crate::entity_sink::sink().draw(id);
    }

    /// Everything `draw_boxes(scale)` reads, as bits: two parts with equal keys compile to equal lists.
    fn geometry_key_into(&self, scale_bits: u32, key: &mut Vec<u32>) {
        key.clear();
        key.reserve(1 + self.boxes.len() * 6 * 23);
        key.push(scale_bits);
        for b in &self.boxes {
            for q in &b.quads {
                key.extend(q.pos.iter().flatten().map(|f| f.to_bits()));
                key.extend(q.uv.iter().flatten().map(|f| f.to_bits()));
                key.extend(q.normal.iter().map(|f| f.to_bits()));
            }
        }
    }

    /// The boxes' quads in immediate mode.
    fn draw_boxes(&self, scale: f32) {
        for b in &self.boxes {
            for q in &b.quads {
                unsafe {
                    gl::Begin(gl::QUADS);
                    // the original compiles the part into a display list through the Tesselator, which packs the
                    // normal into bytes (`(byte) (x * 127.0F)`): the same quantised normal here
                    gl::Normal3b((q.normal[0] * 127.0f32) as i8 as gl::types::GLbyte, (q.normal[1] * 127.0f32) as i8 as gl::types::GLbyte, (q.normal[2] * 127.0f32) as i8 as gl::types::GLbyte);
                    for k in 0..4 {
                        gl::TexCoord2f(q.uv[k][0], q.uv[k][1]);
                        gl::Vertex3f(q.pos[k][0] * scale, q.pos[k][1] * scale, q.pos[k][2] * scale);
                    }
                    gl::End();
                }
            }
        }
    }

    /// What `call_list` leaves in the GL state besides the pixels: the normal (as the list's last quad sets it, in bytes) and the texture
    /// coordinate of the last vertex.
    fn leave_current_state(&self) {
        if let Some(q) = self.boxes.last().and_then(|b| b.quads.last()) {
            unsafe {
                gl::Normal3b((q.normal[0] * 127.0f32) as i8 as gl::types::GLbyte, (q.normal[1] * 127.0f32) as i8 as gl::types::GLbyte, (q.normal[2] * 127.0f32) as i8 as gl::types::GLbyte);
                gl::TexCoord2f(q.uv[3][0], q.uv[3][1]);
            }
        }
    }

    /// `ModelPart.render(scale)`.
    fn render(&self, scale: f32) {
        if !self.visible {
            return;
        }
        if is_dry() {
            // (the matrices come back as they were, the lists are not called: the part and then its children in the order they would draw)
            self.leave_current_state();
            for c in &self.children {
                c.render(scale);
            }
            return;
        }
        // (N1b: the matrix calls of the part and its children are the sink's, from one read of the modelview)
        let _region = mx::region();
        self.render_in(scale);
    }

    /// `ModelPart.render` below the region `render` opened (the children are drawn by this too).
    fn render_in(&self, scale: f32) {
        if !self.visible {
            return;
        }
        let [tx, ty, tz] = self.translate;
        let translated = tx != 0.0 || ty != 0.0 || tz != 0.0;
        // (a zero translation is the identity: the original always issues it)
        if translated {
            mx::translate(tx, ty, tz);
        }
        if self.rotation_x != 0.0 || self.rotation_y != 0.0 || self.rotation_z != 0.0 {
            mx::push();
            mx::translate(self.x * scale, self.y * scale, self.z * scale);
            if self.rotation_z != 0.0 {
                mx::rotate(self.rotation_z * DEG, 0.0, 0.0, 1.0);
            }
            if self.rotation_y != 0.0 {
                mx::rotate(self.rotation_y * DEG, 0.0, 1.0, 0.0);
            }
            if self.rotation_x != 0.0 {
                mx::rotate(self.rotation_x * DEG, 1.0, 0.0, 0.0);
            }
            self.call_list(scale);
            for c in &self.children {
                c.render_in(scale);
            }
            mx::pop();
        } else if self.x == 0.0 && self.y == 0.0 && self.z == 0.0 {
            self.call_list(scale);
            for c in &self.children {
                c.render_in(scale);
            }
        } else {
            mx::translate(self.x * scale, self.y * scale, self.z * scale);
            self.call_list(scale);
            for c in &self.children {
                c.render_in(scale);
            }
            mx::translate(-self.x * scale, -self.y * scale, -self.z * scale);
        }
        if translated {
            mx::translate(-tx, -ty, -tz);
        }
    }

    /// `ModelPart.renderForceTransform(scale)`: always pushes, translates and rotates (Y, X, Z - not the order of
    /// `render`), no children.
    fn render_force_transform(&self, scale: f32) {
        if !self.visible {
            return;
        }
        if is_dry() {
            self.leave_current_state();
            return;
        }
        let _region = mx::region();
        mx::push();
        mx::translate(self.x * scale, self.y * scale, self.z * scale);
        if self.rotation_y != 0.0 {
            mx::rotate(self.rotation_y * DEG, 0.0, 1.0, 0.0);
        }
        if self.rotation_x != 0.0 {
            mx::rotate(self.rotation_x * DEG, 1.0, 0.0, 0.0);
        }
        if self.rotation_z != 0.0 {
            mx::rotate(self.rotation_z * DEG, 0.0, 0.0, 1.0);
        }
        self.call_list(scale);
        mx::pop();
    }

    /// `ModelPart.transform(scale)`: only the pivot and rotation (held items, helmets).
    fn transform(&self, scale: f32) {
        if !self.visible {
            return;
        }
        unsafe {
            if self.rotation_x != 0.0 || self.rotation_y != 0.0 || self.rotation_z != 0.0 {
                gl::Translatef(self.x * scale, self.y * scale, self.z * scale);
                if self.rotation_z != 0.0 {
                    gl::Rotatef(self.rotation_z * DEG, 0.0, 0.0, 1.0);
                }
                if self.rotation_y != 0.0 {
                    gl::Rotatef(self.rotation_y * DEG, 0.0, 1.0, 0.0);
                }
                if self.rotation_x != 0.0 {
                    gl::Rotatef(self.rotation_x * DEG, 1.0, 0.0, 0.0);
                }
            } else if self.x != 0.0 || self.y != 0.0 || self.z != 0.0 {
                gl::Translatef(self.x * scale, self.y * scale, self.z * scale);
            }
        }
    }
}

/// What `LivingEntityRenderer.render` hands to `Model.prepare` / `render`, and the renderer-set model fields.
#[derive(Clone, Debug, Default)]
pub struct Anim {
    /// `walkAnimationProgress`, `walkAnimationSpeed`, `bob`, head yaw relative to the body, pitch.
    pub walk: f32,
    pub speed: f32,
    pub bob: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub attack: f32,
    pub baby: bool,
    pub riding: bool,
    /// `Entity.isInvisible()`: the model is posed but not drawn, a few layers change their state.
    pub invisible: bool,
    pub sneaking: bool,
    pub item_right: i32,
    pub aiming_bow: bool,
    /// Sheep: `getNeckAngle`, `getHeadAngle`.
    pub sheep_neck: f32,
    pub sheep_head: f32,
    pub roosting: bool,
    /// Enderman: `carryingBlock`, `angry`.
    pub carrying: bool,
    pub angry: bool,
    /// Wolf / horse state for `WolfModel.prepare` / `HorseModel.prepare` (D149).
    pub wolf: crate::animal_models::WolfAnim,
    pub horse: crate::animal_models::HorseAnim,
    /// Iron golem state for `IronGolemModel.prepare` and the slime / magma cube's interpolated `stretch` (D159).
    pub golem: crate::mob_models::GolemAnim,
    pub stretch: f32,
    /// The wither's side heads: `(getHeadYaw(i) - bodyYaw, getHeadPitch(i))` for the two.
    pub wither_heads: [(f32, f32); 2],
    /// `Entity.ticks` and `Entity.networkId` (the witch's nose wobbles with them).
    pub entity_ticks: i32,
    pub network_id: i32,
    /// `Entity.isSprinting()` and `TameableEntity.isSitting()` (the ocelot's poses; `sneaking` is above).
    pub sprinting: bool,
    pub sitting: bool,
    /// RAGDOLL (not vanilla): a limp player's pose; the humanoid's parts are placed by it instead of the animation (None: vanilla).
    pub limp: Option<crate::ragdoll::pose::LimpPose>,
    /// VOX (playtest 0.7.19 P19-V6): a guard's armour layers wear the villager legs' pose (`guard_leg_swing`, the pivots of `defs::villager`) and the activity
    /// pose's drop / head pitch / sitting legs, so they follow the guard's own limbs every frame (None: the plain biped).
    pub guard: Option<GuardPose>,
}

/// The part of `vox_show::VoxPose` the armour layers of a guard need (the arms keep the biped pose, which the guard's separate arms share).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GuardPose {
    pub drop: f32,
    pub head_x: f32,
    pub legs_x: Option<f32>,
}

/// `VillagerModel.setupAnimation`'s legs: half the biped's swing (`cos(walk * 0.6662 [+ PI]) * 1.4 * speed * 0.5`). One function for the villager model and the
/// guard armour, so they cannot drift apart.
pub fn guard_leg_swing(walk: f32, speed: f32) -> (f32, f32) {
    (cos(walk * 0.6662) * 1.4 * speed * 0.5, cos(walk * 0.6662 + PI) * 1.4 * speed * 0.5)
}

/// The pivot of the villager's legs (`defs::villager`: x = -2 / 2, y = 12, z = 0), not the biped's (-1.9 / 1.9, z 0.1).
pub const GUARD_LEG_X: f32 = 2.0;

// ---------------------------------------------------------------------------------------------------------------
// QuadrupedModel

pub struct Quadruped {
    pub head: Part,
    pub body: Part,
    pub back_right: Part,
    pub back_left: Part,
    pub front_right: Part,
    pub front_left: Part,
    pub baby_head_height_offset: f32,
    pub baby_head_offset: f32,
    sheep: bool,
}

const TEX64X32: (i32, i32) = (64, 32);

impl Quadruped {
    /// The parts (head, body, back right, back left, front right, front left) of one of `mc_model::defs`' quadrupeds.
    fn from_parts([head, body, back_right, back_left, front_right, front_left]: [Part; 6], sheep: bool) -> Self {
        Self { head, body, back_right, back_left, front_right, front_left, baby_head_height_offset: 8.0, baby_head_offset: 4.0, sheep }
    }

    /// `PigModel(reduction)`.
    pub fn pig(r: f32) -> Self {
        let mut m = Self::from_parts(mc_model::defs::pig(r), false);
        m.baby_head_height_offset = 4.0;
        m
    }

    /// `CowModel()`.
    pub fn cow() -> Self {
        let mut m = Self::from_parts(mc_model::defs::cow(), false);
        m.baby_head_offset += 2.0;
        m
    }

    /// `SheepModel()`.
    pub fn sheep() -> Self {
        Self::from_parts(mc_model::defs::sheep(), true)
    }

    /// `SheepFurModel()`.
    pub fn sheep_fur() -> Self {
        Self::from_parts(mc_model::defs::sheep_fur(), true)
    }

    /// `QuadrupedModel.setupAnimation` (and the sheep's `prepare`).
    pub fn setup(&mut self, a: &Anim) {
        if self.sheep {
            self.head.y = 6.0 + a.sheep_neck * 9.0;
        }
        self.head.rotation_x = a.pitch / DEG;
        self.head.rotation_y = a.yaw / DEG;
        self.body.rotation_x = HALF_PI;
        self.back_right.rotation_x = cos(a.walk * 0.6662) * 1.4 * a.speed;
        self.back_left.rotation_x = cos(a.walk * 0.6662 + PI) * 1.4 * a.speed;
        self.front_right.rotation_x = cos(a.walk * 0.6662 + PI) * 1.4 * a.speed;
        self.front_left.rotation_x = cos(a.walk * 0.6662) * 1.4 * a.speed;
        if self.sheep {
            self.head.rotation_x = a.sheep_head;
        }
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        if a.baby {
            let s = 2.0f32;
            mx::push();
            mx::translate(0.0, self.baby_head_height_offset * scale, self.baby_head_offset * scale);
            self.head.render(scale);
            mx::pop();
            mx::push();
            mx::scale(1.0 / s, 1.0 / s, 1.0 / s);
            mx::translate(0.0, 24.0 * scale, 0.0);
            self.body.render(scale);
            self.back_right.render(scale);
            self.back_left.render(scale);
            self.front_right.render(scale);
            self.front_left.render(scale);
            mx::pop();
        } else {
            self.head.render(scale);
            self.body.render(scale);
            self.back_right.render(scale);
            self.back_left.render(scale);
            self.front_right.render(scale);
            self.front_left.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ChickenModel

pub struct Chicken {
    pub head: Part,
    pub body: Part,
    pub right_leg: Part,
    pub left_leg: Part,
    pub right_wing: Part,
    pub left_wing: Part,
    pub beak: Part,
    pub waddle: Part,
}

impl Chicken {
    pub fn new() -> Self {
        let [head, body, right_leg, left_leg, right_wing, left_wing, beak, waddle] = mc_model::defs::chicken();
        Self { head, body, right_leg, left_leg, right_wing, left_wing, beak, waddle }
    }

    pub fn setup(&mut self, a: &Anim) {
        self.head.rotation_x = a.pitch / DEG;
        self.head.rotation_y = a.yaw / DEG;
        self.beak.rotation_x = self.head.rotation_x;
        self.beak.rotation_y = self.head.rotation_y;
        self.waddle.rotation_x = self.head.rotation_x;
        self.waddle.rotation_y = self.head.rotation_y;
        self.body.rotation_x = HALF_PI;
        self.right_leg.rotation_x = cos(a.walk * 0.6662) * 1.4 * a.speed;
        self.left_leg.rotation_x = cos(a.walk * 0.6662 + PI) * 1.4 * a.speed;
        self.right_wing.rotation_z = a.bob;
        self.left_wing.rotation_z = -a.bob;
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        if a.baby {
            let s = 2.0f32;
            mx::push();
            mx::translate(0.0, 5.0 * scale, 2.0 * scale);
            self.head.render(scale);
            self.beak.render(scale);
            self.waddle.render(scale);
            mx::pop();
            mx::push();
            mx::scale(1.0 / s, 1.0 / s, 1.0 / s);
            mx::translate(0.0, 24.0 * scale, 0.0);
            self.body.render(scale);
            self.right_leg.render(scale);
            self.left_leg.render(scale);
            self.right_wing.render(scale);
            self.left_wing.render(scale);
            mx::pop();
        } else {
            self.head.render(scale);
            self.beak.render(scale);
            self.waddle.render(scale);
            self.body.render(scale);
            self.right_leg.render(scale);
            self.left_leg.render(scale);
            self.right_wing.render(scale);
            self.left_wing.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// HumanoidModel and its zombie / skeleton / enderman subclasses

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HumanoidKind {
    Biped,
    Zombie,
    Skeleton,
    Enderman,
}

pub struct Humanoid {
    pub kind: HumanoidKind,
    pub head: Part,
    pub hat: Part,
    pub body: Part,
    pub right_arm: Part,
    pub left_arm: Part,
    pub right_leg: Part,
    pub left_leg: Part,
    /// RAGDOLL: the parts' pivots as built (head, hat, body, arms, legs), restored once a limp pose stops overriding them.
    rest: [[f32; 3]; 7],
    limp_applied: bool,
}

impl Humanoid {
    /// `HumanoidModel(reduction, pivotPoint, textureWidth, textureHeight)`.
    pub fn base(kind: HumanoidKind, r: f32, pivot: f32, tw: i32, th: i32) -> Self {
        Self::from_parts(kind, mc_model::defs::humanoid(r, pivot, tw, th))
    }

    /// The parts (head, hat, body, right arm, left arm, right leg, left leg) of one of `mc_model::defs`' humanoids.
    fn from_parts(kind: HumanoidKind, [head, hat, body, right_arm, left_arm, right_leg, left_leg]: [Part; 7]) -> Self {
        let rest = [&head, &hat, &body, &right_arm, &left_arm, &right_leg, &left_leg].map(|p| [p.x, p.y, p.z]);
        Self { kind, head, hat, body, right_arm, left_arm, right_leg, left_leg, rest, limp_applied: false }
    }

    /// `HumanoidModel(reduction)` (the player; the armor models).
    pub fn biped(r: f32) -> Self {
        Self::base(HumanoidKind::Biped, r, 0.0, 64, 32)
    }

    /// `ZombieModel()`.
    pub fn zombie() -> Self {
        Self::base(HumanoidKind::Zombie, 0.0, 0.0, 64, 64)
    }

    /// `ZombieModel(reduction, true)`: the zombie's armour models (a 64 x 32 sheet, the zombie arms).
    pub fn zombie_armor(r: f32) -> Self {
        Self::base(HumanoidKind::Zombie, r, 0.0, 64, 32)
    }

    /// `SkeletonModel(f)`.
    pub fn skeleton() -> Self {
        Self::from_parts(HumanoidKind::Skeleton, mc_model::defs::skeleton())
    }

    /// `EndermanModel()`.
    pub fn enderman() -> Self {
        Self::from_parts(HumanoidKind::Enderman, mc_model::defs::enderman())
    }

    /// `HumanoidModel.setupAnimation`.
    fn setup_base(&mut self, a: &Anim) {
        let (walk, speed, bob) = (a.walk, a.speed, a.bob);
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        self.hat.rotation_y = self.head.rotation_y;
        self.hat.rotation_x = self.head.rotation_x;
        self.right_arm.rotation_x = cos(walk * 0.6662 + PI) * 2.0 * speed * 0.5;
        self.left_arm.rotation_x = cos(walk * 0.6662) * 2.0 * speed * 0.5;
        self.right_arm.rotation_z = 0.0;
        self.left_arm.rotation_z = 0.0;
        self.right_leg.rotation_x = cos(walk * 0.6662) * 1.4 * speed;
        self.left_leg.rotation_x = cos(walk * 0.6662 + PI) * 1.4 * speed;
        self.right_leg.rotation_y = 0.0;
        self.left_leg.rotation_y = 0.0;
        if a.riding {
            self.right_arm.rotation_x += (-std::f64::consts::PI / 5.0) as f32;
            self.left_arm.rotation_x += (-std::f64::consts::PI / 5.0) as f32;
            self.right_leg.rotation_x = (-std::f64::consts::PI * 2.0 / 5.0) as f32;
            self.left_leg.rotation_x = (-std::f64::consts::PI * 2.0 / 5.0) as f32;
            self.right_leg.rotation_y = (std::f64::consts::PI / 10.0) as f32;
            self.left_leg.rotation_y = (-std::f64::consts::PI / 10.0) as f32;
        }
        // itemInLeftHand is never set
        if a.item_right != 0 {
            self.right_arm.rotation_x = self.right_arm.rotation_x * 0.5 - (std::f64::consts::PI / 10.0) as f32 * a.item_right as f32;
        }
        self.right_arm.rotation_y = 0.0;
        self.left_arm.rotation_y = 0.0;
        if a.attack > -9990.0 {
            let mut p = a.attack;
            self.body.rotation_y = sin(p.sqrt() * PI * 2.0) * 0.2;
            self.right_arm.z = sin(self.body.rotation_y) * 5.0;
            self.right_arm.x = -cos(self.body.rotation_y) * 5.0;
            self.left_arm.z = -sin(self.body.rotation_y) * 5.0;
            self.left_arm.x = cos(self.body.rotation_y) * 5.0;
            self.right_arm.rotation_y += self.body.rotation_y;
            self.left_arm.rotation_y += self.body.rotation_y;
            self.left_arm.rotation_x += self.body.rotation_y;
            p = 1.0 - a.attack;
            p *= p;
            p *= p;
            p = 1.0 - p;
            let var9 = sin(p * PI);
            let var10 = sin(a.attack * PI) * -(self.head.rotation_x - 0.7) * 0.75;
            self.right_arm.rotation_x = (self.right_arm.rotation_x as f64 - (var9 as f64 * 1.2 + var10 as f64)) as f32;
            self.right_arm.rotation_y += self.body.rotation_y * 2.0;
            self.right_arm.rotation_z = sin(a.attack * PI) * -0.4;
        }
        if a.sneaking {
            self.body.rotation_x = 0.5;
            self.right_arm.rotation_x += 0.4;
            self.left_arm.rotation_x += 0.4;
            self.right_leg.z = 4.0;
            self.left_leg.z = 4.0;
            self.right_leg.y = 9.0;
            self.left_leg.y = 9.0;
            self.head.y = 1.0;
            self.hat.y = 1.0;
        } else {
            self.body.rotation_x = 0.0;
            self.right_leg.z = 0.1;
            self.left_leg.z = 0.1;
            self.right_leg.y = 12.0;
            self.left_leg.y = 12.0;
            self.head.y = 0.0;
            self.hat.y = 0.0;
        }
        self.right_arm.rotation_z += cos(bob * 0.09) * 0.05 + 0.05;
        self.left_arm.rotation_z -= cos(bob * 0.09) * 0.05 + 0.05;
        self.right_arm.rotation_x += sin(bob * 0.067) * 0.05;
        self.left_arm.rotation_x -= sin(bob * 0.067) * 0.05;
        if a.aiming_bow {
            aimed_bow_arms(&mut self.right_arm, &mut self.left_arm, self.head.rotation_y, self.head.rotation_x, bob);
        }
    }

    /// `ZombieModel.setupAnimation` (after the base).
    fn setup_zombie(&mut self, a: &Anim) {
        let var8 = sin(a.attack * PI);
        let var9 = sin((1.0 - (1.0 - a.attack) * (1.0 - a.attack)) * PI);
        self.right_arm.rotation_z = 0.0;
        self.left_arm.rotation_z = 0.0;
        self.right_arm.rotation_y = -(0.1 - var8 * 0.6);
        self.left_arm.rotation_y = 0.1 - var8 * 0.6;
        self.right_arm.rotation_x = -HALF_PI;
        self.left_arm.rotation_x = -HALF_PI;
        self.right_arm.rotation_x -= var8 * 1.2 - var9 * 0.4;
        self.left_arm.rotation_x -= var8 * 1.2 - var9 * 0.4;
        self.right_arm.rotation_z += cos(a.bob * 0.09) * 0.05 + 0.05;
        self.left_arm.rotation_z -= cos(a.bob * 0.09) * 0.05 + 0.05;
        self.right_arm.rotation_x += sin(a.bob * 0.067) * 0.05;
        self.left_arm.rotation_x -= sin(a.bob * 0.067) * 0.05;
    }

    /// `EndermanModel.setupAnimation` (after the base).
    fn setup_enderman(&mut self, a: &Anim) {
        self.head.visible = true;
        let var8 = -14.0f32;
        self.body.rotation_x = 0.0;
        self.body.y = var8;
        self.body.z = -0.0;
        self.right_leg.rotation_x -= 0.0;
        self.left_leg.rotation_x -= 0.0;
        self.right_arm.rotation_x = (self.right_arm.rotation_x as f64 * 0.5) as f32;
        self.left_arm.rotation_x = (self.left_arm.rotation_x as f64 * 0.5) as f32;
        self.right_leg.rotation_x = (self.right_leg.rotation_x as f64 * 0.5) as f32;
        self.left_leg.rotation_x = (self.left_leg.rotation_x as f64 * 0.5) as f32;
        let var9 = 0.4f32;
        for p in [&mut self.right_arm, &mut self.left_arm, &mut self.right_leg, &mut self.left_leg] {
            if p.rotation_x > var9 {
                p.rotation_x = var9;
            }
            if p.rotation_x < -var9 {
                p.rotation_x = -var9;
            }
        }
        if a.carrying {
            self.right_arm.rotation_x = -0.5;
            self.left_arm.rotation_x = -0.5;
            self.right_arm.rotation_z = 0.05;
            self.left_arm.rotation_z = -0.05;
        }
        self.right_arm.z = 0.0;
        self.left_arm.z = 0.0;
        self.right_leg.z = 0.0;
        self.left_leg.z = 0.0;
        self.right_leg.y = 9.0 + var8;
        self.left_leg.y = 9.0 + var8;
        self.head.z = -0.0;
        self.head.y = var8 + 1.0;
        self.hat.x = self.head.x;
        self.hat.y = self.head.y;
        self.hat.z = self.head.z;
        self.hat.rotation_x = self.head.rotation_x;
        self.hat.rotation_y = self.head.rotation_y;
        self.hat.rotation_z = self.head.rotation_z;
        if a.angry {
            self.head.y -= 5.0;
        }
    }

    /// `PlayerRenderer.renderRightArm`'s model part: `setupAnimation(0, 0, 0, 0, 0, 0.0625)` with `attackAnimationProgress` 0, then the
    /// right arm alone at scale 0.0625 (the arms of the hand holding a map).
    pub fn render_right_arm(&mut self) {
        let a = Anim { attack: 0.0, ..Anim::default() };
        self.setup(&a);
        self.right_arm.render(0.0625);
    }

    pub fn setup(&mut self, a: &Anim) {
        // (RAGDOLL: the pivots a limp pose moved are back before the animation sets the pose again)
        if self.limp_applied {
            self.limp_applied = false;
            let rest = self.rest;
            for (p, r) in self.parts_mut().into_iter().zip(rest) {
                (p.x, p.y, p.z) = (r[0], r[1], r[2]);
                // (the animation sets x and y of every part's angles and z of the arms only: the limp z goes too)
                (p.rotation_x, p.rotation_y, p.rotation_z) = (0.0, 0.0, 0.0);
            }
        }
        self.setup_base(a);
        match self.kind {
            HumanoidKind::Biped => {}
            HumanoidKind::Zombie | HumanoidKind::Skeleton => self.setup_zombie(a),
            HumanoidKind::Enderman => self.setup_enderman(a),
        }
        if let Some(g) = &a.guard {
            self.apply_guard_pose(g, a);
        }
        if let Some(limp) = &a.limp {
            self.apply_limp(limp);
        }
    }

    /// VOX: a guard's armour follows the guard's limbs: the villager's leg swing and pivots, the activity pose (every part sinks by `drop`, the head nods, the
    /// legs sit) exactly as `Villager::render_guard` does for the guard's own parts.
    fn apply_guard_pose(&mut self, g: &GuardPose, a: &Anim) {
        let rest = self.rest;
        let (r, l) = guard_leg_swing(a.walk, a.speed);
        self.right_leg.rotation_x = r;
        self.left_leg.rotation_x = l;
        self.right_leg.rotation_y = 0.0;
        self.left_leg.rotation_y = 0.0;
        (self.right_leg.x, self.right_leg.z) = (-GUARD_LEG_X, 0.0);
        (self.left_leg.x, self.left_leg.z) = (GUARD_LEG_X, 0.0);
        self.head.rotation_x += g.head_x;
        self.hat.rotation_x += g.head_x;
        if let Some(x) = g.legs_x {
            self.right_leg.rotation_x = x;
            self.left_leg.rotation_x = x;
            self.right_leg.rotation_y = 0.2;
            self.left_leg.rotation_y = -0.2;
        }
        for (p, r) in self.parts_mut().into_iter().zip(rest) {
            p.y = r[1] + g.drop;
        }
    }

    fn parts_mut(&mut self) -> [&mut Part; 7] {
        [&mut self.head, &mut self.hat, &mut self.body, &mut self.right_arm, &mut self.left_arm, &mut self.right_leg, &mut self.left_leg]
    }

    /// RAGDOLL: overwrites every part's pivot and angles with the limp pose (blended with the animation's while getting up).
    fn apply_limp(&mut self, limp: &crate::ragdoll::pose::LimpPose) {
        let animated = crate::ragdoll::poses_of(self);
        let poses = limp.apply(&animated);
        for (p, pose) in self.parts_mut().into_iter().zip(poses) {
            (p.x, p.y, p.z) = (pose.pivot[0], pose.pivot[1], pose.pivot[2]);
            (p.rotation_x, p.rotation_y, p.rotation_z) = (pose.rot[0], pose.rot[1], pose.rot[2]);
        }
        self.limp_applied = true;
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.setup(a);
        if a.baby {
            let s = 2.0f32;
            mx::push();
            mx::scale(1.5 / s, 1.5 / s, 1.5 / s);
            mx::translate(0.0, 16.0 * scale, 0.0);
            self.head.render(scale);
            mx::pop();
            mx::push();
            mx::scale(1.0 / s, 1.0 / s, 1.0 / s);
            mx::translate(0.0, 24.0 * scale, 0.0);
            self.body.render(scale);
            self.right_arm.render(scale);
            self.left_arm.render(scale);
            self.right_leg.render(scale);
            self.left_leg.render(scale);
            self.hat.render(scale);
            mx::pop();
        } else {
            self.head.render(scale);
            self.body.render(scale);
            self.right_arm.render(scale);
            self.left_arm.render(scale);
            self.right_leg.render(scale);
            self.left_leg.render(scale);
            self.hat.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// CreeperModel

#[allow(dead_code)] // the hat is built but never rendered, as in CreeperModel
pub struct Creeper {
    pub head: Part,
    pub hat: Part,
    pub body: Part,
    pub right_back: Part,
    pub left_back: Part,
    pub right_front: Part,
    pub left_front: Part,
}

impl Creeper {
    pub fn new(r: f32) -> Self {
        let [head, hat, body, right_back, left_back, right_front, left_front] = mc_model::defs::creeper(r);
        Self { head, hat, body, right_back, left_back, right_front, left_front }
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        self.right_back.rotation_x = cos(a.walk * 0.6662) * 1.4 * a.speed;
        self.left_back.rotation_x = cos(a.walk * 0.6662 + PI) * 1.4 * a.speed;
        self.right_front.rotation_x = cos(a.walk * 0.6662 + PI) * 1.4 * a.speed;
        self.left_front.rotation_x = cos(a.walk * 0.6662) * 1.4 * a.speed;
        self.head.render(scale);
        self.body.render(scale);
        self.right_back.render(scale);
        self.left_back.render(scale);
        self.right_front.render(scale);
        self.left_front.render(scale);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// SpiderModel

pub struct Spider {
    pub head: Part,
    pub neck: Part,
    pub body: Part,
    /// back right, back left, back middle right, back middle left, front middle right, front middle left, front
    /// right, front left.
    pub legs: [Part; 8],
}

impl Spider {
    pub fn new() -> Self {
        let (head, neck, body, legs) = mc_model::defs::spider();
        Self { head, neck, body, legs }
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.head.rotation_y = a.yaw / DEG;
        self.head.rotation_x = a.pitch / DEG;
        let var8 = (std::f64::consts::PI / 4.0) as f32;
        let z = [-var8, var8, -var8 * 0.74, var8 * 0.74, -var8 * 0.74, var8 * 0.74, -var8, var8];
        for (l, z) in self.legs.iter_mut().zip(z) {
            l.rotation_z = z;
        }
        let var9 = -0.0f32;
        let var10 = (std::f64::consts::PI / 8.0) as f32;
        let y = [
            var10 * 2.0 + var9,
            -var10 * 2.0 - var9,
            var10 * 1.0 + var9,
            -var10 * 1.0 - var9,
            -var10 * 1.0 + var9,
            var10 * 1.0 - var9,
            -var10 * 2.0 + var9,
            var10 * 2.0 - var9,
        ];
        for (l, y) in self.legs.iter_mut().zip(y) {
            l.rotation_y = y;
        }
        let (w, s) = (a.walk, a.speed);
        let var11 = -(cos(w * 0.6662 * 2.0 + 0.0) * 0.4) * s;
        let var12 = -(cos(w * 0.6662 * 2.0 + PI) * 0.4) * s;
        let var13 = -(cos(w * 0.6662 * 2.0 + HALF_PI) * 0.4) * s;
        let var14 = -(cos(w * 0.6662 * 2.0 + (std::f64::consts::PI * 3.0 / 2.0) as f32) * 0.4) * s;
        let var15 = (sin(w * 0.6662 + 0.0) * 0.4).abs() * s;
        let var16 = (sin(w * 0.6662 + PI) * 0.4).abs() * s;
        let var17 = (sin(w * 0.6662 + HALF_PI) * 0.4).abs() * s;
        let var18 = (sin(w * 0.6662 + (std::f64::consts::PI * 3.0 / 2.0) as f32) * 0.4).abs() * s;
        let ys = [var11, var12, var13, var14];
        let zs = [var15, var16, var17, var18];
        for k in 0..4 {
            self.legs[k * 2].rotation_y += ys[k];
            self.legs[k * 2 + 1].rotation_y += -ys[k];
            self.legs[k * 2].rotation_z += zs[k];
            self.legs[k * 2 + 1].rotation_z += -zs[k];
        }
        self.head.render(scale);
        self.neck.render(scale);
        self.body.render(scale);
        for l in &self.legs {
            l.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// SlimeModel

pub struct Slime {
    pub body: Part,
    pub eyes: Option<(Part, Part, Part)>,
}

impl Slime {
    pub fn new(v: i32) -> Self {
        let (body, eyes) = mc_model::defs::slime(v);
        Self { body, eyes }
    }

    pub fn render(&mut self, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.body.render(scale);
        if let Some((a, b, c)) = &self.eyes {
            a.render(scale);
            b.render(scale);
            c.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// SquidModel

pub struct Squid {
    pub body: Part,
    pub tentacles: [Part; 8],
}

impl Squid {
    pub fn new() -> Self {
        let v = -16;
        let mut body = Part::new(TEX64X32, 0, 0);
        body.add_box(-6.0, -8.0, -6.0, 12, 16, 12, 0.0);
        body.y += (24 + v) as f32;
        let tentacles = std::array::from_fn(|i| {
            let mut t = Part::new(TEX64X32, 48, 0);
            let mut a = i as f64 * std::f64::consts::PI * 2.0 / 8.0;
            let x = (a.cos() as f32) * 5.0;
            let z = (a.sin() as f32) * 5.0;
            t.add_box(-1.0, 0.0, -1.0, 2, 18, 2, 0.0);
            t.x = x;
            t.z = z;
            t.y = (31 + v) as f32;
            a = i as f64 * std::f64::consts::PI * -2.0 / 8.0 + std::f64::consts::PI / 2.0;
            t.rotation_y = a as f32;
            t
        });
        Self { body, tentacles }
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        for t in self.tentacles.iter_mut() {
            t.rotation_x = a.bob;
        }
        self.body.render(scale);
        for t in &self.tentacles {
            t.render(scale);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// BatModel

pub struct Bat {
    head: Part,
    /// The body; its children are the right wing (with its tip as a child) and the left wing.
    body: Part,
}

impl Bat {
    pub fn new() -> Self {
        let t = (64, 64);
        let mut head = Part::new(t, 0, 0);
        head.add_box(-3.0, -3.0, -3.0, 6, 6, 6, 0.0);
        let mut ear1 = Part::new(t, 24, 0);
        ear1.add_box(-4.0, -6.0, -2.0, 3, 4, 1, 0.0);
        head.children.push(ear1);
        let mut ear2 = Part::new(t, 24, 0);
        ear2.flipped = true;
        ear2.add_box(1.0, -6.0, -2.0, 3, 4, 1, 0.0);
        head.children.push(ear2);
        let mut body = Part::new(t, 0, 16);
        body.add_box(-3.0, 4.0, -3.0, 6, 12, 6, 0.0);
        body.tex(0, 34).add_box(-5.0, 16.0, 0.0, 10, 6, 1, 0.0);
        let mut right_wing = Part::new(t, 42, 0);
        right_wing.add_box(-12.0, 1.0, 1.5, 10, 16, 1, 0.0);
        let mut right_tip = Part::new(t, 24, 16);
        right_tip.set_pos(-12.0, 1.0, 1.5);
        right_tip.add_box(-8.0, 1.0, 0.0, 8, 12, 1, 0.0);
        let mut left_wing = Part::new(t, 42, 0);
        left_wing.flipped = true;
        left_wing.add_box(2.0, 1.0, 1.5, 10, 16, 1, 0.0);
        let mut left_tip = Part::new(t, 24, 16);
        left_tip.flipped = true;
        left_tip.set_pos(12.0, 1.0, 1.5);
        left_tip.add_box(0.0, 1.0, 0.0, 8, 12, 1, 0.0);
        right_wing.children.push(right_tip);
        left_wing.children.push(left_tip);
        body.children.push(right_wing);
        body.children.push(left_wing);
        Self { head, body }
    }

    pub fn render(&mut self, a: &Anim, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        let (rw, lw) = self.body.children.split_at_mut(1);
        let (rw, lw) = (&mut rw[0], &mut lw[0]);
        if a.roosting {
            self.head.rotation_x = a.pitch / DEG;
            self.head.rotation_y = PI - a.yaw / DEG;
            self.head.rotation_z = PI;
            self.head.set_pos(0.0, -2.0, 0.0);
            rw.set_pos(-3.0, 0.0, 3.0);
            lw.set_pos(3.0, 0.0, 3.0);
            self.body.rotation_x = PI;
            rw.rotation_x = (-std::f64::consts::PI / 20.0) as f32;
            rw.rotation_y = (-std::f64::consts::PI * 2.0 / 5.0) as f32;
            rw.children[0].rotation_y = -1.7278761;
            lw.rotation_x = rw.rotation_x;
            lw.rotation_y = -rw.rotation_y;
            lw.children[0].rotation_y = -rw.children[0].rotation_y;
        } else {
            self.head.rotation_x = a.pitch / DEG;
            self.head.rotation_y = a.yaw / DEG;
            self.head.rotation_z = 0.0;
            self.head.set_pos(0.0, 0.0, 0.0);
            rw.set_pos(0.0, 0.0, 0.0);
            lw.set_pos(0.0, 0.0, 0.0);
            self.body.rotation_x = (std::f64::consts::PI / 4.0) as f32 + cos(a.bob * 0.1) * 0.15;
            self.body.rotation_y = 0.0;
            rw.rotation_y = cos(a.bob * 1.3) * PI * 0.25;
            lw.rotation_y = -rw.rotation_y;
            rw.children[0].rotation_y = rw.rotation_y * 0.5;
            lw.children[0].rotation_y = -rw.rotation_y * 0.5;
        }
        self.head.render(scale);
        self.body.render(scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_model::CuboidBox;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    /// SOD-17: the dry mode ends with the closure, nested or when it panics (the sink the Vulkan renderer opens is closed by the same guard).
    #[test]
    fn dry_mode_ends_with_its_closure_even_by_a_panic() {
        assert!(!is_dry());
        with_dry(|| {
            assert!(is_dry());
            with_dry(|| assert!(is_dry()));
            assert!(is_dry(), "an inner dry mode leaves the outer one on");
        });
        assert!(!is_dry());
        let r = std::panic::catch_unwind(|| with_dry(|| panic!("a renderer failed")));
        assert!(r.is_err());
        assert!(!is_dry());
    }

    /// The pig's head box `addBox(-4, -4, -8, 8, 8, 8)` at (0, 0) of a 64 x 32 texture: the front (face 4, `z` min)
    /// maps the 8..16 x 8..16 texels, as Java's `Box` constructor builds it.
    #[test]
    fn head_box_front_face() {
        let b = CuboidBox::new(false, 64.0, 32.0, 0, 0, -4.0, -4.0, -8.0, 8, 8, 8, 0.0);
        let q = &b.quads[4];
        assert_eq!(q.pos, [[4.0, -4.0, -8.0], [-4.0, -4.0, -8.0], [-4.0, 4.0, -8.0], [4.0, 4.0, -8.0]]);
        let uv = [[16.0 / 64.0, 8.0 / 32.0], [8.0 / 64.0, 8.0 / 32.0], [8.0 / 64.0, 16.0 / 32.0], [16.0 / 64.0, 16.0 / 32.0]];
        assert_eq!(q.uv, uv);
        assert_eq!(q.normal, [0.0, 0.0, -1.0]);
        // top (face 2): u 8..16, v 0..8; bottom (3): u 16..24 -> v 8..0
        let t = &b.quads[2];
        assert_eq!(t.pos[0], [4.0, -4.0, 0.0]);
        assert_eq!(t.uv[0], [16.0 / 64.0, 0.0]);
        assert_eq!(t.uv[2], [8.0 / 64.0, 8.0 / 32.0]);
        assert_eq!(t.normal, [0.0, -1.0, 0.0]);
        let bt = &b.quads[3];
        assert_eq!(bt.uv[0], [24.0 / 64.0, 8.0 / 32.0]);
        assert_eq!(bt.uv[2], [16.0 / 64.0, 0.0]);
        assert_eq!(bt.normal, [0.0, 1.0, 0.0]);
        // right (1): x min, u 0..8; left (0): x max, u 16..
        assert_eq!(b.quads[1].normal, [-1.0, 0.0, 0.0]);
        assert_eq!(b.quads[0].normal, [1.0, 0.0, 0.0]);
        assert_eq!(b.quads[5].normal, [0.0, 0.0, 1.0]);
    }

    /// Q9 (play-test 3: the local player sat with straight legs in F5): `HumanoidModel.setupAnimation` of a rider - the arms turned up
    /// by PI / 5, the legs forward by 2 PI / 5 and spread by PI / 10 - the exact floats of the original's `(float)Math.PI` expressions.
    #[test]
    fn a_rider_sits_with_its_legs_forward_and_apart() {
        let pi = std::f64::consts::PI;
        let mut m = Humanoid::biped(0.0);
        m.setup(&Anim { riding: true, ..Default::default() });
        assert_eq!(m.right_arm.rotation_x, (-pi / 5.0) as f32);
        assert_eq!(m.left_arm.rotation_x, (-pi / 5.0) as f32);
        assert_eq!(m.right_leg.rotation_x, (-pi * 2.0 / 5.0) as f32);
        assert_eq!(m.left_leg.rotation_x, (-pi * 2.0 / 5.0) as f32);
        assert_eq!(m.right_leg.rotation_y, (pi / 10.0) as f32);
        assert_eq!(m.left_leg.rotation_y, (-pi / 10.0) as f32);
        // standing: straight legs
        m.setup(&Anim::default());
        assert_eq!((m.right_leg.rotation_x, m.right_leg.rotation_y), (0.0, 0.0));
    }

    /// A flipped part (the humanoid's left arm and leg): x min and max swap and the vertex order reverses.
    #[test]
    fn flipped_box_mirrors() {
        let b = CuboidBox::new(true, 64.0, 32.0, 40, 16, -1.0, -2.0, -2.0, 4, 12, 4, 0.0);
        let q = &b.quads[4];
        // unflipped face 4 is [(x1,y0,z0), (x0,y0,z0), (x0,y1,z0), (x1,y1,z0)]; with x0 = 3 and x1 = -1 swapped in,
        // then the vertex order reversed
        assert_eq!(q.pos, [[-1.0, 10.0, -2.0], [3.0, 10.0, -2.0], [3.0, -2.0, -2.0], [-1.0, -2.0, -2.0]]);
        // texels: u1 = 44, u2 = 48, v1 = 20, v2 = 32; the [u2 v1, u1 v1, u1 v2, u2 v2] list reversed
        assert_eq!(q.uv[0], [48.0 / 64.0, 32.0 / 32.0]);
        assert_eq!(q.uv[3], [48.0 / 64.0, 20.0 / 32.0]);
        assert_eq!(q.normal, [0.0, 0.0, -1.0]);
    }

    /// `increase` grows the box in every direction (the sheep's wool body, 1.75).
    #[test]
    fn increase_grows_the_box() {
        let b = CuboidBox::new(false, 64.0, 32.0, 28, 8, -4.0, -10.0, -7.0, 8, 16, 6, 1.75);
        assert_eq!(b.min, [-4.0, -10.0, -7.0]);
        assert_eq!(b.max, [4.0, 6.0, -1.0]);
        assert!(near(b.quads[4].pos[0][0], 5.75) && near(b.quads[4].pos[0][1], -11.75) && near(b.quads[4].pos[0][2], -8.75));
    }

    /// Chicken parts: the beak `addBox(-2, -4, -4, 4, 2, 2)` at (14, 0) pivoted at (0, 15, -4); the body is turned
    /// by `setupAnimation`.
    #[test]
    fn chicken_layout() {
        let mut c = Chicken::new();
        assert_eq!((c.beak.x, c.beak.y, c.beak.z), (0.0, 15.0, -4.0));
        assert_eq!(c.beak.boxes[0].min, [-2.0, -4.0, -4.0]);
        assert_eq!((c.right_leg.x, c.right_leg.y, c.right_leg.z), (-2.0, 19.0, 1.0));
        assert_eq!((c.left_wing.x, c.left_wing.y), (4.0, 13.0));
        c.setup(&Anim { bob: 0.5, ..Default::default() });
        assert!(near(c.body.rotation_x, HALF_PI) && near(c.right_wing.rotation_z, 0.5) && near(c.left_wing.rotation_z, -0.5));
    }

    /// The quadruped pivots: a pig (pivot 6) has its legs at y 18, a cow (12) at 12 with the front legs one block
    /// forward, and the cow's head is replaced (two horns, the udder box on the body).
    #[test]
    fn quadruped_layouts() {
        let pig = Quadruped::pig(0.0);
        assert_eq!((pig.head.y, pig.head.z, pig.body.y, pig.back_right.y), (12.0, -6.0, 11.0, 18.0));
        assert_eq!(pig.head.boxes.len(), 2);
        assert_eq!(pig.back_right.boxes[0].max, [2.0, 6.0, 2.0]);
        let cow = Quadruped::cow();
        assert_eq!((cow.head.y, cow.head.z, cow.back_right.x, cow.front_left.x, cow.front_left.z, cow.baby_head_offset), (4.0, -8.0, -4.0, 4.0, -6.0, 6.0));
        assert_eq!(cow.head.boxes.len(), 3);
        assert_eq!(cow.body.boxes.len(), 2);
        let sheep = Quadruped::sheep_fur();
        assert_eq!(sheep.body.boxes[0].quads[4].pos[0][0], 5.75);
    }

    /// The humanoid's arm pivots follow the swing: at rest (speed 0, bob 0) the zombie raises both arms.
    #[test]
    fn zombie_arms_forward() {
        let mut z = Humanoid::zombie();
        z.setup(&Anim::default());
        assert!(near(z.right_arm.rotation_x, -HALF_PI) && near(z.left_arm.rotation_x, -HALF_PI));
        let mut p = Humanoid::biped(0.0);
        p.setup(&Anim::default());
        assert!(near(p.right_arm.rotation_x, 0.0) && near(p.right_leg.z, 0.1));
        assert_eq!((p.left_arm.x, p.left_arm.y), (5.0, 2.0));
    }

    // ---- the shared model data (`mc-model`, used by the World Studio's turntable) equals what the client draws

    fn pose_of(p: &Part) -> [f32; 6] {
        [p.x, p.y, p.z, p.rotation_x, p.rotation_y, p.rotation_z]
    }

    /// The same boxes, quads (positions, texture coordinates, normals), pivot, pose, flip and children.
    fn same_part(key: &str, i: usize, shared: &Part, client: &Part) {
        assert_eq!(shared.boxes.len(), client.boxes.len(), "{key} part {i}: boxes");
        for (a, b) in shared.boxes.iter().zip(&client.boxes) {
            assert_eq!(a.quads, b.quads, "{key} part {i}: quads");
        }
        for (k, (a, b)) in pose_of(shared).iter().zip(pose_of(client)).enumerate() {
            assert!((a - b).abs() < 1e-5, "{key} part {i}: pose {k}: {a} vs {b}");
        }
        assert_eq!((shared.flipped, shared.visible, shared.children.len()), (client.flipped, client.visible, client.children.len()), "{key} part {i}");
        for (a, b) in shared.children.iter().zip(&client.children) {
            same_part(key, i, a, b);
        }
    }

    fn same_model(key: &str, client: &[&Part]) {
        let m = mc_model::model_for_base(key).unwrap_or_else(|| panic!("{key}: no shared model"));
        assert_eq!(m.parts.len(), client.len(), "{key}: part count");
        for (i, (a, b)) in m.parts.iter().zip(client).enumerate() {
            same_part(key, i, a, b);
        }
    }

    /// Every base mob with a shared neutral-pose model is posed by the client's own `setupAnimation` code the same way (`Anim::default()`:
    /// no walk, no turn), part for part. The spiders' legs are posed inside their `render` (GL), so those are checked against the constants.
    #[test]
    fn the_shared_models_equal_what_the_client_poses() {
        use crate::animal_models::Wolf;
        use crate::mob_models::Villager;
        let a = Anim::default();
        for key in ["pig", "cow", "mooshroom", "sheep"] {
            let mut q = match key {
                "pig" => Quadruped::pig(0.0),
                "sheep" => Quadruped::sheep(),
                _ => Quadruped::cow(),
            };
            q.setup(&a);
            same_model(key, &[&q.head, &q.body, &q.back_right, &q.back_left, &q.front_right, &q.front_left]);
        }
        let mut c = Chicken::new();
        c.setup(&a);
        same_model("chicken", &[&c.head, &c.beak, &c.waddle, &c.body, &c.right_leg, &c.left_leg, &c.right_wing, &c.left_wing]);
        let mut w = Wolf::new();
        w.prepare(&a);
        w.tail.rotation_x = a.bob;
        same_model("wolf", &[&w.head, &w.body, &w.back_right, &w.back_left, &w.front_right, &w.front_left, &w.tail, &w.neck]);
        for (key, mut h) in [("zombie", Humanoid::zombie()), ("zombie_pigman", Humanoid::zombie()), ("skeleton", Humanoid::skeleton()), ("enderman", Humanoid::enderman())] {
            h.setup(&a);
            same_model(key, &[&h.head, &h.body, &h.right_arm, &h.left_arm, &h.right_leg, &h.left_leg, &h.hat]);
        }
        let cr = Creeper::new(0.0);
        same_model("creeper", &[&cr.head, &cr.body, &cr.right_back, &cr.left_back, &cr.right_front, &cr.left_front]);
        let sp = Spider::new();
        let mut parts: Vec<&Part> = vec![&sp.head, &sp.neck, &sp.body];
        parts.extend(sp.legs.iter());
        let m = mc_model::model_for_base("spider").unwrap();
        for (i, (s, c)) in m.parts.iter().zip(&parts).enumerate() {
            assert_eq!(s.boxes.len(), c.boxes.len());
            for (x, y) in s.boxes.iter().zip(&c.boxes) {
                assert_eq!(x.quads, y.quads, "spider part {i}");
            }
            assert_eq!((s.x, s.y, s.z), (c.x, c.y, c.z));
        }
        // the legs are splayed in the pose (SpiderModel.setupAnimation: +-pi/4 about z, a twist about y)
        let var8 = (std::f64::consts::PI / 4.0) as f32;
        assert!(near(m.parts[3].rotation_z, -var8) && near(m.parts[4].rotation_z, var8));
        assert_eq!(mc_model::model_for_base("cave_spider").unwrap().scale, 0.7);
        let sl = Slime::new(16);
        let (re, le, mouth) = sl.eyes.as_ref().unwrap();
        same_model("slime", &[&sl.body, re, le, mouth]);
        let outer = Slime::new(0);
        let shell = mc_model::model_for_base("slime").unwrap().shell;
        assert_eq!(shell.len(), 1);
        same_part("slime shell", 0, &shell[0], &outer.body);
        let mut v = Villager::new(0.0);
        v.setup(&a);
        same_model("villager", &[&v.head, &v.body, &v.right_leg, &v.left_leg, &v.arms]);
        // every key the Studio can show has a model
        for key in mc_model::SUPPORTED {
            assert!(mc_model::model_for_base(key).is_some(), "{key}");
        }
    }
}
