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

/// One `Polygon`: four vertices (after the optional flip) with their texture coordinates and the normal
/// `Polygon.compile` computes.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub pos: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub normal: [f32; 3],
}

/// `Box`: the six polygons of `addBox(x, y, z, sizeX, sizeY, sizeZ, increase)` at texture offset (u, v).
#[derive(Clone, Debug)]
#[allow(dead_code)] // min / max: the stuck arrows pick a point in a box
pub struct CuboidBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub quads: [Quad; 6],
}

impl CuboidBox {
    #[allow(clippy::too_many_arguments)]
    pub fn new(flipped: bool, tex_w: f32, tex_h: f32, u: i32, v: i32, min_x: f32, min_y: f32, min_z: f32, sx: i32, sy: i32, sz: i32, increase: f32) -> Self {
        let max_x = min_x + sx as f32;
        let max_y = min_y + sy as f32;
        let max_z = min_z + sz as f32;
        let mut x0 = min_x - increase;
        let y0 = min_y - increase;
        let z0 = min_z - increase;
        let mut x1 = max_x + increase;
        let y1 = max_y + increase;
        let z1 = max_z + increase;
        if flipped {
            std::mem::swap(&mut x0, &mut x1);
        }
        // the eight vertices 0..7 (the texture coordinates come from the polygons)
        let p = [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]];
        // (vertex indices, u1, v1, u2, v2) of faces 0..5
        let faces: [([usize; 4], i32, i32, i32, i32); 6] = [
            ([5, 1, 2, 6], u + sz + sx, v + sz, u + sz + sx + sz, v + sz + sy),
            ([0, 4, 7, 3], u, v + sz, u + sz, v + sz + sy),
            ([5, 4, 0, 1], u + sz, v, u + sz + sx, v + sz),
            ([2, 3, 7, 6], u + sz + sx, v + sz, u + sz + sx + sx, v),
            ([1, 0, 3, 2], u + sz, v + sz, u + sz + sx, v + sz + sy),
            ([4, 5, 6, 7], u + sz + sx + sz, v + sz, u + sz + sx + sz + sx, v + sz + sy),
        ];
        let quads = faces.map(|(vi, u1, v1, u2, v2)| {
            // Polygon(vertices, u1, v1, u2, v2, w, h): the four remaps
            let mut pos = vi.map(|i| p[i]);
            let mut uv = [
                [u2 as f32 / tex_w, v1 as f32 / tex_h],
                [u1 as f32 / tex_w, v1 as f32 / tex_h],
                [u1 as f32 / tex_w, v2 as f32 / tex_h],
                [u2 as f32 / tex_w, v2 as f32 / tex_h],
            ];
            if flipped {
                pos.reverse();
                uv.reverse();
            }
            // Polygon.compile: (v1 - v0 pointing from 1 to 0) and (2 -> 1), crossed, normalised
            let d = |a: [f32; 3], b: [f32; 3]| [b[0] as f64 - a[0] as f64, b[1] as f64 - a[1] as f64, b[2] as f64 - a[2] as f64];
            let a = d(pos[1], pos[0]);
            let c = d(pos[1], pos[2]);
            let n = [c[1] * a[2] - c[2] * a[1], c[2] * a[0] - c[0] * a[2], c[0] * a[1] - c[1] * a[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() as f32 as f64;
            let n = if len < 1.0e-4 { [0.0, 0.0, 0.0] } else { [n[0] / len, n[1] / len, n[2] / len] };
            Quad { pos, uv, normal: [n[0] as f32, n[1] as f32, n[2] as f32] }
        });
        Self { min: [min_x, min_y, min_z], max: [max_x, max_y, max_z], quads }
    }
}

thread_local! {
    /// The display lists compiled so far, by part geometry and scale (`Part::geometry_key`); never deleted, like the
    /// parts' own lists. Bounded by the distinct (model part, scale) pairs ever drawn.
    static SHARED_LISTS: std::cell::RefCell<std::collections::HashMap<Vec<u32>, u32>> = Default::default();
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

/// `ModelPart`.
#[derive(Clone, Debug)]
pub struct Part {
    pub tex_w: f32,
    pub tex_h: f32,
    u: i32,
    v: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation_x: f32,
    pub rotation_y: f32,
    pub rotation_z: f32,
    pub flipped: bool,
    pub visible: bool,
    /// `ModelPart.translateX/Y/Z`: applied (unscaled) around the part and its children by `render`.
    pub translate: [f32; 3],
    pub boxes: Vec<CuboidBox>,
    pub children: Vec<Part>,
    /// `ModelPart.compile(scale)`: the display lists of the boxes, by the bits of the scale they were compiled with
    /// (a clone shares them: the lists are never deleted, and `add_box` forgets them). Each entry is (scale bits, the sink that compiled it:
    /// `entity_sink::kind`, the handle), so that `entity_path` can change while the game runs: both kinds of handle stay valid, and the one of
    /// the sink in use is compiled at its first use.
    lists: std::cell::RefCell<Vec<(u32, u32, u32)>>,
}

impl Part {
    /// `new ModelPart(model, u, v)` of a model with the texture size (w, h).
    pub fn new(tex: (i32, i32), u: i32, v: i32) -> Self {
        Self {
            tex_w: tex.0 as f32,
            tex_h: tex.1 as f32,
            u,
            v,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            rotation_z: 0.0,
            flipped: false,
            visible: true,
            translate: [0.0; 3],
            boxes: Vec::new(),
            children: Vec::new(),
            lists: Default::default(),
        }
    }

    /// `setTextureCoords(u, v)` (returns the part for chaining).
    pub fn tex(&mut self, u: i32, v: i32) -> &mut Self {
        self.u = u;
        self.v = v;
        self
    }

    /// `addBox(x, y, z, sizeX, sizeY, sizeZ, increase)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_box(&mut self, x: f32, y: f32, z: f32, sx: i32, sy: i32, sz: i32, increase: f32) -> &mut Self {
        self.boxes.push(CuboidBox::new(self.flipped, self.tex_w, self.tex_h, self.u, self.v, x, y, z, sx, sy, sz, increase));
        self.lists.borrow_mut().clear();
        self
    }

    /// `setPos(x, y, z)`.
    pub fn set_pos(&mut self, x: f32, y: f32, z: f32) {
        self.x = x;
        self.y = y;
        self.z = z;
    }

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
                let shared = SHARED_LISTS.with(|m| m.borrow().get(key.as_slice()).copied());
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
                        SHARED_LISTS.with(|m| m.borrow_mut().insert(key.clone(), id));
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
    pub(crate) fn draw_boxes(&self, scale: f32) {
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
    pub fn render(&self, scale: f32) {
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
    pub fn render_force_transform(&self, scale: f32) {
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
    pub fn transform(&self, scale: f32) {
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
}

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
    /// `QuadrupedModel(pivotPoint, reduction)`.
    pub fn new(pivot: i32, r: f32) -> Self {
        let mut head = Part::new(TEX64X32, 0, 0);
        head.add_box(-4.0, -4.0, -8.0, 8, 8, 8, r);
        head.set_pos(0.0, (18 - pivot) as f32, -6.0);
        let mut body = Part::new(TEX64X32, 28, 8);
        body.add_box(-5.0, -10.0, -7.0, 10, 16, 8, r);
        body.set_pos(0.0, (17 - pivot) as f32, 2.0);
        let leg = |x: f32, z: f32| {
            let mut l = Part::new(TEX64X32, 0, 16);
            l.add_box(-2.0, 0.0, -2.0, 4, pivot, 4, r);
            l.set_pos(x, (24 - pivot) as f32, z);
            l
        };
        Self {
            head,
            body,
            back_right: leg(-3.0, 7.0),
            back_left: leg(3.0, 7.0),
            front_right: leg(-3.0, -5.0),
            front_left: leg(3.0, -5.0),
            baby_head_height_offset: 8.0,
            baby_head_offset: 4.0,
            sheep: false,
        }
    }

    /// `PigModel(reduction)`.
    pub fn pig(r: f32) -> Self {
        let mut m = Self::new(6, r);
        m.head.tex(16, 16).add_box(-2.0, 0.0, -9.0, 4, 3, 1, r);
        m.baby_head_height_offset = 4.0;
        m
    }

    /// `CowModel()`.
    pub fn cow() -> Self {
        let mut m = Self::new(12, 0.0);
        m.head = Part::new(TEX64X32, 0, 0);
        m.head.add_box(-4.0, -4.0, -6.0, 8, 8, 6, 0.0);
        m.head.set_pos(0.0, 4.0, -8.0);
        m.head.tex(22, 0).add_box(-5.0, -5.0, -4.0, 1, 3, 1, 0.0);
        m.head.tex(22, 0).add_box(4.0, -5.0, -4.0, 1, 3, 1, 0.0);
        m.body = Part::new(TEX64X32, 18, 4);
        m.body.add_box(-6.0, -10.0, -7.0, 12, 18, 10, 0.0);
        m.body.set_pos(0.0, 5.0, 2.0);
        m.body.tex(52, 0).add_box(-2.0, 2.0, -8.0, 4, 6, 1, 0.0);
        m.back_right.x -= 1.0;
        m.back_left.x += 1.0;
        m.back_right.z += 0.0;
        m.back_left.z += 0.0;
        m.front_right.x -= 1.0;
        m.front_left.x += 1.0;
        m.front_right.z -= 1.0;
        m.front_left.z -= 1.0;
        m.baby_head_offset += 2.0;
        m
    }

    /// `SheepModel()`.
    pub fn sheep() -> Self {
        let mut m = Self::new(12, 0.0);
        m.head = Part::new(TEX64X32, 0, 0);
        m.head.add_box(-3.0, -4.0, -6.0, 6, 6, 8, 0.0);
        m.head.set_pos(0.0, 6.0, -8.0);
        m.body = Part::new(TEX64X32, 28, 8);
        m.body.add_box(-4.0, -10.0, -7.0, 8, 16, 6, 0.0);
        m.body.set_pos(0.0, 5.0, 2.0);
        m.sheep = true;
        m
    }

    /// `SheepFurModel()`.
    pub fn sheep_fur() -> Self {
        let mut m = Self::new(12, 0.0);
        m.head = Part::new(TEX64X32, 0, 0);
        m.head.add_box(-3.0, -4.0, -4.0, 6, 6, 6, 0.6);
        m.head.set_pos(0.0, 6.0, -8.0);
        m.body = Part::new(TEX64X32, 28, 8);
        m.body.add_box(-4.0, -10.0, -7.0, 8, 16, 6, 1.75);
        m.body.set_pos(0.0, 5.0, 2.0);
        let leg = |x: f32, z: f32| {
            let mut l = Part::new(TEX64X32, 0, 16);
            l.add_box(-2.0, 0.0, -2.0, 4, 6, 4, 0.5);
            l.set_pos(x, 12.0, z);
            l
        };
        m.back_right = leg(-3.0, 7.0);
        m.back_left = leg(3.0, 7.0);
        m.front_right = leg(-3.0, -5.0);
        m.front_left = leg(3.0, -5.0);
        m.sheep = true;
        m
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
        let n = 16;
        let mut head = Part::new(TEX64X32, 0, 0);
        head.add_box(-2.0, -6.0, -2.0, 4, 6, 3, 0.0);
        head.set_pos(0.0, (-1 + n) as f32, -4.0);
        let mut beak = Part::new(TEX64X32, 14, 0);
        beak.add_box(-2.0, -4.0, -4.0, 4, 2, 2, 0.0);
        beak.set_pos(0.0, (-1 + n) as f32, -4.0);
        let mut waddle = Part::new(TEX64X32, 14, 4);
        waddle.add_box(-1.0, -2.0, -3.0, 2, 2, 2, 0.0);
        waddle.set_pos(0.0, (-1 + n) as f32, -4.0);
        let mut body = Part::new(TEX64X32, 0, 9);
        body.add_box(-3.0, -4.0, -3.0, 6, 8, 6, 0.0);
        body.set_pos(0.0, n as f32, 0.0);
        let mut right_leg = Part::new(TEX64X32, 26, 0);
        right_leg.add_box(-1.0, 0.0, -3.0, 3, 5, 3, 0.0);
        right_leg.set_pos(-2.0, (3 + n) as f32, 1.0);
        let mut left_leg = Part::new(TEX64X32, 26, 0);
        left_leg.add_box(-1.0, 0.0, -3.0, 3, 5, 3, 0.0);
        left_leg.set_pos(1.0, (3 + n) as f32, 1.0);
        let mut right_wing = Part::new(TEX64X32, 24, 13);
        right_wing.add_box(0.0, 0.0, -3.0, 1, 4, 6, 0.0);
        right_wing.set_pos(-4.0, (-3 + n) as f32, 0.0);
        let mut left_wing = Part::new(TEX64X32, 24, 13);
        left_wing.add_box(-1.0, 0.0, -3.0, 1, 4, 6, 0.0);
        left_wing.set_pos(4.0, (-3 + n) as f32, 0.0);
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
}

impl Humanoid {
    /// `HumanoidModel(reduction, pivotPoint, textureWidth, textureHeight)`.
    pub fn base(kind: HumanoidKind, r: f32, pivot: f32, tw: i32, th: i32) -> Self {
        let t = (tw, th);
        let mut head = Part::new(t, 0, 0);
        head.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r);
        head.set_pos(0.0, 0.0 + pivot, 0.0);
        let mut hat = Part::new(t, 32, 0);
        hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r + 0.5);
        hat.set_pos(0.0, 0.0 + pivot, 0.0);
        let mut body = Part::new(t, 16, 16);
        body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, r);
        body.set_pos(0.0, 0.0 + pivot, 0.0);
        let mut right_arm = Part::new(t, 40, 16);
        right_arm.add_box(-3.0, -2.0, -2.0, 4, 12, 4, r);
        right_arm.set_pos(-5.0, 2.0 + pivot, 0.0);
        let mut left_arm = Part::new(t, 40, 16);
        left_arm.flipped = true;
        left_arm.add_box(-1.0, -2.0, -2.0, 4, 12, 4, r);
        left_arm.set_pos(5.0, 2.0 + pivot, 0.0);
        let mut right_leg = Part::new(t, 0, 16);
        right_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
        right_leg.set_pos(-1.9, 12.0 + pivot, 0.0);
        let mut left_leg = Part::new(t, 0, 16);
        left_leg.flipped = true;
        left_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
        left_leg.set_pos(1.9, 12.0 + pivot, 0.0);
        Self { kind, head, hat, body, right_arm, left_arm, right_leg, left_leg }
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
        let f = 0.0;
        let mut m = Self::base(HumanoidKind::Skeleton, f, 0.0, 64, 32);
        let t = (64, 32);
        m.right_arm = Part::new(t, 40, 16);
        m.right_arm.add_box(-1.0, -2.0, -1.0, 2, 12, 2, f);
        m.right_arm.set_pos(-5.0, 2.0, 0.0);
        m.left_arm = Part::new(t, 40, 16);
        m.left_arm.flipped = true;
        m.left_arm.add_box(-1.0, -2.0, -1.0, 2, 12, 2, f);
        m.left_arm.set_pos(5.0, 2.0, 0.0);
        m.right_leg = Part::new(t, 0, 16);
        m.right_leg.add_box(-1.0, 0.0, -1.0, 2, 12, 2, f);
        m.right_leg.set_pos(-2.0, 12.0, 0.0);
        m.left_leg = Part::new(t, 0, 16);
        m.left_leg.flipped = true;
        m.left_leg.add_box(-1.0, 0.0, -1.0, 2, 12, 2, f);
        m.left_leg.set_pos(2.0, 12.0, 0.0);
        m
    }

    /// `EndermanModel()`.
    pub fn enderman() -> Self {
        let var1 = -14.0f32;
        let var2 = 0.0f32;
        let mut m = Self::base(HumanoidKind::Enderman, 0.0, var1, 64, 32);
        let t = (64, 32);
        m.hat = Part::new(t, 0, 16);
        m.hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, var2 - 0.5);
        m.hat.set_pos(0.0, 0.0 + var1, 0.0);
        m.body = Part::new(t, 32, 16);
        m.body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, var2);
        m.body.set_pos(0.0, 0.0 + var1, 0.0);
        m.right_arm = Part::new(t, 56, 0);
        m.right_arm.add_box(-1.0, -2.0, -1.0, 2, 30, 2, var2);
        m.right_arm.set_pos(-3.0, 2.0 + var1, 0.0);
        m.left_arm = Part::new(t, 56, 0);
        m.left_arm.flipped = true;
        m.left_arm.add_box(-1.0, -2.0, -1.0, 2, 30, 2, var2);
        m.left_arm.set_pos(5.0, 2.0 + var1, 0.0);
        m.right_leg = Part::new(t, 56, 0);
        m.right_leg.add_box(-1.0, 0.0, -1.0, 2, 30, 2, var2);
        m.right_leg.set_pos(-2.0, 12.0 + var1, 0.0);
        m.left_leg = Part::new(t, 56, 0);
        m.left_leg.flipped = true;
        m.left_leg.add_box(-1.0, 0.0, -1.0, 2, 30, 2, var2);
        m.left_leg.set_pos(2.0, 12.0 + var1, 0.0);
        m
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
            let var15 = 0.0f32;
            let var16 = 0.0f32;
            self.right_arm.rotation_z = 0.0;
            self.left_arm.rotation_z = 0.0;
            self.right_arm.rotation_y = -(0.1 - var15 * 0.6) + self.head.rotation_y;
            self.left_arm.rotation_y = 0.1 - var15 * 0.6 + self.head.rotation_y + 0.4;
            self.right_arm.rotation_x = -HALF_PI + self.head.rotation_x;
            self.left_arm.rotation_x = -HALF_PI + self.head.rotation_x;
            self.right_arm.rotation_x -= var15 * 1.2 - var16 * 0.4;
            self.left_arm.rotation_x -= var15 * 1.2 - var16 * 0.4;
            self.right_arm.rotation_z += cos(bob * 0.09) * 0.05 + 0.05;
            self.left_arm.rotation_z -= cos(bob * 0.09) * 0.05 + 0.05;
            self.right_arm.rotation_x += sin(bob * 0.067) * 0.05;
            self.left_arm.rotation_x -= sin(bob * 0.067) * 0.05;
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
        self.setup_base(a);
        match self.kind {
            HumanoidKind::Biped => {}
            HumanoidKind::Zombie | HumanoidKind::Skeleton => self.setup_zombie(a),
            HumanoidKind::Enderman => self.setup_enderman(a),
        }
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
        let v = 4;
        let mut head = Part::new(TEX64X32, 0, 0);
        head.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r);
        head.set_pos(0.0, v as f32, 0.0);
        let mut hat = Part::new(TEX64X32, 32, 0);
        hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r + 0.5);
        hat.set_pos(0.0, v as f32, 0.0);
        let mut body = Part::new(TEX64X32, 16, 16);
        body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, r);
        body.set_pos(0.0, v as f32, 0.0);
        let leg = |x: f32, z: f32| {
            let mut l = Part::new(TEX64X32, 0, 16);
            l.add_box(-2.0, 0.0, -2.0, 4, 6, 4, r);
            l.set_pos(x, (12 + v) as f32, z);
            l
        };
        Self { head, hat, body, right_back: leg(-2.0, 4.0), left_back: leg(2.0, 4.0), right_front: leg(-2.0, -4.0), left_front: leg(2.0, -4.0) }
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
        let r = 0.0;
        let v = 15.0f32;
        let mut head = Part::new(TEX64X32, 32, 4);
        head.add_box(-4.0, -4.0, -8.0, 8, 8, 8, r);
        head.set_pos(0.0, v, -3.0);
        let mut neck = Part::new(TEX64X32, 0, 0);
        neck.add_box(-3.0, -3.0, -3.0, 6, 6, 6, r);
        neck.set_pos(0.0, v, 0.0);
        let mut body = Part::new(TEX64X32, 0, 12);
        body.add_box(-5.0, -4.0, -6.0, 10, 8, 12, r);
        body.set_pos(0.0, v, 9.0);
        let leg = |right: bool, z: f32| {
            let mut l = Part::new(TEX64X32, 18, 0);
            l.add_box(if right { -15.0 } else { -1.0 }, -1.0, -1.0, 16, 2, 2, r);
            l.set_pos(if right { -4.0 } else { 4.0 }, v, z);
            l
        };
        let legs = [leg(true, 2.0), leg(false, 2.0), leg(true, 1.0), leg(false, 1.0), leg(true, 0.0), leg(false, 0.0), leg(true, -1.0), leg(false, -1.0)];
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
        let mut body = Part::new(TEX64X32, 0, v);
        body.add_box(-4.0, 16.0, -4.0, 8, 8, 8, 0.0);
        let mut eyes = None;
        if v > 0 {
            body = Part::new(TEX64X32, 0, v);
            body.add_box(-3.0, 17.0, -3.0, 6, 6, 6, 0.0);
            let mut re = Part::new(TEX64X32, 32, 0);
            re.add_box(-3.25, 18.0, -3.5, 2, 2, 2, 0.0);
            let mut le = Part::new(TEX64X32, 32, 4);
            le.add_box(1.25, 18.0, -3.5, 2, 2, 2, 0.0);
            let mut mouth = Part::new(TEX64X32, 32, 8);
            mouth.add_box(0.0, 21.0, -3.5, 1, 1, 1, 0.0);
            eyes = Some((re, le, mouth));
        }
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
}
